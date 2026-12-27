//! What the app can do. Every function here may take as long as the mail service
//! does, so Kotlin never calls one from the thread that draws.

use crate::db::{role_name, Change, Db, Listed, Shown, Text, PHONE};
use crate::html::{page, Allowed, Page};
use crate::mirror::{Copy, FirstIds};
use crate::views::*;
use chrono::{Duration, Local};
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::filing::{Move, Service as _};
use mail_tidy_core::ai::question::Importance;
use mail_tidy_core::bad_sites::Lists;
use mail_tidy_core::inbox::{sort, Group, Sorted};
use mail_tidy_core::marks::Mark;
use mail_tidy_core::moved::Followed;
use mail_tidy_core::phone::tidy::{put_back, tidy, Tidied, To};
use mail_tidy_core::phone::{self, is_program, number_in, recall, words_of, worth_reading, Changing, Content, Reading, Role, SignIn, PEOPLE_READ};
use mail_tidy_core::problem::{Kind, Problem};
use mail_tidy_core::review::{Choice, SetAside};
use mail_tidy_core::themes::fill_by_lists;
use mail_tidy_core::{Mailbox, People, Provider, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Instant;

/// How long the text of a message is kept that nobody opened: see S-6.
const KEEP_TEXT_DAYS: i64 = 30;
/// A change can be undone that long.
const KEEP_CHANGES_DAYS: i64 = 1;
/// While a long sync goes on, the groups are brought up to date this often.
const SORT_EVERY_SECONDS: u64 = 15;
/// A topic with less mail than this stays in "Newsletters and the rest".
const ENOUGH_FOR_A_TOPIC: usize = 3;
const MAX_PICTURES: usize = 10;
const MAX_PICTURE: u64 = 2 * 1024 * 1024;
const PICTURES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

const CHECKED_AT: &str = "checked-at";
const PROBLEM: &str = "problem";
const NEEDS_SIGN_IN: &str = "needs-sign-in";
const READ_ONLY: &str = "read-only";

/// Where sign-ins are kept: encrypted, by the phone. This crate never saves one.
/// `account` is an account's id, or stands for the key of an AI service.
#[uniffi::export(with_foreign)]
pub trait SignIns: Send + Sync {
    fn get(&self, account: String) -> Option<String>;
    fn put(&self, account: String, secret: String);
    fn remove(&self, account: String);
}

#[uniffi::export(with_foreign)]
pub trait Watcher: Send + Sync {
    /// Something that a screen shows may be different now.
    fn changed(&self);
    fn progress(&self, account: String, what: String, done: u32, of: u32);
}

/// How to reach mail services. Tests have one of their own.
pub trait Services: Send + Sync {
    fn reader(&self, sign_in: &SignIn) -> Result<(Account, Box<dyn Reading>), Problem>;
    fn changer(&self, sign_in: &SignIn, account: &Account) -> Result<Box<dyn Changing>, Problem>;
}

struct Real;
impl Services for Real {
    fn reader(&self, sign_in: &SignIn) -> Result<(Account, Box<dyn Reading>), Problem> {
        phone::reader(sign_in)
    }
    fn changer(&self, sign_in: &SignIn, account: &Account) -> Result<Box<dyn Changing>, Problem> {
        phone::changer(sign_in, account)
    }
}

/// An account's connections. Three, so that opening or moving a message never waits
/// for a sync.
#[derive(Default)]
struct Session {
    syncing: Mutex<Option<Box<dyn Reading>>>,
    asking: Mutex<Option<Box<dyn Reading>>>,
    changing: Mutex<Option<Box<dyn Changing>>>,
    first_ids: FirstIds,
    stop: AtomicBool,
}

/// What the person asked for, as it is saved until the service has done it.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum What {
    Read(bool),
    Star(bool),
    Tidy(To),
    Back(Move),
}

#[derive(uniffi::Object)]
pub struct Engine {
    store: Store,
    db: Db,
    services: Box<dyn Services>,
    sign_ins: Arc<dyn SignIns>,
    watcher: Arc<dyn Watcher>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// The groups depend on every account, so they are worked out one at a time.
    sorting: Mutex<()>,
    ai: ai::Reader,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
fn refused(text: &str) -> Failure {
    Failure::Refused { text: text.into() }
}
const NOT_THERE: &str = "That message isn't on the phone any more.";

impl Engine {
    pub fn with(folder: PathBuf, services: Box<dyn Services>, sign_ins: Arc<dyn SignIns>, watcher: Arc<dyn Watcher>) -> Result<Self, Failure> {
        std::fs::create_dir_all(&folder).map_err(|_| refused("The app couldn't make a folder for its mail."))?;
        let db = Db::open(&folder.join("mail.db"))?;
        Ok(Engine { store: Store::new(folder), db, services, sign_ins, watcher, sessions: Mutex::default(), sorting: Mutex::default(), ai: ai::Reader::default() })
    }

    fn account(&self, id: &str) -> Result<Account, Failure> {
        Ok(self.store.find(id)?)
    }

    fn session(&self, account: &Account) -> Arc<Session> {
        let mut all = locked(&self.sessions);
        let session = all.entry(account.id()).or_insert_with(|| {
            let session = Session::default();
            // Without the list, only marks on moved mail are lost.
            *session.first_ids.write().unwrap_or_else(PoisonError::into_inner) = self.store.first_ids(account).unwrap_or_default();
            Arc::new(session)
        });
        session.clone()
    }

