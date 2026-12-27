use super::*;
use crate::accounts::Account;
use crate::imap::tests::{fake_service, Log};
use crate::phone::tests::Held;
use crate::phone::tidy::{put_back, tidy, To};
use crate::phone::{changer, reader, Changing, SignIn};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Letter {
    /// Gmail's own number. Elsewhere the same letter in two folders is two.
    number: u64,
    subject: String,
    flags: Vec<String>,
    days: i64,
    changed: u64,
}

/// A mail service that keeps mail.
#[derive(Default)]
struct Server {
    folders: BTreeMap<String, BTreeMap<u32, Letter>>,
    validity: u32,
    next: u32,
    changes: u64,
    open: String,
    gmail: bool,
    counts: bool,
    can_move: bool,
}

impl Server {
    fn put(&mut self, folder: &str, letter: Letter) -> u32 {
        self.next += 1;
        self.changes += 1;
        let changed = self.changes;
        self.folders.entry(folder.into()).or_default().insert(self.next, Letter { changed, ..letter });
        self.next
    }
    fn deliver(&mut self, folder: &str, subject: &str, days: i64) -> u32 {
        let letter = Letter { number: 1000 + u64::from(self.next), subject: subject.into(), flags: Vec::new(), days, changed: 0 };
        if self.gmail && folder == "INBOX" {
            self.put("[Gmail]/All Mail", letter.clone());
        }
        self.put(folder, letter)
    }
    fn mark(&mut self, subject: &str, flag: &str) {
        self.changes += 1;
        let changed = self.changes;
        for letter in self.folders.values_mut().flat_map(BTreeMap::values_mut).filter(|l| l.subject == subject) {
            letter.flags.push(flag.into());
            letter.changed = changed;
        }
    }
    fn lose(&mut self, folder: &str, subject: &str) {
        self.changes += 1;
        self.folders.get_mut(folder).unwrap().retain(|_, l| l.subject != subject);
    }
    fn inside(&self, folder: &str) -> Vec<String> {
        let mut found: Vec<_> = self.folders[folder].values().map(|l| l.subject.clone()).collect();
        found.sort();
        found
    }

