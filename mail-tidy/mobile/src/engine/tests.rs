use super::*;
use mail_tidy_core::flags::Flag;
use mail_tidy_core::filing::{Folders, Service as Filing};
use mail_tidy_core::phishing::{Auth, Body};
use mail_tidy_core::phone::{File, Folder, Marks, Mirror};
use mail_tidy_core::source::Header;
use mail_tidy_core::{DateTime, Message};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;

mod ai;

const FRIEND: &str = "nora@family.example";
const ACCOUNT: &str = "pat@x.example";

#[derive(Clone)]
struct Letter {
    message: Message,
    html: String,
}

/// A mail service in memory that numbers its mail, so that moving gives a new id.
#[derive(Default)]
struct Mail {
    folders: BTreeMap<&'static str, BTreeMap<u32, Letter>>,
    next: u32,
    offline: bool,
    refuses: bool,
    read_only: bool,
    log: Vec<String>,
}
type Shared = Arc<Mutex<Mail>>;

fn now() -> DateTime<Utc> {
    Utc::now()
}

impl Mail {
    fn deliver(&mut self, folder: &'static str, from: &str, subject: &str, days: i64) {
        self.next += 1;
        let message = Message {
            from_name: "Someone".into(), from_email: from.into(), subject: subject.into(), preview: "Hello".into(), received_at: now() - Duration::days(days), unread: true,
            auth: Auth::Pass, ..Default::default()
        };
        self.folders.get_mut(folder).unwrap().insert(self.next, Letter { message, html: format!("<p>Text of {subject}</p>") });
    }
    /// Mail from a mailing list.
    fn deliver_list(&mut self, from: &str, subject: &str, days: i64) {
        self.deliver("inbox", from, subject, days);
        let sent = self.folders.get_mut("inbox").unwrap().get_mut(&self.next).unwrap();
        sent.message.bulk = true;
        sent.message.from_name = "Weekly".into();
    }
    fn with_html(&mut self, subject: &str, html: &str) {
        self.folders.values_mut().flat_map(BTreeMap::values_mut).find(|l| l.message.subject == subject).unwrap().html = html.into();
    }
    fn find(&mut self, id: &str) -> Option<(&'static str, u32)> {
        let mut parts = id.split('-');
        let (folder, uid) = (parts.next()?, parts.nth(1)?.parse().ok()?);
        self.folders.iter().find(|(name, all)| **name == folder && all.contains_key(&uid)).map(|(name, _)| (*name, uid))
    }
    fn up(&self) -> Result<(), Problem> {
        if self.offline { Err(Problem::new(Kind::Offline, "No connection.")) } else { Ok(()) }
    }
    fn inside(&self, folder: &str) -> Vec<String> {
        let mut all: Vec<_> = self.folders[folder].values().map(|l| l.message.subject.clone()).collect();
        all.sort();
        all
    }
    fn listed() -> Vec<Folder> {
        let folder = |id: &str, role| Folder { id: id.into(), parent: None, name: id.into(), role, holds_all: false };
        vec![folder("inbox", Role::Inbox), folder("archive", Role::Archive), folder("trash", Role::Trash), folder("spam", Role::Spam), folder("sent", Role::Sent), folder("bills", Role::Other)]
    }
}

struct Reader(Shared);
struct Hands(Shared);