    fn sign_in(&self, account: &Account) -> Result<SignIn, Problem> {
        let saved = self.sign_ins.get(account.id()).and_then(|text| serde_json::from_str(&text).ok());
        saved.ok_or_else(|| Problem::new(Kind::SignIn, "The sign-in for this account isn't on the phone any more. Sign in again."))
    }

    fn connect_reader(&self, account: &Account) -> Result<Box<dyn Reading>, Problem> {
        let (found, reader) = self.services.reader(&self.sign_in(account)?)?;
        if found != *account {
            return Err(Problem::new(Kind::SignIn, "That sign-in is for a different account."));
        }
        Ok(reader)
    }

    /// Asks the service something short, with a connection that is kept.
    fn ask<T>(&self, account: &Account, work: impl FnOnce(&mut dyn Reading) -> Result<T, Problem>) -> Result<T, Problem> {
        let session = self.session(account);
        let mut kept = locked(&session.asking);
        let mut reader = match kept.take() {
            Some(reader) => reader,
            None => self.connect_reader(account)?,
        };
        let done = work(&mut *reader);
        // After a lost connection the next one is made anew.
        if !matches!(&done, Err(why) if matches!(why.kind, Kind::Offline | Kind::SignIn)) {
            *kept = Some(reader);
        }
        done
    }

    fn people(&self) -> Result<People, Problem> {
        let mut people = People::default();
        for (address, contact) in self.db.people()? {
            if contact { &mut people.contacts } else { &mut people.written_to }.insert(address);
        }
        people.own = self.store.list()?.into_iter().map(|a| a.address).collect();
        Ok(people)
    }

    fn mailbox(&self, account: &Account, people: &People) -> Result<Mailbox, Problem> {
        let messages = self.db.for_rules(&account.id())?;
        let mut mailbox = Mailbox { provider: account.provider, account: account.address.clone(), total: messages.len(), messages, ..Default::default() };
        recall(&self.store, account, people, &mut mailbox, Utc::now())?;
        Ok(mailbox)
    }

    /// None until the app knows who the person writes to, because friends would look like strangers.
    fn sorted(&self, account: &Account, people: &People, lists: &Lists) -> Result<Option<Vec<Sorted>>, Problem> {
        let id = account.id();
        if self.db.state(&id, PEOPLE_READ)?.is_none() {
            return Ok(None);
        }
        let mut mailbox = self.mailbox(account, people)?;
        lists.compare(&mut mailbox);
        fill_by_lists(&mut mailbox);
        let inbox: HashSet<String> = self.db.inbox_ids(&id)?.into_iter().collect();
        Ok(Some(sort(&mailbox, &inbox, Utc::now())))
    }

    /// Puts every message in its group again. Who is known in one account is known in all.
    fn sort(&self) -> Result<(), Problem> {
        let _guard = locked(&self.sorting);
        let people = self.people()?;
        let lists = self.store.saved_bad_sites();
        let mut changed = false;
        for account in self.store.list()? {
            let id = account.id();
            let Some(sorted) = self.sorted(&account, &people, &lists)? else { continue };
            let readings = self.store.readings(&account);
            let groups = sorted.into_iter().map(|s| {
                // The rules may have come to suspect a message since the model read it.
                let note = readings.get(&s.id).filter(|_| s.ai_may_read()).and_then(|r| r.note()).unwrap_or_default();
                let i = s.item;
                let later = match i.set_aside {
                    Some(SetAside::Later { until }) => Some(until.timestamp()),
                    _ => None,
                };
                let shown = Shown {
                    reasons: i.reasons, confirmed: i.confirmed, contact: i.contact, can_mark: i.can_mark, can_clear: i.can_clear,
                    clears_sender: i.clears_sender, cleared: i.cleared, can_say_not_spam: i.can_say_not_spam, later,
                    // Only its place in the inbox changes: a sender can write something that seems to need an answer.
                    needs_you: note.importance == Some(Importance::Act) && note.cautions.is_empty() && !matches!(s.group, Group::Contacts | Group::Rest),
                    theme: i.theme.map(|t| t.name), summary: note.summary, cautions: note.cautions.into_iter().map(String::from).collect(),
                };
                (s.id, (s.group as u8, shown))
            });
            changed |= self.db.set_groups(&id, &groups.collect())?;
        }
        if changed {
            self.watcher.changed();
        }
        Ok(())
    }

    /// Downloads the texts that the rules need, and those of recent mail for reading
    /// without a connection.
    fn read_texts(&self, account: &Account, reader: &mut dyn Reading, session: &Session) -> Result<(), Problem> {
        let id = account.id();
        let mailbox = self.mailbox(account, &self.people()?)?;
        let (for_rules, strangers) = worth_reading(&mailbox, Utc::now());
        let unread_by_rules: HashSet<&str> = mailbox.messages.iter().filter(|m| m.body.is_none()).map(|m| m.id.as_str()).collect();
        let mut wanted: Vec<String> = for_rules.into_iter().filter(|m| unread_by_rules.contains(m.as_str())).collect();
        let seen: HashSet<String> = wanted.iter().cloned().collect();
        wanted.extend(self.db.without_text(&id, Utc::now() - Duration::days(KEEP_TEXT_DAYS))?.into_iter().filter(|m| !seen.contains(m)));
        let mut sorted_at = Instant::now();
        for (done, message) in wanted.iter().enumerate() {
            if session.stop.load(Ordering::SeqCst) {
                return Err(Problem::new(Kind::Offline, "Stopped."));
            }
            self.watcher.progress(id.clone(), "Checking for scams".into(), done as u32, wanted.len() as u32);
            match reader.read(&self.store.id_now(account, message)?, strangers.contains(message)) {
                Ok(Some(content)) => self.save_text(&id, message, content)?,
                // Gone since, or unreadable. The headers still count.
                Ok(None) => {}
                Err(why) if matches!(why.kind, Kind::Refused | Kind::Gone) => {}
                Err(why) => return Err(why),
            }
            if sorted_at.elapsed().as_secs() >= SORT_EVERY_SECONDS {
                self.sort()?;
                sorted_at = Instant::now();
            }
        }
        Ok(())
    }