    fn answer(&mut self, command: &str) -> (Vec<u8>, String) {
        let ok = |before: String| (before.into_bytes(), "OK done".to_string());
        let named = || command.split('"').nth(1).unwrap_or_default().to_string();
        let words: Vec<&str> = command.split(' ').collect();
        let changes = if self.counts { self.changes } else { 0 };
        match words[..] {
            ["LOGIN", ..] => {
                self.open = String::new();
                ok(String::new())
            }
            ["CAPABILITY"] => {
                let extra = [(self.counts, " CONDSTORE ENABLE"), (self.can_move, " MOVE"), (self.gmail, " X-GM-EXT-1")];
                ok(format!("* CAPABILITY IMAP4rev1 UIDPLUS LITERAL+{}\r\n", extra.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<String>()))
            }
            ["LIST", ..] => ok(self.folders.keys().map(|name| {
                let mark = match name.rsplit('/').next().unwrap() {
                    "Sent" => "\\Sent", "Trash" => "\\Trash", "Spam" => "\\Junk", "Archive" => "\\Archive", "All Mail" => "\\All", "Starred" => "\\Flagged", _ => "",
                };
                format!("* LIST ({mark}) \"/\" \"{name}\"\r\n")
            }).collect()),
            ["STATUS", ..] => {
                assert_ne!(self.open, named(), "the answer could be an old one");
                let count = self.folders[&named()].len();
                let counted = if self.counts { format!(" HIGHESTMODSEQ {changes}") } else { String::new() };
                ok(format!("* STATUS \"{}\" (MESSAGES {count} UIDNEXT {} UIDVALIDITY {}{counted})\r\n", named(), self.next + 1, self.validity))
            }
            ["EXAMINE" | "SELECT", ..] => {
                self.open = named();
                let counted = if self.counts { format!("* OK [HIGHESTMODSEQ {changes}] ok\r\n") } else { String::new() };
                ok(format!("* {} EXISTS\r\n* OK [UIDVALIDITY {}] ok\r\n* OK [UIDNEXT {}] ok\r\n{counted}", self.folders[&self.open].len(), self.validity, self.next + 1))
            }
            ["CREATE", ..] => {
                self.folders.insert(named(), BTreeMap::new());
                ok(String::new())
            }
            ["UID", "SEARCH", "UID", from] => {
                let from: u32 = from.trim_end_matches(":*").parse().unwrap();
                let here = &self.folders[&self.open];
                let last = here.keys().next_back().copied();
                let found: BTreeSet<u32> = here.keys().copied().filter(|uid| *uid >= from).chain(last).collect();
                ok(format!("* SEARCH{}\r\n", found.iter().map(|uid| format!(" {uid}")).collect::<String>()))
            }
            ["UID", "SEARCH", "X-GM-MSGID", number] => {
                let found = self.folders[&self.open].iter().filter(|(_, l)| l.number.to_string() == number).map(|(uid, _)| format!(" {uid}"));
                ok(format!("* SEARCH{}\r\n", found.collect::<String>()))
            }
            ["UID", "SEARCH", ..] => {
                let found = self.folders[&self.open].iter().filter(|(_, l)| l.subject.contains(&named())).map(|(uid, _)| format!(" {uid}"));
                ok(format!("* SEARCH{}\r\n", found.collect::<String>()))
            }
            ["FETCH", at, "(UID)"] => {
                let place: usize = at.split(':').next().unwrap().parse().unwrap();
                let uid = self.folders[&self.open].keys().nth(place - 1).unwrap();
                ok(format!("* {place} FETCH (UID {uid})\r\n"))
            }
            ["UID", "FETCH", uids, ..] => {
                let since = command.split("CHANGEDSINCE ").nth(1).map(|n| n.trim_end_matches(')').parse::<u64>().unwrap());
                let asked = |uid: u32| match uids.strip_suffix(":*") {
                    Some(from) => uid >= from.parse().unwrap(),
                    None => uids.split(',').any(|u| u == uid.to_string()),
                };
                let here = self.folders[&self.open].iter().filter(|(uid, l)| asked(**uid) && since.is_none_or(|s| l.changed > s));
                ok(here.map(|(uid, l)| self.fetched(*uid, l, command)).collect())
            }
            ["UID", "STORE", uid, how, ..] => {
                let uid: u32 = uid.parse().unwrap();
                let inner = command.split_once('(').unwrap().1.trim_end_matches(')').trim_matches('"').to_string();
                self.changes += 1;
                let Some(letter) = self.folders[&self.open].get(&uid).cloned() else { return ok(String::new()) };
                if how.ends_with("X-GM-LABELS") {
                    let folder = if inner == "\\Inbox" { "INBOX".to_string() } else { inner };
                    self.folders.get_mut(&folder).unwrap().retain(|_, l| l.number != letter.number);
                    if how.starts_with('+') {
                        self.put(&folder, letter);
                    }
                } else {
                    let (gmail, open) = (self.gmail, self.open.clone());
                    let same = self.folders.iter_mut().filter(|(name, _)| gmail || **name == open).flat_map(|(_, all)| all.values_mut());
                    for l in same.filter(|l| l.number == letter.number) {
                        l.flags.retain(|f| *f != inner);
                        l.flags.extend(how.starts_with('+').then(|| inner.clone()));
                        l.changed = self.changes;
                    }
                }
                ok(String::new())
            }
            ["UID", action @ ("MOVE" | "COPY"), uid, ..] => {
                let uid: u32 = uid.parse().unwrap();
                let (from, to) = (self.open.clone(), named());
                let Some(letter) = self.folders[&from].get(&uid).cloned() else { return ok(String::new()) };
                let new = self.put(&to, letter.clone());
                if action == "MOVE" {
                    if self.gmail && to.ends_with("Trash") {
                        self.folders.iter_mut().filter(|(name, _)| **name != to).for_each(|(_, all)| all.retain(|_, l| l.number != letter.number));
                    } else {
                        self.folders.get_mut(&from).unwrap().remove(&uid);
                        if self.gmail && to == "INBOX" {
                            self.put("[Gmail]/All Mail", letter);
                        }
                    }
                    return ok(format!("* OK [COPYUID {} {uid} {new}] moved\r\n* 1 EXPUNGE\r\n", self.validity));
                }
                (Vec::new(), format!("OK [COPYUID {} {uid} {new}] copied", self.validity))
            }
            ["UID", "EXPUNGE", uid] => {
                assert!(!self.gmail, "Gmail may delete for good what is expunged");
                self.folders.get_mut(&self.open).unwrap().remove(&uid.parse().unwrap());
                ok(String::new())
            }
            _ => ok(String::new()),
        }
    }

