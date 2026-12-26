//! Files iCloud mail and marks it as read, as `filing` asks.
//!
//! A message gets a new id when it moves: see `moved`.

use super::{every_folder, explain, folder_key, id, place, Client, Folder, Role, Servers};
use crate::filing::{self, Folders, Service};
use crate::imap::{self, readable, Copied, Reader, Spot, Trouble};
use chrono::{DateTime, Duration, Utc};

const GONE: &str = "That message isn't in iCloud Mail any more. Check mail again.";
const NO_FOLDER: &str = "That folder isn't in iCloud Mail any more. Choose another one, or update your topics in Settings.";
const NO_SAFE_WAY: &str = "iCloud Mail doesn't offer this app a safe way to move a message, so it can only read this account.";
const UNCLEAR: &str = "iCloud didn't confirm the change. Look for the message in iCloud Mail before trying again.";
const IN_BOTH: &str = "The message was copied to the folder, but iCloud didn't remove it from where it was. It may be in both now, so look in iCloud Mail.";
/// A connection that was idle for longer is made again, since iCloud may have
/// ended it without a word, and finding out takes a minute.
const IDLE_SECONDS: i64 = 60;

/// Makes the changes in `filing`, once the person allowed them. It uses the
/// password that also reads, because Apple has none that can do less.
pub struct Changer {
    servers: Servers,
    user: String,
    password: String,
    mail: imap::Changer,
    used_at: DateTime<Utc>,
    /// As they were when last asked for.
    folders: Vec<Folder>,
}

impl Changer {
    pub fn connect(address: &str, password: &str) -> Result<Self, String> {
        Self::with(Client::connect(address, password)?)
    }

    fn with(client: Client) -> Result<Self, String> {
        let Client { servers, user, password, reader, .. } = client;
        let mail = imap::Changer::new(reader).map_err(explain)?.ok_or(NO_SAFE_WAY)?;
        Ok(Changer { servers, user, password, mail, used_at: Utc::now(), folders: Vec::new() })
    }

    fn reconnect(&mut self) -> Result<(), Trouble> {
        let reader = Reader::connect(&self.servers.mail, self.servers.port, &self.user, &self.password)?;
        self.mail = imap::Changer::new(reader)?.ok_or(Trouble::Refused)?;
        Ok(())
    }

    /// Every change starts here, so that it goes by the folders as they are now.
    fn look_up_folders(&mut self) -> Result<(), Trouble> {
        let idle = Utc::now() - self.used_at;
        // Less than nothing if the clock was set back.
        if idle > Duration::seconds(IDLE_SECONDS) || idle < Duration::zero() {
            self.reconnect()?;
        }
        self.folders = every_folder(self.mail.reader())?;
        self.used_at = Utc::now();
        Ok(())
    }

    fn folder(&self, key: &str) -> Result<&Folder, String> {
        self.folders.iter().find(|f| folder_key(&f.name) == key).ok_or_else(|| NO_FOLDER.into())
    }

    fn spot(&self, message: &str) -> Result<Spot, String> {
        let (folder, validity, uid) = place(&self.folders, message).ok_or(GONE)?;
        Ok(Spot { folder: folder.name.clone(), validity, uid })
    }

    /// The copy is safe by now, so a lost connection is worth another try.
    fn remove_original(&mut self, copied: &Copied) -> Result<(), Trouble> {
        match self.mail.remove_original(copied) {
            Err(Trouble::Lost) => self.reconnect().and_then(|()| self.mail.remove_original(copied)),
            done => done,
        }
    }
}

/// The folder this one is in, and its own name without that one's.
fn parent<'a>(all: &'a [Folder], folder: &'a Folder) -> (Option<&'a Folder>, &'a str) {
    let Some(divider) = &folder.divider else { return (None, &folder.name) };
    let outer = folder.name.rmatch_indices(divider.as_str()).find_map(|(at, _)| all.iter().find(|f| f.name == folder.name[..at]));
    (outer, outer.map_or(&folder.name, |f| &folder.name[f.name.len() + divider.len()..]))
}