    fn save_text(&self, account: &str, id: &str, content: Content) -> Result<(), Problem> {
        let Some(listed) = self.db.message(account, id)? else { return Ok(()) };
        let words = words_of(&content);
        let mut message = listed.message;
        message.body = Some(content.body);
        self.db.save_text(account, id, &Text { html: content.html, plain: content.plain, files: content.files }, &message, &words)
    }

    fn sync_with(&self, account: &Account, session: &Session, reader: &mut dyn Reading) -> Result<(), Problem> {
        let id = account.id();
        self.db.clear_notices(&id)?;
        let mut sorted_at = Instant::now();
        let mut kept = || {
            self.watcher.changed();
            if sorted_at.elapsed().as_secs() >= SORT_EVERY_SECONDS {
                // What fails here is tried again at the end.
                let _ = self.sort();
                sorted_at = Instant::now();
            }
        };
        let progress = |what: &str, done: usize, of: usize| self.watcher.progress(id.clone(), what.into(), done as u32, of as u32);
        let mut copy = Copy { db: &self.db, account: &id, first_ids: &session.first_ids, stop: &session.stop, progress: &progress, kept: &mut kept };
        reader.sync(&mut copy)?;
        self.sort()?;
        self.read_texts(account, reader, session)?;
        self.sort()?;
        self.db.forget_old_texts(Utc::now() - Duration::days(KEEP_TEXT_DAYS))?;
        self.db.forget_old_changes(Utc::now() - Duration::days(KEEP_CHANGES_DAYS))?;
        self.db.set_state(&id, CHECKED_AT, &Utc::now().timestamp().to_string())
    }

    /// Remembers what went wrong with an account, or that nothing did.
    fn note(&self, account: &Account, result: &Result<(), Problem>) -> Result<(), Problem> {
        let id = account.id();
        match result {
            Ok(()) => {
                self.db.clear_state(&id, PROBLEM)?;
                self.db.clear_state(&id, NEEDS_SIGN_IN)
            }
            Err(why) => {
                self.db.set_state(&id, PROBLEM, &why.text)?;
                if why.kind == Kind::SignIn { self.db.set_state(&id, NEEDS_SIGN_IN, "yes") } else { Ok(()) }
            }
        }
    }

    /// Asks the service for one change. The kind of problem decides whether it is tried again.
    fn carry_out(&self, account: &Account, hands: &mut dyn Changing, change: &Change) -> Result<Option<String>, Problem> {
        let what: What = serde_json::from_str(&change.what).map_err(|_| "The app couldn't read what it was asked to do.")?;
        let mut service = Followed::new(hands, &self.store, account);
        let tidied = match &what {
            What::Read(on) => service.set_read(&change.id, *on).map(|()| None)?,
            What::Star(on) => service.set_star(&change.id, *on).map(|()| None)?,
            What::Tidy(to) => Some(tidy(&mut service, &change.id, to)?),
            What::Back(to) => Some(put_back(&mut service, &change.id, to)?.ok_or_else(|| Problem::new(Kind::Gone, "The message was moved since, so it was left where it is."))?),
        };
        tidied.map(|t| serde_json::to_string(&t).map_err(|e| Problem::from(e.to_string()))).transpose()
    }

    fn note_moved(&self, account: &Account, session: &Session, id: &str, tidied: &Tidied) -> Result<(), Problem> {
        if let Some(now) = &tidied.now {
            session.first_ids.write().unwrap_or_else(PoisonError::into_inner).insert(now.clone(), id.to_string());
        }
        let number = tidied.now.as_deref().and_then(number_in).unwrap_or(0);
        let mut to: Vec<(String, u32)> = tidied.folder().map(|f| (f.to_string(), number)).into_iter().collect();
        if let Ok(What::Back(change)) = self.last_change(account, id) {
            // Putting back can be into several folders at once.
            to.extend(change_from(&change).filter(|f| tidied.folder() != Some(f)).map(|f| (f.to_string(), 0)));
        }
        self.db.moved(&account.id(), id, &moved_from(tidied), &to, tidied.now.as_deref())
    }

    fn last_change(&self, account: &Account, id: &str) -> Result<What, Problem> {
        let waiting = self.db.changes("waiting")?;
        let change = waiting.into_iter().find(|c| c.account == account.id() && c.id == id).ok_or("Nothing was asked.")?;
        serde_json::from_str(&change.what).map_err(|e| e.to_string().into())
    }