impl Reading for Reader {
    fn sync(&mut self, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        let mail = locked(&self.0);
        mail.up()?;
        mirror.set_folders(&Mail::listed())?;
        for (folder, letters) in mail.folders.iter().filter(|(name, _)| **name != "sent") {
            let known = mirror.numbers(folder)?;
            for uid in known.keys().filter(|uid| !letters.contains_key(uid)) {
                mirror.take_out(folder, *uid)?;
            }
            for (uid, l) in letters {
                let (id, marks) = (format!("{folder}-1-{uid}"), Marks { unread: l.message.unread, starred: l.message.pinned, ..Default::default() });
                if mirror.has(&id)? { mirror.set_marks(&id, marks)? } else { mirror.add(Message { id: id.clone(), ..l.message.clone() }, marks)? }
                mirror.put_in(&id, folder, *uid)?;
            }
            mirror.keep()?;
        }
        mirror.add_written_to(&mail.folders["sent"].values().map(|l| l.message.from_email.clone()).collect::<Vec<_>>())?;
        mirror.set_state(PEOPLE_READ, "yes")
    }
    fn older(&mut self, _: &str, _: &mut dyn Mirror) -> Result<bool, Problem> {
        Ok(false)
    }
    fn read(&mut self, id: &str, _: bool) -> Result<Option<Content>, Problem> {
        let mut mail = locked(&self.0);
        mail.up()?;
        mail.log.push(format!("read {id}"));
        let Some((folder, uid)) = mail.find(id) else { return Ok(None) };
        let html = mail.folders[folder][&uid].html.clone();
        let body = Body { password_box: html.contains("password"), ..Default::default() };
        let file = |part: &str, name: &str| File { part: part.into(), name: name.into(), kind: "application/pdf".into(), size: 5, content_id: String::new() };
        let files = vec![file("2", "bill.pdf"), file("3", "bill.pdf.exe")];
        Ok(Some(Content { html, plain: String::new(), files, body }))
    }
    fn headers(&mut self, _: &str) -> Result<Option<Vec<Header>>, Problem> {
        Ok(Some(Vec::new()))
    }
    fn file(&mut self, _: &str, part: &str) -> Result<Vec<u8>, Problem> {
        Ok(part.into())
    }
    fn search(&mut self, _: &str, _: &mut dyn Mirror) -> Result<Vec<String>, Problem> {
        Ok(Vec::new())
    }
}

impl Filing for Hands {
    fn folders(&mut self) -> Result<Folders, Problem> {
        locked(&self.0).up()?;
        Ok(Folders::from(&Mail::listed()[..]))
    }
    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem> {
        let found = locked(&self.0).find(message);
        found.map(|(folder, _)| vec![folder.to_string()]).ok_or_else(|| Problem::new(Kind::Gone, "Gone."))
    }
    fn make_folder(&mut self, _: &Folders, _: &str, _: &str) -> Result<String, Problem> {
        unreachable!()
    }
    fn relocate(&mut self, message: &str, add: &[String], _: &[String]) -> Result<Option<String>, Problem> {
        let mut mail = locked(&self.0);
        if mail.refuses {
            return Err("The service said no.".into());
        }
        let (folder, uid) = mail.find(message).unwrap();
        let letter = mail.folders.get_mut(folder).unwrap().remove(&uid).unwrap();
        mail.next += 1;
        let new = mail.next;
        mail.folders.iter_mut().find(|(name, _)| **name == add[0]).unwrap().1.insert(new, letter);
        mail.log.push(format!("{folder} to {}", add[0]));
        Ok(Some(format!("{}-1-{new}", add[0])))
    }
    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem> {
        let mut mail = locked(&self.0);
        mail.up()?;
        let (folder, uid) = mail.find(message).ok_or_else(|| Problem::new(Kind::Gone, "Gone."))?;
        mail.folders.get_mut(folder).unwrap().get_mut(&uid).unwrap().message.unread = !read;
        mail.log.push(format!("read {read}"));
        Ok(())
    }
}
impl Changing for Hands {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem> {
        let mut mail = locked(&self.0);
        mail.up()?;
        let (folder, uid) = mail.find(message).unwrap();
        mail.folders.get_mut(folder).unwrap().get_mut(&uid).unwrap().message.pinned = on;
        Ok(())
    }
    fn one_folder_only(&self) -> bool {
        true
    }
    fn make_archive(&mut self) -> Result<String, Problem> {
        unreachable!()
    }
}