impl Service for Changer {
    fn folders(&mut self) -> Result<Folders, String> {
        self.look_up_folders().map_err(explain)?;
        Ok(Folders(self.folders.iter().map(|folder| {
            let (outer, own) = parent(&self.folders, folder);
            let role = match folder.role {
                _ if !folder.opens => filing::Role::Other,
                Role::Inbox => filing::Role::Inbox,
                Role::Archive => filing::Role::Archive,
                Role::Trash | Role::Spam => filing::Role::Discarded,
                Role::Sent | Role::Drafts => filing::Role::Other,
                Role::Other => filing::Role::Folder,
            };
            filing::Folder { id: folder_key(&folder.name), parent: outer.map(|f| folder_key(&f.name)), name: readable(own), role }
        }).collect()))
    }

    /// Only one: in iCloud a message is never in two folders.
    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, String> {
        let spot = self.spot(message)?;
        let reader = self.mail.reader();
        let (validity, _) = reader.open(&spot.folder).map_err(explain)?;
        if validity != spot.validity || reader.is_read(spot.uid).map_err(explain)?.is_none() {
            return Err(GONE.into());
        }
        Ok(vec![folder_key(&spot.folder)])
    }

    fn make_folder(&mut self, _: &Folders, parent: &str, name: &str) -> Result<String, String> {
        let outer = self.folder(parent)?;
        let divider = outer.divider.clone().ok_or("iCloud Mail doesn't allow a folder inside that one.")?;
        // These would make it a different folder, and no year or month has them.
        if name.contains(&divider) || name.contains('&') {
            return Err("iCloud Mail doesn't allow a folder with that name.".into());
        }
        let name = format!("{}{divider}{name}", outer.name);
        self.mail.make_folder(&name).map_err(|why| match why {
            Trouble::Refused => "iCloud didn't make the folder, so the message wasn't filed.".into(),
            why => explain(why),
        })?;
        let made = folder_key(&name);
        self.folders.push(Folder { name, role: Role::Other, divider: Some(divider), opens: true });
        Ok(made)
    }

    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, String> {
        let spot = self.spot(message)?;
        let ([to], [from]) = (add, remove) else { return Err(NO_FOLDER.into()) };
        if *from != folder_key(&spot.folder) {
            return Err(GONE.into());
        }
        let to = self.folder(to)?.name.clone();
        let copied = self.mail.copy(&spot, &to).map_err(|why| match why {
            Trouble::Refused => "iCloud didn't move the message, so it is still where it was.".into(),
            // The copy may have been made before the connection ended.
            _ => format!("{} {UNCLEAR}", explain(why)),
        })?;
        let copied = copied.ok_or(UNCLEAR)?;
        self.remove_original(&copied).map_err(|_| IN_BOTH)?;
        let now = copied.copy();
        Ok(Some(id(&now.folder, now.validity, now.uid)))
    }