    fn work_for(&self, account: &Account, waiting: Vec<Change>) -> Result<(), Problem> {
        let session = self.session(account);
        let mut kept = locked(&session.changing);
        for change in waiting {
            // It may have been undone while this waited for its turn.
            if self.db.change(change.n)?.is_none_or(|c| c.state != "waiting") {
                continue;
            }
            let mut hands = match kept.take() {
                Some(hands) => hands,
                None => self.services.changer(&self.sign_in(account)?, account)?,
            };
            match self.carry_out(account, &mut *hands, &change) {
                Ok(result) => {
                    if let Some(tidied) = result.as_deref().and_then(|r| serde_json::from_str::<Tidied>(r).ok()) {
                        self.note_moved(account, &session, &change.id, &tidied)?;
                    }
                    self.db.finish_change(change.n, "done", result.as_deref())?;
                    *kept = Some(hands);
                }
                // Nothing was changed, so it stays in the queue, before those that came after it.
                Err(why) if matches!(why.kind, Kind::Offline | Kind::SignIn) => return Err(why),
                Err(why) => {
                    self.db.set_going(&account.id(), &change.id, None)?;
                    self.db.finish_change(change.n, "failed", Some(&why.text))?;
                }
            }
        }
        Ok(())
    }

    /// Shows a change at once, before the service has made it.
    fn foresee(&self, account: &Account, id: &str, what: &What) -> Result<(), Problem> {
        let account = account.id();
        let folders = self.db.folders(&account)?;
        let with_role = |role: Role| folders.iter().find(|f| f.role == role).map_or_else(|| role_name(role).to_string(), |f| f.id.clone());
        match what {
            What::Read(on) => self.db.set_unread(&account, id, !on),
            What::Star(on) => self.db.set_star(&account, id, *on),
            What::Tidy(to) => {
                let going = match to {
                    To::Archive => with_role(Role::Archive),
                    To::Trash => with_role(Role::Trash),
                    To::Inbox => with_role(Role::Inbox),
                    To::Folder(folder) => folder.clone(),
                };
                self.db.set_going(&account, id, Some(&going))
            }
            What::Back(change) => {
                let inbox = with_role(Role::Inbox);
                let back = change_from(change).find(|f| **f == *inbox).or_else(|| change_from(change).next()).unwrap_or(&inbox);
                self.db.set_going(&account, id, Some(back))
            }
        }
    }

    fn ask_for(&self, account: &Account, id: &str, what: &What) -> Result<i64, Problem> {
        let text = serde_json::to_string(what).map_err(|e| e.to_string())?;
        let n = self.db.add_change(&account.id(), id, &text)?;
        self.foresee(account, id, what)?;
        self.watcher.changed();
        Ok(n)
    }

    fn listed(&self, account: &str, id: &str) -> Result<Listed, Failure> {
        self.db.message(account, id)?.ok_or(Failure::Gone { text: NOT_THERE.into() })
    }

    fn page_of(&self, listed: &Listed, text: &Text, allowed: Allowed) -> Page {
        let suspected = is_suspected(listed);
        let allowed = if suspected { Allowed::default() } else { Allowed { links: true, ..allowed } };
        page(&text.html, &text.plain, listed.message.body.as_ref().unwrap_or(&Default::default()), allowed)
    }

    fn opened(&self, listed: Listed, text: Text, allowed: Allowed) -> Opened {
        let suspected = is_suspected(&listed);
        let page = self.page_of(&listed, &text, allowed);
        Opened {
            html: page.html,
            links: page.links,
            attachments: text.files.into_iter().filter(|f| !f.name.is_empty() || f.content_id.is_empty()).map(Attachment::from).collect(),
            can_show_pictures: page.pictures_left_out && !suspected,
            row: listed.into(),
        }
    }

    fn text(&self, account: &Account, id: &str) -> Result<Text, Failure> {
        let key = account.id();
        if let Some(text) = self.db.text(&key, id)? {
            return Ok(text);
        }
        let stranger = !self.listed(&key, id)?.shown.contact;
        let now = self.store.id_now(account, id)?;
        let content = self.ask(account, |reader| reader.read(&now, stranger))?;
        let content = content.ok_or(Failure::Gone { text: "That message isn't in your mail any more.".into() })?;
        self.save_text(&key, id, content)?;
        // Its text can show that it is a scam.
        self.sort()?;
        Ok(self.db.text(&key, id)?.unwrap_or_default())
    }

    fn section(group: GroupName, all: Vec<Listed>, most: usize) -> Section {
        let unread = all.iter().filter(|l| l.marks.unread).count() as u32;
        Section { group, topic: None, total: all.len() as u32, unread, rows: all.into_iter().take(most).map(Row::from).collect() }
    }
}

/// Takes out the mail of each topic that has enough of it, with the most first.
fn take_topics(rest: &mut Vec<Listed>) -> Vec<(String, Vec<Listed>)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for theme in rest.iter().filter_map(|l| l.shown.theme.clone()) {
        *counts.entry(theme).or_default() += 1;
    }
    let mut topics: Vec<(String, Vec<Listed>)> =
        counts.into_iter().filter(|(_, n)| *n >= ENOUGH_FOR_A_TOPIC).map(|(name, _)| (name, Vec::new())).collect();
    for l in std::mem::take(rest) {
        match topics.iter_mut().find(|(name, _)| l.shown.theme.as_ref() == Some(name)) {
            Some((_, all)) => all.push(l),
            None => rest.push(l),
        }
    }
    topics.sort_by_key(|(_, all)| Reverse(all.len()));
    topics
}

fn is_suspected(listed: &Listed) -> bool {
    listed.group == Some(Group::PossibleScams as u8)
}