struct Fake(Shared);
impl Services for Fake {
    fn reader(&self, sign_in: &SignIn) -> Result<(Account, Box<dyn Reading>), Problem> {
        locked(&self.0).up()?;
        let SignIn::Password { password, address, .. } = sign_in else { unreachable!() };
        if password != "secret" {
            return Err(Problem::new(Kind::SignIn, "Wrong password."));
        }
        Ok((Account::new(Provider::ICloud, address), Box::new(Reader(self.0.clone()))))
    }
    fn changer(&self, _: &SignIn, _: &Account) -> Result<Box<dyn Changing>, Problem> {
        let mail = locked(&self.0);
        mail.up()?;
        if mail.read_only { Err("Only reading works here.".into()) } else { Ok(Box::new(Hands(self.0.clone()))) }
    }
}

#[derive(Default)]
struct Keys(Mutex<HashMap<String, String>>);
impl SignIns for Keys {
    fn get(&self, account: String) -> Option<String> {
        locked(&self.0).get(&account).cloned()
    }
    fn put(&self, account: String, secret: String) {
        locked(&self.0).insert(account, secret);
    }
    fn remove(&self, account: String) {
        locked(&self.0).remove(&account);
    }
}
struct Quiet;
impl Watcher for Quiet {
    fn changed(&self) {}
    fn progress(&self, _: String, _: String, _: u32, _: u32) {}
}