    fn set_read(&mut self, message: &str, read: bool) -> Result<(), String> {
        self.look_up_folders().map_err(explain)?;
        let spot = self.spot(message)?;
        match self.mail.set_read(&spot, read).map_err(explain)? {
            Some(now) if now == read => Ok(()),
            Some(_) => Err(UNCLEAR.into()),
            None => Err(GONE.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{tests::TempStore, Account};
    use crate::carddav::tests::fake_contacts;
    use crate::filing::{file, unfile, Filed, Filing, Layout, Place, Topic};
    use crate::imap::tests::{fake_service, Log};
    use crate::moved::Followed;
    use crate::{Mailbox, Message, Provider};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    /// Folders by name, and in each its messages by number, with their marks.
    type Mail = Arc<Mutex<BTreeMap<String, BTreeMap<u32, Vec<String>>>>>;

    /// A stand-in for iCloud that keeps mail. `spoil` can replace the answer to a
    /// command, which is then not carried out.
    fn fake_icloud(spoil: impl Fn(&str) -> Option<&'static str> + Send + Sync + 'static) -> (Servers, Mail, Log) {
        let mail = Mail::default();
        for (folder, uids) in [("INBOX", vec![4, 5]), ("Deleted Messages", vec![1]), ("Bills", vec![]), ("Bills/2025", vec![]), ("Entw&APw-rfe", vec![2])] {
            mail.lock().unwrap().insert(folder.into(), uids.into_iter().map(|uid| (uid, Vec::new())).collect());
        }
        // Another app marked this one, and removing ours must not take it along.
        mail.lock().unwrap().get_mut("INBOX").unwrap().insert(4, vec!["\\Deleted".into()]);
        let (held, open) = (mail.clone(), Mutex::new(String::new()));
        let (port, log) = fake_service(move |command| {
            if let Some(last) = spoil(command) {
                let hangs_up = last.starts_with("* BYE");
                return if hangs_up { (format!("{last}\r\n").into_bytes(), "OK done".into()) } else { (Vec::new(), last.into()) };
            }
            let (mut all, mut open) = (held.lock().unwrap(), open.lock().unwrap());
            let ok = |before: String| (before.into_bytes(), "OK done".to_string());
            let words: Vec<&str> = command.split(' ').collect();
            let named = || command.split('"').nth(1).unwrap().to_string();
            match words[..] {
                ["CAPABILITY"] => ok("* CAPABILITY IMAP4rev1 UIDPLUS\r\n".into()),
                ["LIST", ..] => ok(all.keys().map(|n| format!("* LIST () \"/\" \"{n}\"\r\n")).collect::<String>() + "* LIST (\\Noselect) \"/\" \"Shared\"\r\n"),
                ["EXAMINE" | "SELECT", ..] => {
                    *open = named();
                    ok("* OK [UIDVALIDITY 7] ok\r\n".into())
                }
                ["CREATE", ..] => {
                    all.insert(named(), BTreeMap::new());
                    ok(String::new())
                }
                ["UID", "FETCH", uid, ..] => {
                    let uid = uid.parse().unwrap();
                    ok(all[&*open].get(&uid).map(|flags| format!("* 1 FETCH (UID {uid} FLAGS ({}))\r\n", flags.join(" "))).unwrap_or_default())
                }
                ["UID", "STORE", uid, how, flag] => {
                    let flag = flag.trim_matches(['(', ')']).to_string();
                    if let Some(flags) = all.get_mut(&*open).unwrap().get_mut(&uid.parse().unwrap()) {
                        flags.retain(|f| *f != flag);
                        flags.extend(how.starts_with('+').then_some(flag));
                    }
                    ok(String::new())
                }
                ["UID", "COPY", uid, ..] => {
                    let Some(flags) = all[&*open].get(&uid.parse().unwrap()).cloned() else { return ok(String::new()) };
                    // Numbers are never used again, so each folder starts where none has been.
                    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
                    let new = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    all.get_mut(&named()).unwrap().insert(new, flags);
                    (Vec::new(), format!("OK [COPYUID 7 {uid} {new}] done"))
                }
                ["UID", "EXPUNGE", uid] => {
                    let uid: u32 = uid.parse().unwrap();
                    all.get_mut(&*open).unwrap().retain(|u, flags| *u != uid || !flags.contains(&"\\Deleted".to_string()));
                    ok(String::new())
                }
                _ => ok(String::new()),
            }
        });
        (Servers { mail: "127.0.0.1".into(), port, contacts: fake_contacts("/").0 }, mail, log)
    }

    fn changer(servers: &Servers) -> Changer {
        Changer::with(Client::connect_to(servers.clone(), "pat@icloud.com", "secret").unwrap()).unwrap()
    }
    fn uids(mail: &Mail, folder: &str) -> Vec<u32> {
        mail.lock().unwrap()[folder].keys().copied().collect()
    }
    fn into_bills(service: &mut dyn Service, message: &str) -> Result<Filed, String> {
        let bills = folder_key("Bills");
        let setup = Filing { allowed: true, topics: vec![Topic { folder: bills.clone(), path: "Bills".into(), layout: Layout::Year }], ..Default::default() };
        file(service, &setup, message, "2026-12-10T12:00:00Z".parse().unwrap(), &Place::Topic(bills))
    }

    #[test]
    fn folders_are_shown_as_people_see_them() {
        let folders = changer(&fake_icloud(|_| None).0).folders().unwrap();
        let shown: Vec<_> = folders.choices().into_iter().map(|c| c.path).collect();
        assert_eq!(shown, ["Bills", "Bills > 2025", "Entwürfe"], "not the inbox, the trash or one that can't be opened");
        assert!(folders.choices().iter().all(|c| crate::web::plain(&c.id).is_some()));
    }

    #[test]
    fn a_filed_message_keeps_its_name_in_the_app_and_can_be_put_back() {
        let (servers, mail, _) = fake_icloud(|_| None);
        let store = TempStore::new("icloud-filing");
        let account = Account::new(Provider::ICloud, "pat@icloud.com");
        let mut service = changer(&servers);
        let first = id("INBOX", 7, 5);
        let filed = into_bills(&mut Followed::new(&mut service, &store, &account), &first).unwrap();
        assert_eq!((filed.path.as_str(), filed.made_folder), ("Bills > 2026", true));
        assert_eq!((uids(&mail, "INBOX"), uids(&mail, "Bills/2026").len()), (vec![4], 1), "what another app marked stays");

        // The next check finds it under its new number.
        let now = id("Bills/2026", 7, uids(&mail, "Bills/2026")[0]);
        let message = |id: &str| Message { id: id.into(), ..Default::default() };
        let mailbox = Mailbox { messages: vec![message(&now), message("other")], ..Default::default() };
        store.save_mailbox(&account, mailbox, Utc::now()).unwrap();
        let ids: Vec<_> = store.saved_mailbox(&account).unwrap().mailbox.messages.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, [first.as_str(), "other"]);

        let mut followed = Followed::new(&mut service, &store, &account);
        followed.set_read(&first, true).unwrap();
        assert_eq!(mail.lock().unwrap()["Bills/2026"].values().next().unwrap(), &["\\Seen"]);
        assert!(unfile(&mut followed, &first, filed.change()).unwrap());
        assert_eq!((uids(&mail, "INBOX").len(), uids(&mail, "Bills/2026").len()), (2, 0));
        assert!(into_bills(&mut Followed::new(&mut service, &store, &account), &first).is_ok(), "and filed again");
    }

    #[test]
    fn a_message_that_was_moved_elsewhere_is_left_there() {
        let (servers, mail, _) = fake_icloud(|_| None);
        let mut service = changer(&servers);
        for (gone, why) in [(id("INBOX", 7, 99), GONE), (id("INBOX", 8, 5), GONE), (id("INBOX", 7, 4), GONE), ("x".into(), GONE)] {
            assert_eq!(into_bills(&mut service, &gone).unwrap_err(), why);
            assert_eq!(service.set_read(&gone, true).unwrap_err(), why);
        }
        assert!(into_bills(&mut service, &id("Deleted Messages", 7, 1)).unwrap_err().contains("Trash or Spam"));
        assert_eq!(uids(&mail, "INBOX"), [4, 5]);
        assert!(!mail.lock().unwrap().contains_key("Bills/2026"), "no folder is made for nothing");
    }

    #[test]
    fn a_message_stays_unless_its_copy_is_confirmed() {
        for (answer, said) in [("NO full", "still where it was"), ("OK done", "didn't confirm")] {
            let (servers, mail, _) = fake_icloud(move |c| c.starts_with("UID COPY").then_some(answer));
            let why = into_bills(&mut changer(&servers), &id("INBOX", 7, 5)).unwrap_err();
            assert!(why.contains(said), "{why}");
            assert_eq!(uids(&mail, "INBOX"), [4, 5]);
        }
        let (servers, mail, _) = fake_icloud(|c| c.starts_with("UID EXPUNGE").then_some("NO not now"));
        assert_eq!(into_bills(&mut changer(&servers), &id("INBOX", 7, 5)).unwrap_err(), IN_BOTH);
        assert_eq!((uids(&mail, "INBOX").len(), uids(&mail, "Bills/2026").len()), (2, 1));
    }

    #[test]
    fn a_connection_that_ends_after_the_copy_does_not_leave_two() {
        let cut = std::sync::atomic::AtomicBool::new(false);
        let once = move |c: &str| (c.starts_with("UID EXPUNGE") && !cut.swap(true, std::sync::atomic::Ordering::SeqCst)).then_some("* BYE bye");
        let (servers, mail, _) = fake_icloud(once);
        into_bills(&mut changer(&servers), &id("INBOX", 7, 5)).unwrap();
        assert_eq!((uids(&mail, "INBOX"), uids(&mail, "Bills/2026").len()), (vec![4], 1));
    }

    /// Needs the mail server that docs/TESTING.md says how to start.
    #[test]
    #[ignore]
    fn a_real_mail_server_moves_one_message_and_leaves_the_rest() {
        use crate::icloud::tests::{real_mail_server, REAL_PORT};
        let user = format!("ann{}", std::process::id());
        let mut say = real_mail_server(&user);
        for folder in ["Bills", "Entw&APw-rfe"] {
            say(&format!("CREATE \"{folder}\""));
        }
        for (n, flags) in [(1, "\\Deleted"), (2, "\\Flagged"), (3, "")] {
            let raw = format!("From: shop@x.example\r\nSubject: Bill {n}\r\n\r\nHello {n}\r\n");
            say(&format!("APPEND INBOX ({flags}) \"01-Dec-2026 09:00:00 +0000\" {{{}+}}\r\n{raw}", raw.len()));
        }
        let mut inside = |folder: &str| {
            say(&format!("EXAMINE \"{folder}\""));
            let all = say("UID FETCH 1:* (FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (SUBJECT)])");
            say("UNSELECT");
            all
        };

        let servers = Servers { mail: "127.0.0.1".into(), port: REAL_PORT, contacts: String::new() };
        let mut client = Client::connect_to(servers, &format!("{user}@icloud.com"), "secret").unwrap();
        let (validity, _) = client.reader.open("INBOX").unwrap();
        let message = id("INBOX", validity, 2);
        let mut service = Changer::with(client).unwrap();
        let store = TempStore::new("icloud-real");
        let account = Account::new(Provider::ICloud, "pat@icloud.com");
        let mut followed = Followed::new(&mut service, &store, &account);

        followed.set_read(&message, true).unwrap();
        assert!(inside("INBOX").contains("\\Seen"));
        followed.set_read(&message, false).unwrap();
        assert!(!inside("INBOX").contains("\\Seen"));

        let filed = into_bills(&mut followed, &message).unwrap();
        assert_eq!((filed.path.as_str(), filed.made_folder), ("Bills > 2026", true));
        let (left, moved) = (inside("INBOX"), inside("Bills/2026"));
        assert!(left.contains("Bill 1") && !left.contains("Bill 2") && left.contains("Bill 3"), "{left}");
        assert!(moved.contains("Bill 2") && moved.contains("\\Flagged") && moved.contains("01-Dec-2026") && !moved.contains("\\Deleted"), "{moved}");

        assert!(unfile(&mut followed, &message, filed.change()).unwrap());
        let (back, empty) = (inside("INBOX"), inside("Bills/2026"));
        assert!(back.contains("Bill 1") && back.contains("Bill 2") && back.contains("Bill 3") && !empty.contains("Bill"), "{back}{empty}");
    }

    #[test]
    fn an_idle_connection_is_made_again() {
        let (servers, _, log) = fake_icloud(|_| None);
        let mut service = changer(&servers);
        let signed_in = || log.lock().unwrap().iter().filter(|c| *c == "CAPABILITY").count();
        service.folders().unwrap();
        assert_eq!(signed_in(), 1);
        for away in [Duration::hours(1), Duration::hours(-1)] {
            service.used_at -= away;
            service.folders().unwrap();
        }
        assert_eq!(signed_in(), 3);
    }
}