    fn fetched(&self, uid: u32, l: &Letter, wanted: &str) -> String {
        let mut out = format!("* 1 FETCH (UID {uid}");
        if wanted.contains("FLAGS") {
            out += &format!(" FLAGS ({})", l.flags.join(" "));
        }
        if wanted.contains("INTERNALDATE") {
            out += &format!(" INTERNALDATE \"{}\"", (Utc::now() - Duration::days(l.days)).format("%e-%b-%Y %H:%M:%S +0000"));
        }
        if wanted.contains("X-GM-MSGID") {
            out += &format!(" X-GM-MSGID {}", l.number);
        }
        if wanted.contains("X-GM-LABELS") {
            let labels = self.folders.iter().filter(|(name, all)| !name.starts_with("[Gmail]") && all.values().any(|o| o.number == l.number));
            out += &format!(" X-GM-LABELS ({})", labels.map(|(name, _)| if name == "INBOX" { r#""\\Inbox""#.to_string() } else { format!("\"{name}\"") }).collect::<Vec<_>>().join(" "));
        }
        let literal = |name: &str, content: &str| format!(" {name} {{{}}}\r\n{content}", content.len());
        if wanted.contains("(TO CC BCC)") {
            out += &literal("BODY[HEADER]", &format!("To: {}@friend.example\r\n\r\n", l.subject.to_lowercase()));
        } else if wanted.contains("PEEK[HEADER") {
            out += &literal("BODY[HEADER]", &format!("From: a@sender.example\r\nSubject: {}\r\n\r\n", l.subject));
        }
        if wanted.contains("PEEK[TEXT]") {
            out += &literal("BODY[TEXT]<0>", "Hello.\r\n");
        }
        if wanted.contains("BODYSTRUCTURE") {
            out += r#" BODYSTRUCTURE (("text" "html" NIL NIL NIL "7bit" 30 1)("application" "pdf" ("name" "bill.pdf") NIL NIL "base64" 8) "mixed")"#;
        }
        for (part, header, content) in [("1", "Content-Type: text/html\r\n\r\n", "<p>Hello <b>you</b></p>"), ("2", "Content-Type: application/pdf; name=bill.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n", "SGVsbG8=")] {
            if wanted.contains(&format!("PEEK[{part}.MIME]")) {
                out += &literal(&format!("BODY[{part}.MIME]"), header);
            }
            if wanted.contains(&format!("PEEK[{part}]<")) {
                out += &literal(&format!("BODY[{part}]<0>"), content);
            }
        }
        out + ")\r\n"
    }
}

type Shared = Arc<Mutex<Server>>;

/// `spoil` can replace the answer to a command, which is then not carried out.
fn service(server: Server, spoil: impl Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync + 'static) -> (Shared, u16, Log) {
    let shared: Shared = Arc::new(Mutex::new(server));
    let held = shared.clone();
    let (port, log) = fake_service(move |command| spoil(command).unwrap_or_else(|| held.lock().unwrap().answer(command)));
    (shared, port, log)
}

fn ordinary() -> Server {
    let mut server = Server { validity: 7, counts: true, can_move: true, ..Default::default() };
    for (folder, subject, days) in [("Sent", "Ann", 5), ("INBOX", "one", 3), ("INBOX", "two", 2), ("Archive", "old", 40), ("Trash", "gone", 1), ("Spam", "prize", 1), ("Bills", "bill", 9)] {
        server.deliver(folder, subject, days);
    }
    server.folders.insert("Starred".into(), BTreeMap::new());
    server
}
fn gmail() -> Server {
    let mut server = Server { validity: 7, counts: true, can_move: true, gmail: true, ..Default::default() };
    for folder in ["[Gmail]/All Mail", "[Gmail]/Trash", "[Gmail]/Spam", "[Gmail]/Sent", "[Gmail]/Starred", "Bills"] {
        server.folders.insert(folder.into(), BTreeMap::new());
    }
    server.deliver("INBOX", "one", 3);
    server.deliver("INBOX", "two", 2);
    server.deliver("[Gmail]/All Mail", "old", 40);
    server
}

fn sign_in(port: u16) -> SignIn {
    SignIn::Password { provider: Provider::Other, address: "pat@x.example".into(), password: "secret".into(), server: Some(("127.0.0.1".into(), port)) }
}
fn connect(port: u16) -> Box<dyn Reading> {
    reader(&sign_in(port)).unwrap().1
}
fn login(port: u16) -> Login {
    Login { host: "127.0.0.1".into(), port, user: "pat".into(), password: "secret".into(), words: crate::imap::Words::of(Provider::Gmail) }
}
fn connect_gmail(port: u16) -> Mail {
    let login = login(port);
    let reader = login.connect().unwrap();
    Mail::new(login, reader, Provider::Gmail, "pat@gmail.com".into()).unwrap()
}
fn synced(mail: &mut dyn Reading) -> Held {
    let mut held = Held::default();
    mail.sync(&mut held).unwrap();
    held
}

#[test]
fn the_first_sync_reads_everything_without_asking_for_a_change() {
    let (_, port, log) = service(ordinary(), |_| None);
    let held = synced(&mut *connect(port));
    assert_eq!(held.inside("INBOX"), ["one", "two"]);
    assert_eq!((held.inside("Archive"), held.inside("Trash"), held.inside("Spam"), held.inside("Bills")), (vec!["old".into()], vec!["gone".into()], vec!["prize".into()], vec!["bill".into()]));
    assert_eq!(held.written_to, ["pat@x.example", "ann@friend.example"]);
    assert!(held.folders.iter().all(|f| f.name != "Starred"), "a view repeats what is elsewhere");
    assert!(held.inside("Sent").is_empty(), "only who it went to");
    let (message, marks) = &held.messages[&held.id_of("one")];
    assert_eq!((message.from_email.as_str(), message.preview.as_str(), message.auth, marks.unread), ("a@sender.example", "Hello.", phishing::Auth::Untrusted, true));
    for command in log.lock().unwrap().iter() {
        let reads = ["CAPABILITY", "ENABLE CONDSTORE", "LIST ", "STATUS ", "EXAMINE ", "FETCH ", "UID FETCH ", "UID SEARCH "].iter().any(|start| command.starts_with(start));
        assert!(reads && !command.replace("BODY.PEEK[", "").contains("BODY["), "{command}");
    }
}

#[test]
fn later_syncs_bring_only_what_changed() {
    for counts in [true, false] {
        let (server, port, log) = service(Server { counts, ..ordinary() }, |_| None);
        let mut mail = connect(port);
        let mut held = synced(&mut *mail);
        {
            let mut server = server.lock().unwrap();
            server.deliver("INBOX", "three", 0);
            server.mark("one", "\\Seen");
            server.mark("one", "\\Flagged");
            server.lose("INBOX", "two");
            server.deliver("Sent", "Bob", 0);
        }
        log.lock().unwrap().clear();
        mail.sync(&mut held).unwrap();
        assert_eq!(held.inside("INBOX"), ["one", "three"]);
        let marks = held.messages[&held.id_of("one")].1;
        assert!(!marks.unread && marks.starred, "counts {counts}");
        assert_eq!(held.written_to.last().unwrap(), "bob@friend.example");
        let read = log.lock().unwrap().iter().filter(|c| c.contains("FROM REPLY-TO")).count();
        assert_eq!(read, 1, "only the new message was read");

        log.lock().unwrap().clear();
        mail.sync(&mut held).unwrap();
        let opened = log.lock().unwrap().iter().filter(|c| c.starts_with("EXAMINE")).count();
        assert_eq!(opened <= 1, counts, "nothing changed, and at most the folder that is still open is opened again");
    }
}

#[test]
fn a_bad_answer_never_drops_a_message() {
    type Answer = (Vec<u8>, String);
    let bad: [(&str, Option<Answer>); 5] = [
        ("refused", Some((Vec::new(), "NO [UNAVAILABLE] later".into()))),
        ("no list at all", Some((Vec::new(), "OK done".into()))),
        ("too few", Some((b"* SEARCH\r\n".to_vec(), "OK done".into()))),
        ("hangs up", Some((b"* BYE bye\r\n".to_vec(), "OK done".into()))),
        ("unreadable", Some((format!("* SEARCH {}\r\n", "(".repeat(100)).into_bytes(), "OK done".into()))),
    ];
    for (what, answer) in bad {
        let spoiled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let on = spoiled.clone();
        let (server, port, _) = service(ordinary(), move |c| answer.clone().filter(|_| c.starts_with("UID SEARCH UID 1:*") && on.load(std::sync::atomic::Ordering::SeqCst)));
        let mut mail = connect(port);
        let mut held = synced(&mut *mail);
        let before = held.messages.len();
        server.lock().unwrap().mark("one", "\\Seen");
        spoiled.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = mail.sync(&mut held);
        assert_eq!(held.messages.len(), before, "{what}");
        spoiled.store(false, std::sync::atomic::Ordering::SeqCst);
        mail.sync(&mut held).unwrap();
        assert!(!held.messages[&held.id_of("one")].1.unread, "{what}: found out the next time");
    }
}

#[test]
fn a_folder_that_was_made_anew_is_read_again() {
    let (server, port, _) = service(ordinary(), |_| None);
    let mut mail = connect(port);
    let mut held = synced(&mut *mail);
    let before = held.id_of("one");
    server.lock().unwrap().validity = 8;
    mail.sync(&mut held).unwrap();
    assert_eq!(held.inside("INBOX"), ["one", "two"]);
    assert_ne!(held.id_of("one"), before);
    assert!(mail.read(&before, false).unwrap().is_none(), "the old number could be another message's");
}

#[test]
fn a_long_inbox_is_read_to_its_end_and_goes_on_after_an_interruption() {
    let mut server = ordinary();
    (0..2_500).for_each(|i| _ = server.deliver("INBOX", &format!("letter {i}"), 100));
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let cut = move |c: &str| (c.contains("FROM REPLY-TO") && asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 9).then(|| (b"* BYE bye\r\n".to_vec(), "OK done".to_string()));
    let (_, port, log) = service(server, cut);
    let mut mail = connect(port);
    let mut held = Held::default();
    assert_eq!(mail.sync(&mut held).unwrap_err().kind, Kind::Offline);
    held.lose();
    let so_far = held.inside("INBOX").len();
    assert!(so_far > 200 && so_far < 2_502, "{so_far}");
    assert_eq!(held.before_people, 200, "people are read right after the newest");
    log.lock().unwrap().clear();
    mail.sync(&mut held).unwrap();
    assert_eq!(held.inside("INBOX").len(), 2_502);
    let asked_again: usize = log.lock().unwrap().iter().filter(|c| c.contains("FROM REPLY-TO")).map(|c| c.split(' ').nth(2).unwrap().split(',').count()).sum();
    assert!(asked_again <= 2_502 + 5 - so_far, "{asked_again} were asked for after {so_far}");
}

#[test]
fn older_mail_of_a_folder_comes_when_it_is_asked_for() {
    let mut server = ordinary();
    (0..900).for_each(|i| _ = server.deliver("Bills", &format!("bill {i}"), 100));
    let (_, port, _) = service(server, |_| None);
    let mut mail = connect(port);
    let mut held = synced(&mut *mail);
    assert_eq!(held.inside("Bills").len(), KEEP_IN_FOLDER);
    let bills = held.folder("Bills");
    assert!(mail.older(&bills, &mut held).unwrap());
    assert_eq!(held.inside("Bills").len(), KEEP_IN_FOLDER + PAGE);
    while mail.older(&bills, &mut held).unwrap() {}
    assert_eq!(held.inside("Bills").len(), 901);
    mail.sync(&mut held).unwrap();
    assert_eq!(held.inside("Bills").len(), 901, "and stays");
    let sent = held.folder("Sent");
    mail.older(&sent, &mut held).unwrap();
    assert_eq!(held.inside("Sent"), ["Ann"]);
}

#[test]
fn a_message_that_cannot_be_read_does_not_hide_the_others() {
    let (_, port, _) = service(ordinary(), |c| {
        let hostile = c.contains("FROM REPLY-TO") && c.split(' ').nth(2).unwrap().split(',').any(|uid| uid == "2");
        hostile.then(|| (format!("* 1 FETCH (UID 2 {}", "(".repeat(100)).into_bytes(), "OK done".into()))
    });
    let held = synced(&mut *connect(port));
    assert_eq!(held.inside("INBOX"), ["This message couldn't be read", "two"]);
}

#[test]
fn a_message_is_read_with_its_text_and_attachments() {
    let (_, port, _) = service(ordinary(), |_| None);
    let mut mail = connect(port);
    let held = synced(&mut *mail);
    let id = held.id_of("one");
    let content = mail.read(&id, true).unwrap().unwrap();
    assert_eq!(content.html.trim(), "<p>Hello <b>you</b></p>");
    assert_eq!((content.files[0].name.as_str(), content.files[0].part.as_str(), content.files[0].kind.as_str()), ("bill.pdf", "2", "application/pdf"));
    assert_eq!(mail.file(&id, "2").unwrap(), b"Hello");
    for bad in ["", "2.MIME", "9"] {
        assert!(mail.file(&id, bad).is_err(), "{bad}");
    }
    assert!(mail.headers(&id).unwrap().unwrap().iter().any(|h| h.name == "Subject" && h.value == "one"));
    assert!(mail.read("x", false).unwrap().is_none());
}

#[test]
fn a_search_finds_mail_in_every_folder_but_trash_and_spam() {
    let mut server = ordinary();
    (0..700).for_each(|i| _ = server.deliver("Bills", &format!("bill {i}"), 100));
    server.deliver("Trash", "bill gone", 1);
    let (_, port, _) = service(server, |_| None);
    let mut mail = connect(port);
    let mut held = synced(&mut *mail);
    assert!(!held.inside("Bills").contains(&"bill".to_string()), "too old to be kept");
    let subjects = |ids: Vec<String>, held: &Held| ids.iter().map(|id| held.messages[id].0.subject.clone()).collect::<Vec<_>>();
    let found = mail.search("ol", &mut held).unwrap();
    assert_eq!(subjects(found, &held), ["old"]);
    let found = mail.search("bill 1", &mut held).unwrap();
    assert!(found.len() == MAX_FOUND && !subjects(found, &held).contains(&"bill gone".to_string()));
    let before = held.messages.len();
    mail.sync(&mut held).unwrap();
    assert_eq!(held.messages.len(), before, "what a search brought stays");
}

fn change(port: u16) -> Box<dyn Changing> {
    changer(&sign_in(port), &Account::new(Provider::Other, "pat@x.example")).unwrap()
}

#[test]
fn a_message_is_archived_and_trashed_with_or_without_a_move_command() {
    for can_move in [true, false] {
        let (server, port, log) = service(Server { can_move, ..ordinary() }, |_| None);
        let id = synced(&mut *connect(port)).id_of("one");
        let mut hands = change(port);
        let done = tidy(&mut *hands, &id, &To::Trash).unwrap();
        assert_eq!(server.lock().unwrap().inside("INBOX"), ["two"]);
        assert_eq!(server.lock().unwrap().inside("Trash"), ["gone", "one"]);
        let now = done.now.clone().unwrap();
        let held = synced(&mut *connect(port));
        assert_eq!(held.id_of("one"), now, "the next sync finds it under the id that was given");
        assert!(put_back(&mut *hands, &now, &done.change).unwrap().is_some());
        assert_eq!(server.lock().unwrap().inside("INBOX"), ["one", "two"]);
        let log = log.lock().unwrap();
        assert_eq!((log.iter().any(|c| c.starts_with("UID MOVE")), log.iter().any(|c| c.starts_with("UID EXPUNGE"))), (can_move, !can_move));
    }
}

#[test]
fn a_star_and_a_missing_archive_are_made() {
    let mut without = ordinary();
    without.folders.remove("Archive");
    let trash = without.folders.remove("Trash").unwrap();
    without.folders.insert("INBOX/Trash".into(), trash);
    let (server, port, _) = service(without, |_| None);
    let id = synced(&mut *connect(port)).id_of("one");
    let mut hands = change(port);
    hands.set_star(&id, true).unwrap();
    assert!(server.lock().unwrap().folders["INBOX"].values().any(|l| l.subject == "one" && l.flags == ["\\Flagged"]));
    tidy(&mut *hands, &id, &To::Archive).unwrap();
    assert_eq!(server.lock().unwrap().inside("INBOX/Archive"), ["one"]);
    assert_eq!(hands.set_star(&id, false).unwrap_err().kind, Kind::Gone);
}

#[test]
fn in_gmail_a_message_in_two_folders_is_one() {
    let (server, port, log) = service(gmail(), |_| None);
    let mut mail = connect_gmail(port);
    let mut held = synced(&mut mail);
    assert_eq!((held.messages.len(), held.inside("INBOX").len(), held.inside("All Mail").len()), (3, 2, 3));
    assert_eq!(held.id_of("one"), format!("{:x}", 1000), "the id that Gmail's own API gives");
    assert_eq!(log.lock().unwrap().iter().filter(|c| c.contains("FROM REPLY-TO")).count(), 2, "none was read twice");
    assert!(held.folders.iter().any(|f| f.holds_all && f.role == Role::Archive) && held.folders.iter().all(|f| f.name != "Starred"));
    assert!(mail.read(&held.id_of("one"), false).unwrap().is_some());

    server.lock().unwrap().lose("INBOX", "one");
    mail.sync(&mut held).unwrap();
    assert_eq!((held.inside("INBOX"), held.inside("All Mail").len()), (vec!["two".to_string()], 3), "archived in another app");
}

#[test]
fn in_gmail_mail_is_moved_by_its_labels_and_never_expunged() {
    let (server, port, log) = service(gmail(), |_| None);
    let held = synced(&mut connect_gmail(port));
    let (id, bills) = (held.id_of("one"), held.folder("Bills"));
    let login = login(port);
    let reader = login.connect().unwrap();
    let mut hands = crate::phone::gmail::Changer::new(login, reader).unwrap();
    let inside = |folder: &str| server.lock().unwrap().inside(folder);

    let filed = tidy(&mut hands, &id, &To::Folder(bills)).unwrap();
    assert_eq!((inside("INBOX"), inside("Bills"), inside("[Gmail]/All Mail").len()), (vec!["two".into()], vec!["one".to_string()], 3));
    put_back(&mut hands, &id, &filed.change).unwrap().unwrap();
    assert_eq!((inside("INBOX"), inside("Bills").len()), (vec!["one".into(), "two".to_string()], 0));

    let archived = tidy(&mut hands, &id, &To::Archive).unwrap();
    assert_eq!((inside("INBOX"), inside("[Gmail]/All Mail").len()), (vec!["two".to_string()], 3));
    put_back(&mut hands, &id, &archived.change).unwrap().unwrap();

    let trashed = tidy(&mut hands, &id, &To::Trash).unwrap();
    assert_eq!((inside("INBOX"), inside("[Gmail]/All Mail").len(), inside("[Gmail]/Trash")), (vec!["two".to_string()], 2, vec!["one".to_string()]));
    put_back(&mut hands, &id, &trashed.change).unwrap().unwrap();
    assert_eq!((inside("INBOX"), inside("[Gmail]/Trash").len()), (vec!["one".to_string(), "two".into()], 0));

    hands.set_star(&id, true).unwrap();
    assert!(server.lock().unwrap().folders["INBOX"].values().any(|l| l.subject == "one" && l.flags.contains(&"\\Flagged".to_string())));
    assert!(!log.lock().unwrap().iter().any(|c| c.contains("EXPUNGE") || c.contains("Deleted")));
    assert_eq!(tidy(&mut hands, "ffff", &To::Trash).unwrap_err().kind, Kind::Gone);
}

/// Needs the mail server that docs/TESTING.md says how to start.
#[test]
#[ignore]
#[cfg(feature = "stand-in")]
fn a_real_mail_server_is_mirrored_tidied_and_left_as_it_was() {
    use crate::icloud::tests::real_mail_server;
    let user = format!("sue{}", std::process::id());
    let mut say = real_mail_server(&user);
    for n in 1..=250 {
        let raw = format!("From: a@sender.example\r\nSubject: Letter {n}\r\n\r\nHello {n}, Gr=C3=BC=C3=9Fe\r\n");
        say(&format!("APPEND INBOX () {{{}+}}\r\n{raw}", raw.len()));
    }
    let count = |say: &mut dyn FnMut(&str) -> String, folder: &str| say(&format!("STATUS {folder} (MESSAGES UNSEEN)"));
    let before = count(&mut say, "INBOX");
    // Over TLS, unlike the other tests here.
    let sign_in = SignIn::Password { provider: Provider::Other, address: format!("{user}@icloud.com"), password: "secret".into(), server: Some(("localhost".into(), 31993)) };
    let mut mail = reader(&sign_in).unwrap().1;
    let mut held = synced(&mut *mail);
    assert_eq!(held.inside("INBOX").len(), 250);
    assert!(mail.read(&held.id_of("Letter 7"), true).unwrap().unwrap().plain.contains("Hello 7"));
    assert_eq!(mail.search("Hello 77", &mut held).unwrap().len(), 1);
    mail.search("Grüße", &mut held).unwrap();
    assert_eq!(count(&mut say, "INBOX"), before, "reading changed something");

    let mut hands = changer(&sign_in, &Account::new(Provider::Other, &format!("{user}@icloud.com"))).unwrap();
    let id = held.id_of("Letter 9");
    let done = tidy(&mut *hands, &id, &To::Archive).unwrap();
    hands.set_star(done.now.as_ref().unwrap(), true).unwrap();
    mail.sync(&mut held).unwrap();
    assert_eq!((held.inside("INBOX").len(), held.inside("Archive")), (249, vec!["Letter 9".to_string()]));
    assert_eq!(held.id_of("Letter 9"), done.now.clone().unwrap());
    assert!(held.messages[&held.id_of("Letter 9")].1.starred);
    put_back(&mut *hands, done.now.as_ref().unwrap(), &done.change).unwrap().unwrap();
    say("SELECT INBOX");
    say("STORE 1:3 +FLAGS (\\Seen)");
    say("UNSELECT");
    mail.sync(&mut held).unwrap();
    assert_eq!((held.inside("INBOX").len(), held.messages.values().filter(|(_, marks)| !marks.unread).count()), (250, 3));
}