struct App {
    engine: Engine,
    mail: Shared,
    keys: Arc<Keys>,
    folder: PathBuf,
    id: String,
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn form(address: &str) -> SignInForm {
    SignInForm { service: Service::ICloud, address: address.into(), secret: "secret".into(), server: String::new(), port: 993 }
}

impl App {
    /// Connected, but not synced.
    fn new(fill: impl FnOnce(&mut Mail)) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!("mail-tidy-mobile-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let mut mail = Mail::default();
        ["inbox", "archive", "trash", "spam", "sent", "bills"].into_iter().for_each(|f| _ = mail.folders.insert(f, BTreeMap::new()));
        fill(&mut mail);
        let (mail, keys) = (Arc::new(Mutex::new(mail)), Arc::new(Keys::default()));
        let engine = Engine::with(folder.clone(), Box::new(Fake(mail.clone())), keys.clone(), Arc::new(Quiet)).unwrap();
        let id = engine.connect(form(ACCOUNT)).unwrap();
        App { engine, mail, keys, folder, id }
    }
    fn synced(fill: impl FnOnce(&mut Mail)) -> Self {
        let app = Self::new(fill);
        app.sync();
        app
    }
    fn sync(&self) {
        assert!(self.engine.sync(self.id.clone()).unwrap());
    }
    /// As after the app was closed and opened again.
    fn reopen(&mut self) {
        self.engine = Engine::with(self.folder.clone(), Box::new(Fake(self.mail.clone())), self.keys.clone(), Arc::new(Quiet)).unwrap();
    }
    fn rows(&self) -> Vec<Row> {
        let inbox = self.engine.inbox(100).unwrap();
        inbox.sections.into_iter().chain([inbox.possible_scams, inbox.likely_spam]).flat_map(|s| s.rows).chain(inbox.later).chain(inbox.new).collect()
    }
    fn row(&self, subject: &str) -> Row {
        self.rows().into_iter().find(|r| r.subject == subject).unwrap_or_else(|| panic!("{subject} isn't in the inbox"))
    }
    fn subjects(&self) -> Vec<String> {
        let mut all: Vec<_> = self.rows().into_iter().map(|r| r.subject).collect();
        all.sort();
        all
    }
    fn act(&self, subject: &str, action: Action) -> i64 {
        self.engine.act(self.id.clone(), self.row(subject).id, action).unwrap()
    }
    fn there(&self, folder: &str) -> Vec<String> {
        locked(&self.mail).inside(folder)
    }
}

fn ordinary(mail: &mut Mail) {
    mail.deliver("sent", FRIEND, "to a friend", 9);
    mail.deliver("inbox", FRIEND, "dinner", 1);
    mail.deliver("inbox", "ann@stranger.example", "hello", 2);
    mail.deliver("inbox", "bo@stranger.example", "trick", 3);
    mail.with_html("trick", "<p>Your password: <a href='https://evil.example'>here</a></p>");
}

#[test]
fn a_topic_with_enough_list_mail_gets_its_own_section() {
    let app = App::synced(|mail| {
        for n in 1..=3 {
            mail.deliver_list("news@allrecipes.com", &format!("dish {n}"), n);
        }
        for n in 4..=5 {
            mail.deliver_list("news@nytimes.com", &format!("paper {n}"), n);
        }
        mail.deliver_list("news@plain.example", "other", 6);
        mail.deliver("sent", FRIEND, "to a friend", 9);
        mail.deliver("inbox", FRIEND, "recipes for dinner", 7);
    });
    let inbox = app.engine.inbox(2).unwrap();
    let lists: Vec<_> = inbox.sections.iter().filter(|s| s.group == GroupName::Rest).map(|s| (s.topic.as_deref(), s.total, s.rows.len())).collect();
    assert_eq!(lists, [(Some("Recipes"), 3, 2), (None, 3, 2)]);
    assert_eq!(app.row("paper 4").topic.as_deref(), Some("News"));
    assert_eq!((app.row("other").topic, app.row("recipes for dinner").topic), (None, None));
}

#[test]
fn a_sync_puts_mail_in_groups_and_finds_a_scam_by_its_text() {
    let app = App::synced(ordinary);
    let group = |subject| app.row(subject).group.unwrap();
    assert_eq!((group("dinner"), group("hello"), group("trick")), (GroupName::OthersKnown, GroupName::NotSure, GroupName::PossibleScams));
    assert!(app.rows().iter().all(|r| r.checked));
    let inbox = app.engine.inbox(100).unwrap();
    assert_eq!((inbox.possible_scams.total, inbox.sections.len(), inbox.new.len()), (1, 2, 0));
    let account = &app.engine.accounts().unwrap()[0];
    assert!(account.checked_at.is_some() && account.problem.is_none() && account.sorted);
}

#[test]
fn before_the_people_are_known_nothing_is_in_a_group() {
    let app = App::new(ordinary);
    let account = app.id.clone();
    app.engine.db.set_folders(&account, &Mail::listed()).unwrap();
    app.engine.db.add(&account, &Message { id: "inbox-1-2".into(), from_email: FRIEND.into(), subject: "dinner".into(), ..Default::default() }, Marks::default()).unwrap();
    app.engine.db.put_in(&account, "inbox-1-2", "inbox", 2).unwrap();
    app.engine.sort().unwrap();
    let inbox = app.engine.inbox(100).unwrap();
    assert_eq!((inbox.sections.len(), inbox.new.len()), (0, 1));
}

#[test]
fn opening_marks_a_message_read_but_never_a_possible_scam() {
    let app = App::synced(ordinary);
    let open = |subject: &str| app.engine.open(app.id.clone(), app.row(subject).id).unwrap();
    let opened = open("dinner");
    assert!(opened.html.contains("Text of dinner") && !opened.row.unread && opened.attachments[0].name == "bill.pdf");
    let scam = open("trick");
    assert!(scam.row.unread && scam.links.is_empty() && !scam.can_show_pictures && !scam.html.contains("href"));
    assert!(app.engine.open_with_pictures(app.id.clone(), scam.row.id).is_err());
    app.engine.work().unwrap();
    let mail = locked(&app.mail);
    assert_eq!(mail.log.iter().filter(|l| *l == "read true").count(), 1);
}

#[test]
fn a_change_shows_at_once_and_reaches_the_service_later() {
    let mut app = App::synced(ordinary);
    locked(&app.mail).offline = true;
    app.act("dinner", Action::Archive);
    app.act("hello", Action::Star { on: true });
    app.act("hello", Action::Read { on: true });
    assert_eq!(app.subjects(), ["hello", "trick"]);
    assert!(app.row("hello").starred && !app.row("hello").unread);
    assert!(matches!(app.engine.work(), Err(Failure::Offline { .. })));
    assert_eq!((app.engine.alerts().unwrap().waiting, app.there("inbox").len()), (3, 3));

    // The app is closed and opened, and nothing is lost.
    app.reopen();
    assert_eq!(app.subjects(), ["hello", "trick"]);
    locked(&app.mail).offline = false;
    app.sync();
    assert_eq!((app.there("archive"), app.engine.alerts().unwrap().waiting), (vec!["dinner".to_string()], 0));
    assert!(app.row("hello").starred && !app.row("hello").unread, "the sync brings nothing old back");
    assert_eq!(app.engine.folder(app.id.clone(), "archive".into(), 10).unwrap().len(), 1);
}

#[test]
fn a_moved_message_stays_one_message_with_its_marks() {
    let app = App::synced(ordinary);
    let first = app.row("trick").id;
    app.engine.not_scam(app.id.clone(), first.clone()).unwrap();
    assert!(app.row("trick").cleared);
    app.act("trick", Action::File { folder: "bills".into() });
    app.engine.work().unwrap();
    app.sync();
    let filed = app.engine.folder(app.id.clone(), "bills".into(), 10).unwrap();
    assert_eq!((filed.len(), filed[0].id.clone()), (1, first.clone()));
    assert_eq!(app.engine.db.ids(&app.id).unwrap().len(), 3, "no twin under the new id");
    // It is read by the id it has now.
    assert!(app.engine.open(app.id.clone(), first.clone()).is_ok());
    app.engine.act(app.id.clone(), first, Action::ToInbox).unwrap();
    app.engine.work().unwrap();
    app.sync();
    assert!(app.row("trick").cleared && app.row("trick").group == Some(GroupName::NotSure));
}

#[test]
fn undo_works_before_and_after_the_service_did_it() {
    let app = App::synced(ordinary);
    let waiting = app.act("dinner", Action::Trash);
    app.engine.undo(waiting).unwrap();
    assert_eq!((app.subjects().len(), app.engine.alerts().unwrap().waiting), (3, 0));

    let done = app.act("dinner", Action::Trash);
    app.engine.work().unwrap();
    assert_eq!((app.subjects().len(), app.there("trash").len()), (2, 1));
    app.engine.undo(done).unwrap();
    assert_eq!(app.subjects().len(), 3, "shown at once");
    app.engine.work().unwrap();
    assert_eq!((app.there("inbox").len(), app.there("trash").len()), (3, 0));
    app.sync();
    assert_eq!(app.subjects(), ["dinner", "hello", "trick"]);

    let read = app.act("hello", Action::Read { on: true });
    app.engine.work().unwrap();
    app.engine.undo(read).unwrap();
    app.engine.work().unwrap();
    app.sync();
    assert!(app.row("hello").unread);
    assert!(app.engine.undo(999).is_err());
}

#[test]
fn what_the_service_refuses_comes_back_with_the_reason() {
    let app = App::synced(ordinary);
    locked(&app.mail).refuses = true;
    app.act("dinner", Action::Trash);
    app.engine.work().unwrap();
    assert_eq!(app.subjects().len(), 3);
    let alerts = app.engine.alerts().unwrap();
    assert_eq!((alerts.not_done.len(), alerts.not_done[0].subject.as_str(), alerts.not_done[0].reason.as_str()), (1, "dinner", "The service said no."));
    app.engine.dismiss(alerts.not_done[0].number).unwrap();
    assert!(app.engine.alerts().unwrap().not_done.is_empty());
}

#[test]
fn buttons_work_only_where_they_were_offered() {
    let app = App::synced(ordinary);
    let (id, engine) = (|subject: &str| app.row(subject).id, &app.engine);
    let account = || app.id.clone();
    assert!(engine.mark_known(account(), id("trick")).is_err() && engine.not_scam(account(), id("hello")).is_err() && engine.not_spam(account(), id("hello")).is_err());
    assert!(engine.act(account(), id("trick"), Action::File { folder: "bills".into() }).is_err());
    assert!(engine.later(account(), id("trick"), true).is_err());
    assert!(engine.act("other".into(), id("hello"), Action::Trash).is_err() && engine.act(account(), "inbox-1-99".into(), Action::Trash).is_err());
    assert!(engine.save_attachment(account(), id("hello"), "9".into(), "/dev/null".into()).is_err());

    engine.mark_known(account(), id("hello")).unwrap();
    assert_eq!(app.row("hello").group, Some(GroupName::OthersKnown));
    let marked = engine.marked_senders().unwrap().remove(0);
    engine.unmark_sender(marked).unwrap();
    assert_eq!(app.row("hello").group, Some(GroupName::NotSure));
}

#[test]
fn only_harmless_attachments_of_mail_that_is_no_scam_are_saved() {
    let app = App::synced(ordinary);
    let file = std::env::temp_dir().join(format!("mail-tidy-attachment-{}", std::process::id()));
    let save = |subject: &str, part: &str| app.engine.save_attachment(app.id.clone(), app.row(subject).id, part.into(), file.to_string_lossy().into());
    for (subject, part) in [("trick", "2"), ("hello", "3"), ("hello", "9")] {
        assert!(save(subject, part).is_err() && !file.exists(), "{subject} {part}");
    }
    save("hello", "2").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"2");
    std::fs::remove_file(file).unwrap();
}