/// Where a message was before a change, which `Move` keeps to itself.
fn change_from(change: &Move) -> impl Iterator<Item = &String> {
    change.places_before().iter()
}
fn moved_from(tidied: &Tidied) -> Vec<String> {
    change_from(&tidied.change).cloned().collect()
}

#[uniffi::export]
impl Engine {
    /// `folder` is private to the app and left out of backups.
    #[uniffi::constructor]
    pub fn new(folder: String, sign_ins: Arc<dyn SignIns>, watcher: Arc<dyn Watcher>) -> Result<Self, Failure> {
        Self::with(folder.into(), Box::new(Real), sign_ins, watcher)
    }

    // Accounts

    pub fn accounts(&self) -> Result<Vec<AccountView>, Failure> {
        self.store.list()?.into_iter().map(|a| {
            let id = a.id();
            let state = |name| self.db.state(&id, name);
            Ok(AccountView {
                checked_at: state(CHECKED_AT)?.and_then(|t| t.parse().ok()),
                problem: state(PROBLEM)?,
                needs_sign_in: state(NEEDS_SIGN_IN)?.is_some(),
                read_only: state(READ_ONLY)?,
                sorted: state(PEOPLE_READ)?.is_some(),
                service: a.provider.into(),
                address: a.address,
                id: id.clone(),
            })
        }).collect()
    }

    /// Signs in and adds the account, or gives one that is there a new sign-in.
    pub fn connect(&self, form: SignInForm) -> Result<String, Failure> {
        let sign_in = match form.service {
            Service::Fastmail => SignIn::Fastmail { token: form.secret },
            service => SignIn::Password {
                provider: service.into(),
                address: form.address,
                password: form.secret,
                server: (service == Service::Other).then_some((form.server, form.port)),
            },
        };
        let (account, reader) = self.services.reader(&sign_in)?;
        let id = account.id();
        let read_only = match self.services.changer(&sign_in, &account) {
            Ok(hands) => {
                *locked(&self.session(&account).changing) = Some(hands);
                None
            }
            Err(why) if why.kind == Kind::Refused && account.provider != Provider::Fastmail => Some(why.text),
            Err(why) => return Err(why.into()),
        };
        let secret = serde_json::to_string(&sign_in).map_err(|_| refused("The sign-in couldn't be saved."))?;
        self.sign_ins.put(id.clone(), secret);
        self.store.add(&account)?;
        match read_only {
            Some(why) => self.db.set_state(&id, READ_ONLY, &why)?,
            None => self.db.clear_state(&id, READ_ONLY)?,
        }
        self.note(&account, &Ok(()))?;
        let session = self.session(&account);
        *locked(&session.syncing) = Some(reader);
        // It may still be signed in with an older password.
        *locked(&session.asking) = None;
        self.watcher.changed();
        Ok(id)
    }

    /// Deletes the sign-in and everything saved from the account.
    pub fn disconnect(&self, account: String) -> Result<(), Failure> {
        let found = self.account(&account)?;
        // It would go on reading and saving.
        let _ai = self.ai.interrupt();
        if self.store.list()?.len() == 1 {
            self.forget_ai_keys()?;
        }
        if let Some(session) = locked(&self.sessions).remove(&account) {
            session.stop.store(true, Ordering::SeqCst);
            // Whatever is going on ends first, or it would save more.
            drop((locked(&session.syncing), locked(&session.changing), locked(&session.asking)));
        }
        self.sign_ins.remove(account.clone());
        self.db.forget(&account)?;
        self.store.remove(&found)?;
        self.sort()?;
        self.watcher.changed();
        Ok(())
    }

