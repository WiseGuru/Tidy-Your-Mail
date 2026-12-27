//! Files iCloud mail and marks it as read: `imap::Filer` does the work.

use super::Client;
use crate::imap::Filer;

/// Signs in to change mail.
pub struct Changer;

impl Changer {
    pub fn connect(address: &str, password: &str) -> Result<Filer, String> {
        Self::with(Client::connect(address, password)?)
    }

    fn with(client: Client) -> Result<Filer, String> {
        Ok(Filer::new(client.login(), client.reader)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filing::Service;
    use crate::imap::{Filer, mail::{folder_key, id}};
    use crate::icloud::Servers;
    use crate::problem::{Kind, Problem};
    use chrono::{Duration, Utc};
    use crate::accounts::{tests::TempStore, Account};
    use crate::carddav::tests::fake_contacts;
    use crate::filing::{file, put, unfile, Filed, Filing, Layout, Place, Put, Topic};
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

    fn changer(servers: &Servers) -> Filer {
        Changer::with(Client::connect_to(servers.clone(), "pat@icloud.com", "secret").unwrap()).unwrap()
    }
    fn uids(mail: &Mail, folder: &str) -> Vec<u32> {
        mail.lock().unwrap()[folder].keys().copied().collect()
    }
    fn into_bills(service: &mut dyn Service, message: &str) -> Result<Filed, Problem> {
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
    fn a_message_goes_to_trash_or_out_of_junk_and_comes_back() {
        let (servers, mail, _) = fake_icloud(|_| None);
        mail.lock().unwrap().insert("Junk".into(), [(9, Vec::new())].into());
        let store = TempStore::new("icloud-put");
        let account = Account::new(Provider::ICloud, "pat@icloud.com");
        let mut service = changer(&servers);
        let count = |folder: &str| uids(&mail, folder).len();
        for (start, to, path, target) in [(id("INBOX", 7, 5), Put::Trash, "Deleted Messages", "Deleted Messages"), (id("Junk", 7, 9), Put::Inbox, "Inbox", "INBOX")] {
            let mut followed = Followed::new(&mut service, &store, &account);
            let before = count(target);
            let filed = put(&mut followed, &start, to).unwrap();
            assert_eq!((filed.path.as_str(), count(target)), (path, before + 1));
            assert!(unfile(&mut followed, &start, filed.change()).unwrap());
            assert_eq!((count(target), count("INBOX"), count("Junk")), (before, 2, 1));
        }
    }

    #[test]
    fn a_message_that_was_moved_elsewhere_is_left_there() {
        let (servers, mail, _) = fake_icloud(|_| None);
        let mut service = changer(&servers);
        let why = Problem::new(Kind::Gone, "That message isn't in iCloud Mail any more. Check mail again.");
        for gone in [id("INBOX", 7, 99), id("INBOX", 8, 5), id("INBOX", 7, 4), "x".into()] {
            assert_eq!(into_bills(&mut service, &gone).unwrap_err(), why);
            assert_eq!(service.set_read(&gone, true).unwrap_err(), why);
        }
        assert!(into_bills(&mut service, &id("Deleted Messages", 7, 1)).unwrap_err().text.contains("Trash or Spam"));
        assert_eq!(uids(&mail, "INBOX"), [4, 5]);
        assert!(!mail.lock().unwrap().contains_key("Bills/2026"), "no folder is made for nothing");
    }

    #[test]
    fn a_message_stays_unless_its_copy_is_confirmed() {
        for (answer, said) in [("NO full", "still where it was"), ("OK done", "didn't confirm")] {
            let (servers, mail, _) = fake_icloud(move |c| c.starts_with("UID COPY").then_some(answer));
            let why = into_bills(&mut changer(&servers), &id("INBOX", 7, 5)).unwrap_err();
            assert!(why.text.contains(said), "{why}");
            assert_eq!(uids(&mail, "INBOX"), [4, 5]);
        }
        let (servers, mail, _) = fake_icloud(|c| c.starts_with("UID EXPUNGE").then_some("NO not now"));
        assert_eq!(into_bills(&mut changer(&servers), &id("INBOX", 7, 5)).unwrap_err().text, "The message was copied to the folder, but iCloud didn't remove it from where it was. It may be in both now, so look in iCloud Mail.");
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