/// A flag can come from the desktop, with a setup file.
#[test]
fn what_the_person_says_now_counts_for_more_than_an_older_flag() {
    let app = App::synced(ordinary);
    let id = app.row("hello").id;
    app.engine.store.flag(&app.id, &id, Flag::Scam, None).unwrap();
    app.engine.sort().unwrap();
    assert_eq!(app.row("hello").group, Some(GroupName::PossibleScams));
    app.engine.not_scam(app.id.clone(), id).unwrap();
    assert_eq!(app.row("hello").group, Some(GroupName::NotSure));
}

#[test]
fn a_message_put_off_is_hidden_until_it_is_wanted() {
    let app = App::synced(ordinary);
    let id = app.row("dinner").id;
    app.engine.later(app.id.clone(), id.clone(), true).unwrap();
    let inbox = app.engine.inbox(100).unwrap();
    assert_eq!((inbox.later.len(), inbox.sections.len()), (1, 1));
    app.engine.later(app.id.clone(), id, false).unwrap();
    assert!(app.engine.inbox(100).unwrap().later.is_empty());
}

#[test]
fn pressing_mark_as_read_is_no_sign_of_trust() {
    let app = App::synced(|mail| (0..5).for_each(|i| mail.deliver("inbox", "billing@shop.example", &format!("Your invoice {i}"), 40 + i)));
    for i in 0..4 {
        app.act(&format!("Your invoice {i}"), Action::Read { on: true });
    }
    app.engine.sort().unwrap();
    assert_eq!(app.row("Your invoice 4").group, Some(GroupName::NotSure));
    for i in 0..3 {
        app.act(&format!("Your invoice {i}"), Action::Read { on: false });
        app.engine.open(app.id.clone(), app.row(&format!("Your invoice {i}")).id).unwrap();
    }
    app.engine.sort().unwrap();
    assert_eq!(app.row("Your invoice 4").group, Some(GroupName::Services), "opening three is");
}