    /// Checks an account's mail. False if that is going on already.
    pub fn sync(&self, account: String) -> Result<bool, Failure> {
        let account = self.account(&account)?;
        let session = self.session(&account);
        let mut kept = match session.syncing.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(kept)) => kept.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(false),
        };
        // First what the person asked for, so that it isn't shown as undone.
        let _ = self.work();
        let mut work = || {
            let mut reader = match kept.take() {
                Some(reader) => reader,
                None => self.connect_reader(&account)?,
            };
            self.sync_with(&account, &session, &mut *reader)?;
            *kept = Some(reader);
            Ok(())
        };
        let done = work();
        if !session.stop.load(Ordering::SeqCst) {
            self.note(&account, &done)?;
        }
        self.watcher.changed();
        done?;
        Ok(true)
    }

    /// Downloads the lists of scam sites if they are a day old. They are large, so
    /// this is only for a connection without a limit.
    pub fn update_lists(&self) -> Result<(), Failure> {
        self.store.bad_sites();
        Ok(self.sort()?)
    }

    /// The email addresses in the phone's own address book.
    pub fn set_phone_contacts(&self, addresses: Vec<String>) -> Result<(), Failure> {
        self.db.set_contacts(PHONE, &addresses)?;
        Ok(self.sort()?)
    }

    // Lists

    /// Up to `most` messages for each group.
    pub fn inbox(&self, most: u32) -> Result<Inbox, Failure> {
        let (now, most) = (Utc::now().timestamp(), most as usize);
        let (mut groups, mut later, mut new, mut needs): (Vec<Vec<Listed>>, _, _, Vec<Listed>) = (GROUPS.iter().map(|_| Vec::new()).collect(), Vec::new(), Vec::new(), Vec::new());
        for l in self.db.inbox()? {
            match l.group {
                None => new.push(Row::from(l)),
                Some(_) if l.shown.later.is_some_and(|until| until > now) => later.push(Row::from(l)),
                Some(_) if l.shown.needs_you => needs.push(l),
                Some(group) => groups[usize::from(group)].push(l),
            }
        }
        let section = |name, mut all: Vec<Listed>| {
            // Newest first already, and that order stays within both parts.
            all.sort_by_key(|l| !l.marks.unread);
            Self::section(name, all, most)
        };
        let topics = take_topics(&mut groups[Group::Rest as usize]);
        let mut sections: Vec<_> = groups.into_iter().zip(GROUPS).map(|(all, (_, name))| section(name, all)).collect();
        // Right below the contacts.
        sections.insert(1, section(GroupName::NeedsYou, needs));
        let likely_spam = sections.pop().ok_or(refused(NOT_THERE))?;
        let possible_scams = sections.pop().ok_or(refused(NOT_THERE))?;
        // What is in no topic comes last.
        let rest = sections.pop().ok_or(refused(NOT_THERE))?;
        sections.extend(topics.into_iter().map(|(name, all)| Section { topic: Some(name), ..section(GroupName::Rest, all) }));
        sections.push(rest);
        Ok(Inbox { sections: sections.into_iter().filter(|s| s.total > 0).collect(), possible_scams, likely_spam, later, new })
    }

    pub fn folders(&self, account: String) -> Result<Vec<FolderView>, Failure> {
        let (all, unread) = (self.db.folders(&account)?, self.db.unread_by_folder(&account)?);
        let depth = |start: &Option<String>| {
            let (mut depth, mut next) = (0, start.as_ref());
            // A list that goes in circles must not go on for ever.
            while let Some(folder) = next.and_then(|id| all.iter().find(|f| f.id == *id)).filter(|_| depth < 20) {
                depth += 1;
                next = folder.parent.as_ref();
            }
            depth
        };
        Ok(all.iter().map(|f| FolderView { id: f.id.clone(), name: f.name.clone(), kind: f.role.into(), depth: depth(&f.parent), unread: unread.get(&f.id).copied().unwrap_or(0) }).collect())
    }

    pub fn folder(&self, account: String, folder: String, most: u32) -> Result<Vec<Row>, Failure> {
        Ok(self.db.folder(&account, &folder, most)?.into_iter().map(Row::from).collect())
    }

    /// Reads older mail of a folder from the service. False if there is no more.
    pub fn older(&self, account: String, folder: String) -> Result<bool, Failure> {
        let account = self.account(&account)?;
        let session = self.session(&account);
        let id = account.id();
        let mut kept = || ();
        let mut copy = Copy { db: &self.db, account: &id, first_ids: &session.first_ids, stop: &session.stop, progress: &|_, _, _| (), kept: &mut kept };
        let more = self.ask(&account, |reader| reader.older(&folder, &mut copy))?;
        self.sort()?;
        self.watcher.changed();
        Ok(more)
    }

    /// Searches what is on the phone.
    pub fn search(&self, words: String, most: u32) -> Result<Vec<Row>, Failure> {
        Ok(self.db.search(&words, most)?.into_iter().map(Row::from).collect())
    }

    /// Has the service search all of the account's mail.
    pub fn search_service(&self, account: String, words: String) -> Result<Vec<Row>, Failure> {
        if words.trim().is_empty() {
            return Ok(Vec::new());
        }
        let account = self.account(&account)?;
        let session = self.session(&account);
        let id = account.id();
        let mut kept = || ();
        let mut copy = Copy { db: &self.db, account: &id, first_ids: &session.first_ids, stop: &session.stop, progress: &|_, _, _| (), kept: &mut kept };
        let found = self.ask(&account, |reader| reader.search(&words, &mut copy))?;
        let first = session.first_ids.read().unwrap_or_else(PoisonError::into_inner);
        let found = found.into_iter().map(|f| self.db.message(&id, first.get(&f).unwrap_or(&f)));
        let mut rows: Vec<Row> = found.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().map(Row::from).collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.received_at));
        Ok(rows)
    }

    // One message

    /// Marks the message as read, unless it is a possible scam: looking at one must
    /// not count as a history with whoever sent it.
    pub fn open(&self, account: String, id: String) -> Result<Opened, Failure> {
        let found = self.account(&account)?;
        let text = self.text(&found, &id)?;
        self.db.note_opened(&account, &id)?;
        let listed = self.listed(&account, &id)?;
        let marks_read = listed.marks.unread && !is_suspected(&listed) && self.db.state(&account, READ_ONLY)?.is_none();
        if marks_read {
            self.ask_for(&found, &id, &What::Read(true))?;
        }
        Ok(self.opened(self.listed(&account, &id)?, text, Allowed::default()))
    }

    /// The message with its pictures. That tells the sender that it was opened.
    pub fn open_with_pictures(&self, account: String, id: String) -> Result<Opened, Failure> {
        let found = self.account(&account)?;
        let (listed, text) = (self.listed(&account, &id)?, self.text(&found, &id)?);
        if is_suspected(&listed) {
            return Err(refused("Pictures in a possible scam aren't shown."));
        }
        let mut inline = HashMap::new();
        let now = self.store.id_now(&found, &id)?;
        let wanted = text.files.iter().filter(|f| !f.content_id.is_empty() && f.size <= MAX_PICTURE && PICTURES.contains(&f.kind.as_str()) && text.html.contains(&f.content_id));
        for file in wanted.take(MAX_PICTURES) {
            // One that is missing is only a gap in the message.
            if let Ok(bytes) = self.ask(&found, |reader| reader.file(&now, &file.part)) {
                inline.insert(file.content_id.clone(), format!("data:{};base64,{}", file.kind, base64(&bytes)));
            }
        }
        Ok(self.opened(listed, text, Allowed { pictures: true, inline, links: true }))
    }

    pub fn headers(&self, account: String, id: String) -> Result<Vec<HeaderView>, Failure> {
        let found = self.account(&account)?;
        self.listed(&account, &id)?;
        let now = self.store.id_now(&found, &id)?;
        let headers = self.ask(&found, |reader| reader.headers(&now))?.ok_or(Failure::Gone { text: "That message isn't in your mail any more.".into() })?;
        Ok(headers.into_iter().map(|h| HeaderView { name: h.name, value: h.value }).collect())
    }

    /// Downloads an attachment into a file that the app chose. Not one that could run
    /// something, and none of a possible scam.
    pub fn save_attachment(&self, account: String, id: String, part: String, file: String) -> Result<(), Failure> {
        let found = self.account(&account)?;
        let text = self.text(&found, &id)?;
        // After the text, which can be what shows that it is a scam.
        if is_suspected(&self.listed(&account, &id)?) {
            return Err(refused("Attachments of a possible scam can't be opened. If it's real, press Not a scam first."));
        }
        let wanted = text.files.iter().find(|f| f.part == part).ok_or_else(|| refused("That attachment isn't in the message."))?;
        if is_program(&wanted.name) {
            return Err(refused("This attachment could run something, so the app doesn't open it."));
        }
        let now = self.store.id_now(&found, &id)?;
        let bytes = self.ask(&found, |reader| reader.file(&now, &part))?;
        std::fs::write(file, bytes).map_err(|_| refused("The attachment couldn't be saved. The phone's storage may be full."))
    }

    // Changes

    /// Notes what the person asked for and shows it. `work` then has the service do
    /// it. Returns a number for `undo`.
    pub fn act(&self, account: String, id: String, action: Action) -> Result<i64, Failure> {
        let found = self.account(&account)?;
        let listed = self.listed(&account, &id)?;
        if let Some(why) = self.db.state(&account, READ_ONLY)? {
            return Err(Failure::Refused { text: why });
        }
        let what = match action {
            Action::Archive => What::Tidy(To::Archive),
            Action::Trash => What::Tidy(To::Trash),
            Action::ToInbox => What::Tidy(To::Inbox),
            // Filed mail counts as wanted.
            Action::File { .. } if is_suspected(&listed) => return Err(refused("A possible scam can't be filed. If it's real, press Not a scam first.")),
            Action::File { folder } => What::Tidy(To::Folder(folder)),
            Action::Read { on } => {
                // Pressing Mark as read says nothing about the sender, unlike opening a message.
                let marked = self.store.state(&account, &id)?;
                if on && listed.marks.unread {
                    self.store.set_aside(&account, &id, Some(SetAside::MarkedRead))?;
                } else if !on && marked == Some(SetAside::MarkedRead) {
                    self.store.set_aside(&account, &id, None)?;
                }
                What::Read(on)
            }
            Action::Star { on } => What::Star(on),
        };
        Ok(self.ask_for(&found, &id, &what)?)
    }

    /// Has the services make the changes that wait. What needs a connection stays
    /// waiting, and everything else that fails is in `alerts`.
    pub fn work(&self) -> Result<(), Failure> {
        let mut by_account: Vec<(String, Vec<Change>)> = Vec::new();
        for change in self.db.changes("waiting")? {
            match by_account.iter_mut().find(|(account, _)| *account == change.account) {
                Some((_, all)) => all.push(change),
                None => by_account.push((change.account.clone(), vec![change])),
            }
        }
        let mut first_problem = None;
        for (account, waiting) in by_account {
            let account = self.account(&account)?;
            let done = self.work_for(&account, waiting);
            if let Err(why) = done {
                if why.kind == Kind::SignIn {
                    self.note(&account, &Err(why.clone()))?;
                }
                first_problem.get_or_insert(why);
            }
            self.watcher.changed();
        }
        first_problem.map_or(Ok(()), |why| Err(why.into()))
    }

    /// Takes back what `act` did. If the service has done it already, it is asked to
    /// undo it, and `work` has to follow.
    pub fn undo(&self, number: i64) -> Result<(), Failure> {
        let gone = || refused("That can't be undone any more.");
        let change = self.db.change(number)?.ok_or_else(gone)?;
        let account = self.account(&change.account)?;
        let session = self.session(&account);
        // Not in the middle of it.
        let _guard = locked(&session.changing);
        let what: What = serde_json::from_str(&change.what).map_err(|_| gone())?;
        let cancelled = self.db.cancel_change(number)?;
        let opposite = match what {
            What::Read(on) => What::Read(!on),
            What::Star(on) => What::Star(!on),
            _ if cancelled => {
                self.db.set_going(&change.account, &change.id, None)?;
                self.watcher.changed();
                return Ok(());
            }
            _ => {
                let done = self.db.change(number)?.filter(|c| c.state == "done").and_then(|c| c.result).ok_or_else(gone)?;
                What::Back(serde_json::from_str::<Tidied>(&done).map_err(|_| gone())?.change)
            }
        };
        if matches!(opposite, What::Read(_)) && self.store.state(&change.account, &change.id)? == Some(SetAside::MarkedRead) {
            self.store.set_aside(&change.account, &change.id, None)?;
        }
        if cancelled {
            self.foresee(&account, &change.id, &opposite)?;
        } else {
            self.ask_for(&account, &change.id, &opposite)?;
        }
        self.watcher.changed();
        Ok(())
    }

    // What the person says about a message

    pub fn mark_known(&self, account: String, id: String) -> Result<(), Failure> {
        let listed = self.listed(&account, &id)?;
        if !listed.shown.can_mark || listed.message.from_email.is_empty() {
            return Err(refused("That sender can't be marked as known."));
        }
        self.store.mark_sender(Mark::Known, &listed.message.from_email)?;
        self.store.forget_flags_on(&account, &id, Some(&listed.message.from_email))?;
        Ok(self.sort()?)
    }

    pub fn not_scam(&self, account: String, id: String) -> Result<(), Failure> {
        let listed = self.listed(&account, &id)?;
        if !listed.shown.can_clear {
            return Err(refused("That message isn't listed as a possible scam any more."));
        }
        let covered = listed.shown.clears_sender.then_some(listed.message.from_email.as_str());
        self.store.mark_not_scam(&account, &id, covered)?;
        self.store.forget_flags_on(&account, &id, covered)?;
        Ok(self.sort()?)
    }

    pub fn take_back_not_scam(&self, account: String, id: String) -> Result<(), Failure> {
        let listed = self.listed(&account, &id)?;
        self.store.unmark_not_scam(&account, &id, &listed.message.from_email)?;
        Ok(self.sort()?)
    }

    pub fn not_spam(&self, account: String, id: String) -> Result<(), Failure> {
        let listed = self.listed(&account, &id)?;
        if !listed.shown.can_say_not_spam {
            return Err(refused("That message isn't listed as spam any more."));
        }
        self.store.mark_sender(Mark::NotSpam, &listed.message.from_email)?;
        self.store.forget_flags_on(&account, &id, Some(&listed.message.from_email))?;
        Ok(self.sort()?)
    }

    pub fn marked_senders(&self) -> Result<Vec<MarkedSender>, Failure> {
        let mut all = Vec::new();
        for (kind, mark) in MARKS {
            all.extend(self.store.marks(mark)?.into_iter().map(|address| MarkedSender { kind, address }));
        }
        Ok(all)
    }

    pub fn unmark_sender(&self, sender: MarkedSender) -> Result<(), Failure> {
        let mark = MARKS.iter().find(|(kind, _)| *kind == sender.kind).map(|(_, mark)| *mark).ok_or(refused("Unknown mark."))?;
        self.store.unmark_sender(mark, &sender.address)?;
        Ok(self.sort()?)
    }

    /// Hides a message until tomorrow, or shows it again.
    pub fn later(&self, account: String, id: String, on: bool) -> Result<(), Failure> {
        if is_suspected(&self.listed(&account, &id)?) {
            return Err(refused("A possible scam can't be put off."));
        }
        let choice = if on { Choice::Later } else { Choice::PutBack };
        self.store.set_aside(&account, &id, choice.at(Local::now()))?;
        Ok(self.sort()?)
    }

    // Alerts

    pub fn alerts(&self) -> Result<Alerts, Failure> {
        let accounts = self.store.list()?;
        let mut notes: Vec<String> = self.db.state(ai::AI, PROBLEM)?.into_iter().map(|why| format!("AI reading stopped. {why}")).collect();
        for account in &accounts {
            let id = account.id();
            let name = |text: String| if accounts.len() > 1 { format!("{}: {text}", account.address) } else { text };
            if let Some(why) = self.db.state(&id, PROBLEM)? {
                notes.push(name(why));
            }
            if let Some(why) = self.db.state(&id, READ_ONLY)? {
                notes.push(name(why));
            }
            if matches!(account.provider, Provider::Yahoo | Provider::Other) {
                notes.push(name("This app can't read this mail service's check of who sent a message. So no sender counts as confirmed, and some scams are harder to tell.".into()));
            }
            notes.extend(self.db.notices(&id)?.into_iter().map(name));
        }
        if !accounts.is_empty() {
            notes.extend(self.store.saved_bad_sites().notices().iter().cloned());
        }
        let failed = self.db.changes("failed")?.into_iter().map(|c| {
            let subject = self.db.message(&c.account, &c.id)?.map(|l| l.message.subject).unwrap_or_default();
            Ok(NotDone { number: c.n, subject, reason: c.result.unwrap_or_default() })
        });
        let not_done = failed.collect::<Result<Vec<_>, Problem>>()?;
        Ok(Alerts { notes, not_done, waiting: self.db.changes("waiting")?.len() as u32 })
    }

    /// For a change that failed, once the person has seen why.
    pub fn dismiss(&self, number: i64) -> Result<(), Failure> {
        self.db.drop_change(number)?;
        self.watcher.changed();
        Ok(())
    }
}

const MARKS: [(MarkKind, Mark); 3] = [(MarkKind::Known, Mark::Known), (MarkKind::NotScam, Mark::NotScam), (MarkKind::NotSpam, Mark::NotSpam)];

fn base64(bytes: &[u8]) -> String {
    use ::base64::{engine::general_purpose::STANDARD, Engine as _};
    STANDARD.encode(bytes)
}

mod ai;
#[cfg(test)]
mod tests;