#[test]
fn a_wrong_password_and_a_lost_connection_are_told_apart() {
    let app = App::synced(ordinary);
    locked(&app.mail).offline = true;
    assert!(matches!(app.engine.sync(app.id.clone()), Err(Failure::Offline { .. })));
    let account = || app.engine.accounts().unwrap().remove(0);
    assert!(account().problem.is_some() && !account().needs_sign_in);
    locked(&app.mail).offline = false;
    locked(&app.keys.0).values_mut().for_each(|s| *s = s.replace("secret", "old"));
    assert!(matches!(app.engine.sync(app.id.clone()), Err(Failure::SignIn { .. })));
    assert!(account().needs_sign_in);
    assert_eq!(app.engine.connect(form(ACCOUNT)).unwrap(), app.id);
    app.sync();
    assert!(!account().needs_sign_in && account().problem.is_none());
}

#[test]
fn a_service_without_a_safe_way_to_move_mail_is_only_read() {
    let app = App::new(|mail| {
        ordinary(mail);
        mail.read_only = true;
    });
    app.sync();
    let id = app.row("dinner").id;
    assert!(app.engine.act(app.id.clone(), id.clone(), Action::Trash).is_err());
    assert!(app.engine.open(app.id.clone(), id).unwrap().row.unread);
    assert!(app.engine.alerts().unwrap().notes.iter().any(|n| n == "Only reading works here."));
}

#[test]
fn disconnecting_deletes_everything() {
    let app = App::synced(ordinary);
    app.engine.mark_known(app.id.clone(), app.row("hello").id).unwrap();
    app.engine.disconnect(app.id.clone()).unwrap();
    assert!(app.engine.accounts().unwrap().is_empty() && app.rows().is_empty() && locked(&app.keys.0).is_empty());
    assert!(app.engine.search("dinner".into(), 10).unwrap().is_empty() && app.engine.sync(app.id.clone()).is_err());
    for file in std::fs::read_dir(&app.folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for private in [&b"dinner"[..], FRIEND.as_bytes(), ACCOUNT.as_bytes()] {
            assert!(!bytes.windows(private.len()).any(|w| w == private), "{} is still there", String::from_utf8_lossy(private));
        }
    }
}

#[test]
fn a_search_finds_words_in_the_text_and_takes_them_only_as_words() {
    let app = App::synced(|mail| {
        ordinary(mail);
        mail.with_html("hello", "<p>Grüße aus Köln</p>");
    });
    let found = |words: &str| app.engine.search(words.into(), 10).unwrap().into_iter().map(|r| r.subject).collect::<Vec<_>>();
    assert_eq!((found("koln"), found("GRÜS"), found("nora din")), (vec!["hello".to_string()], vec![], vec!["dinner".to_string()]));
    assert_eq!(found("gruß"), ["hello"]);
    for odd in ["", "\"", "a\" OR \"b", "NEAR(", "subject:dinner -x", "*"] {
        found(odd);
    }
    app.act("hello", Action::Trash);
    app.engine.work().unwrap();
    assert!(found("koln").is_empty(), "not in Trash");
}

#[test]
fn an_old_text_goes_unless_it_was_opened() {
    let app = App::synced(|mail| {
        mail.deliver("sent", FRIEND, "to a friend", 9);
        mail.deliver("inbox", FRIEND, "opened", 40);
        mail.deliver("inbox", FRIEND, "recent", 2);
        mail.deliver("inbox", FRIEND, "old", 40);
    });
    app.engine.open(app.id.clone(), app.row("opened").id).unwrap();
    app.sync();
    let has_text = |subject: &str| app.engine.db.text(&app.id, &app.row(subject).id).unwrap().is_some();
    assert!(has_text("opened") && has_text("recent") && !has_text("old"));
    assert!(app.row("old").checked, "what the rules found stays");
}

/// How long it takes with a large mailbox. Prints the times.
#[test]
#[ignore]
fn ten_thousand_messages() {
    let time = |what: &str, work: &mut dyn FnMut()| {
        let started = Instant::now();
        work();
        println!("{what}: {} ms", started.elapsed().as_millis());
    };
    let app = App::new(|mail| (0..10_000).for_each(|i| mail.deliver(if i % 3 == 0 { "archive" } else { "inbox" }, &format!("a{}@s{}.example", i % 7, i % 400), &format!("Letter {i}"), i / 30)));
    time("first sync", &mut || app.sync());
    time("next sync", &mut || app.sync());
    time("groups", &mut || app.engine.sort().unwrap());
    time("inbox", &mut || assert!(!app.engine.inbox(100).unwrap().sections.is_empty()));
    time("search", &mut || _ = app.engine.search("letter 77".into(), 100).unwrap());
}
