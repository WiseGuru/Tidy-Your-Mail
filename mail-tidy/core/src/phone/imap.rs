//! Keeps the phone's copy of a mailbox up to date over IMAP.
//!
//! Each folder numbers its messages, and never uses a number twice unless it says
//! so. So the mail that is new or gone is what differs between the service's list
//! of numbers and the phone's. A message is only taken for gone after a complete
//! list without it: other mail apps have dropped mail that was still there because
//! one answer was refused or unreadable (docs/android-plan.md).

use super::{File, Folder, Marks, Mirror, Problem, Reading, Role};
use super::{FIRST, KEEP, KEEP_IN_FOLDER, KEEP_SPAM, KEEP_TRASH, MAX_ATTACHMENT, MAX_FOUND, MAX_SENT, OLDER, PAGE, PEOPLE_READ};
use crate::imap::mail::{self, data, every_folder, folder_key, is_header, parse, recipients, View};
use crate::imap::phone::{More, Status};
use crate::imap::{readable, Login, Question, Reader, Trouble};
use crate::phishing;
use crate::problem::Kind;
use crate::qr::Allowance;
use crate::source::{Header, Source};
use crate::{carddav, clean_text, DateTime, Message, Provider, Utc, MAX_NAME};
use async_imap::imap_proto::{AttributeValue, Response, SectionPath};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// A connection that was idle for longer is made again, since the service may have
/// ended it without a word, and finding out takes a minute.
const IDLE_SECONDS: i64 = 60;
const CONTACTS_AGE: i64 = 24;
/// An attachment is fetched in pieces, because `Guarded` refuses larger ones.
const SLICE: usize = 1024 * 1024;
/// A search has to open each folder, one after the other.
const MAX_SEARCHED: usize = 30;

pub(super) struct Mail {
    login: Login,
    provider: Provider,
    address: String,
    reader: Reader,
    used_at: DateTime<Utc>,
    folders: Vec<mail::Folder>,
    /// The folder that is open at the service, by its full name, and what its numbers mean.
    open: Option<(String, u32)>,
    /// The service counts the changes in each folder (CONDSTORE).
    counts: bool,
    literals: bool,
}

/// Why a sync stopped.
enum Stop {
    Trouble(Trouble),
    /// From the phone's own storage.
    Problem(Problem),
}
impl From<Trouble> for Stop {
    fn from(why: Trouble) -> Self {
        Stop::Trouble(why)
    }
}
impl From<Problem> for Stop {
    fn from(why: Problem) -> Self {
        Stop::Problem(why)
    }
}

/// What is remembered about a folder until the next time.
#[derive(Serialize, Deserialize)]
struct Kept {
    validity: u32,
    count: u32,
    next: u32,
    changes: Option<u64>,
    /// The phone has every message from this number on.
    first: u32,
}

impl Kept {
    fn status(&self) -> Status {
        Status { validity: self.validity, count: self.count, next: self.next, changes: self.changes }
    }
    fn new(status: Status, first: u32) -> Self {
        Kept { validity: status.validity, count: status.count, next: status.next, changes: status.changes, first }
    }
}

fn state_key(folder: &str) -> String {
    format!("folder {folder}")
}
fn load<T: serde::de::DeserializeOwned>(mirror: &dyn Mirror, key: &str) -> Result<Option<T>, Problem> {
    Ok(mirror.state(key)?.and_then(|text| serde_json::from_str(&text).ok()))
}
fn save<T: Serialize>(mirror: &mut dyn Mirror, key: &str, value: &T) -> Result<(), Problem> {
    mirror.set_state(key, &serde_json::to_string(value).map_err(|e| e.to_string())?)
}

impl Mail {
    pub(super) fn new(login: Login, reader: Reader, provider: Provider, address: String) -> Result<Self, Problem> {
        let words = login.words;
        let mut mail = Mail { login, provider, address, reader, used_at: Utc::now(), folders: Vec::new(), open: None, counts: false, literals: false };
        mail.look_around().map_err(|why| words.problem(why))?;
        Ok(mail)
    }

    fn gmail(&self) -> bool {
        self.provider == Provider::Gmail
    }

    /// What this connection can do, and which folders there are.
    fn look_around(&mut self) -> Result<(), Trouble> {
        let abilities = self.reader.abilities()?;
        let can = |ability: &str| abilities.iter().any(|a| a.eq_ignore_ascii_case(ability));
        self.counts = can("CONDSTORE") || can("QRESYNC");
        self.literals = can("LITERAL+");
        if self.counts && can("ENABLE") {
            // Some count changes only once asked to. A refusal just means more to compare.
            match self.reader.ask(Question::More(More::CountChanges), |_| {}) {
                Ok(()) | Err(Trouble::Refused) => {}
                Err(why) => return Err(why),
            }
        }
        self.look_up_folders()
    }

    fn look_up_folders(&mut self) -> Result<(), Trouble> {
        self.folders = folders(&mut self.reader, self.provider)?;
        Ok(())
    }

    fn reconnect(&mut self) -> Result<(), Trouble> {
        self.open = None;
        self.reader = self.login.connect()?;
        self.look_around()
    }

    /// Before anything is asked after a pause.
    fn wake(&mut self) -> Result<(), Trouble> {
        let idle = Utc::now() - self.used_at;
        self.used_at = Utc::now();
        // Less than nothing if the clock was set back.
        if idle > Duration::seconds(IDLE_SECONDS) || idle < Duration::zero() { self.reconnect() } else { Ok(()) }
    }

    /// Does one short thing, once more with a new connection if this one had ended.
    fn try_twice<T>(&mut self, work: impl Fn(&mut Self) -> Result<T, Trouble>) -> Result<T, Problem> {
        let done = self.wake().and_then(|()| work(self)).or_else(|why| match why {
            Trouble::Lost | Trouble::Unreadable => self.reconnect().and_then(|()| work(self)),
            why => Err(why),
        });
        self.used_at = Utc::now();
        done.map_err(|why| self.login.words.problem(why))
    }

    fn explain(&self, stop: Stop) -> Problem {
        match stop {
            Stop::Trouble(why) => self.login.words.problem(why),
            Stop::Problem(why) => why,
        }
    }

    fn is_open(&self, folder: usize) -> bool {
        self.open.as_ref().is_some_and(|(name, _)| *name == self.folders[folder].name)
    }

    fn go_to(&mut self, folder: usize) -> Result<(), Trouble> {
        if !self.is_open(folder) {
            self.look_into(folder)?;
        }
        Ok(())
    }

    /// Opens a folder, also if it is open already, and says how it is now.
    fn look_into(&mut self, folder: usize) -> Result<Status, Trouble> {
        // A folder that can't be opened leaves none open.
        self.open = None;
        let name = self.folders[folder].name.clone();
        let status = self.reader.look_into(&name)?;
        self.open = Some((name, status.validity));
        Ok(Status { changes: status.changes.filter(|_| self.counts), ..status })
    }

    fn with_role(&self, role: Role) -> Option<usize> {
        self.folders.iter().position(|f| f.role == role)
    }

    fn sync_all(&mut self, mirror: &mut dyn Mirror) -> Result<(), Stop> {
        self.wake()?;
        // They may have changed since the connection was made.
        self.look_up_folders()?;
        mirror.set_folders(&self.shown())?;
        let inbox = self.with_role(Role::Inbox).ok_or("Couldn't find the inbox.").map_err(Problem::from)?;
        mirror.progress("Reading your inbox", 0, 0);
        self.bring(inbox, FIRST, mirror)?;
        self.learn_people(mirror)?;

        let mut closed = 0;
        for folder in 0..self.folders.len() {
            let keep = match self.folders[folder].role {
                Role::Inbox => continue,
                // Only once the person has looked into them.
                Role::Sent | Role::Drafts if mirror.state(&state_key(&self.key(folder)))?.is_none() => continue,
                Role::Archive => KEEP,
                Role::Trash => KEEP_TRASH,
                Role::Spam => KEEP_SPAM,
                Role::Sent | Role::Drafts | Role::Other => KEEP_IN_FOLDER,
            };
            mirror.progress("Reading your folders", folder, self.folders.len());
            match self.bring(folder, keep, mirror) {
                Err(Stop::Trouble(Trouble::Refused)) => closed += 1,
                done => done?,
            }
        }
        if closed > 0 {
            mirror.notice(format!("{} didn't let the app read {closed} of your folders.", self.login.words.name))?;
        }
        // The inbox is read to its end, so that no message in it is left out.
        while self.reach_back(inbox, OLDER, mirror)? {}
        mirror.keep()?;
        Ok(())
    }

    fn key(&self, folder: usize) -> String {
        folder_key(&self.folders[folder].name)
    }

    fn shown(&self) -> Vec<Folder> {
        self.folders.iter().map(|f| {
            let (outer, own) = mail::parent(&self.folders, f);
            // Gmail keeps its own folders in one that can't be opened. Its name depends on the country.
            let own = if self.gmail() { own.trim_start_matches("[Gmail]/").trim_start_matches("[Google Mail]/") } else { own };
            Folder { id: folder_key(&f.name), parent: outer.map(|o| folder_key(&o.name)), name: clean_text(&readable(own), MAX_NAME), role: f.role, holds_all: f.view == Some(View::All) }
        }).collect()
    }

    /// Brings one folder up to date. The first time, only the newest `keep` messages are read.
    fn bring(&mut self, folder: usize, keep: usize, mirror: &mut dyn Mirror) -> Result<(), Stop> {
        let (name, key) = (self.folders[folder].name.clone(), self.key(folder));
        let mut old: Option<Kept> = load(mirror, &state_key(&key))?;
        if let Some(old) = old.as_ref().filter(|o| o.changes.is_some() && !self.is_open(folder)) {
            if old.status() == self.reader.status(&name, true)? {
                return Ok(());
            }
        }
        let status = self.look_into(folder)?;
        let Status { validity, count, .. } = status;
        if old.as_ref().is_none_or(|o| o.validity != validity) {
            mirror.forget_folder(&key)?;
            old = None;
        }
        let known = mirror.numbers(&key)?;
        let first = match &old {
            Some(old) => old.first,
            None => self.number_of_newest(count, keep)?,
        };
        let there: BTreeSet<u32> = if count == 0 { BTreeSet::new() } else { self.reader.numbers(More::NumbersFrom(first))? };
        // `7:*` also gives the last message if all numbers are lower.
        let there: BTreeSet<u32> = there.into_iter().filter(|uid| *uid >= first).collect();
        // Fewer than the folder says it has can't be the whole list.
        let complete = first > 1 || there.len() >= count as usize;
        for uid in known.keys().filter(|uid| **uid >= first && !there.contains(uid)).filter(|_| complete) {
            mirror.take_out(&key, *uid)?;
        }
        if there.iter().any(|uid| known.contains_key(uid)) {
            let since = old.as_ref().and_then(|o| o.changes).filter(|_| status.changes.is_some());
            let changed = self.marks(since.map_or(More::MarksFrom(first), |since| More::ChangedFrom(first, since)))?;
            for (uid, marks) in changed {
                if let Some(id) = known.get(&uid) {
                    mirror.set_marks(id, marks)?;
                }
            }
        }
        let new: Vec<u32> = there.into_iter().rev().filter(|uid| !known.contains_key(uid)).collect();
        self.add(folder, validity, &new, mirror)?;
        // Otherwise the folder would count as up to date, and nobody would look again.
        if complete {
            save(mirror, &state_key(&key), &Kept::new(status, first))?;
        }
        Ok(mirror.keep()?)
    }

    /// Reads older mail of a folder that is up to date. False if there is none.
    fn reach_back(&mut self, folder: usize, more: usize, mirror: &mut dyn Mirror) -> Result<bool, Stop> {
        let key = state_key(&self.key(folder));
        let Some(kept) = load::<Kept>(mirror, &key)?.filter(|k| k.first > 1) else { return Ok(false) };
        let held = mirror.numbers(&self.key(folder))?.range(kept.first..).count();
        self.go_to(folder)?;
        let older = (kept.count as usize).saturating_sub(held);
        let first = match older.saturating_sub(more) {
            _ if older == 0 => 1,
            0 => 1,
            place => self.number_at(place as u32 + 1)?.min(kept.first - 1),
        };
        let new: Vec<u32> = self.reader.numbers(More::NumbersFrom(first))?.into_iter().rev().filter(|uid| (first..kept.first).contains(uid)).collect();
        mirror.progress("Reading older mail", held, kept.count as usize);
        // A search may have brought some of them already.
        let known = mirror.numbers(&self.key(folder))?;
        let new: Vec<u32> = new.into_iter().filter(|uid| !known.contains_key(uid)).collect();
        self.add(folder, kept.validity, &new, mirror)?;
        save(mirror, &key, &Kept { first, ..kept })?;
        mirror.keep()?;
        Ok(first > 1)
    }

    /// The lowest number among the newest `keep` messages of the open folder.
    fn number_of_newest(&mut self, count: u32, keep: usize) -> Result<u32, Trouble> {
        match count.saturating_sub(keep as u32) {
            0 => Ok(1),
            older => self.number_at(older + 1),
        }
    }

    fn number_at(&mut self, place: u32) -> Result<u32, Trouble> {
        let mut found = None;
        self.reader.ask(Question::More(More::NumbersAt(place, place)), |part| found = found.or(mail::uid(part)))?;
        found.ok_or(Trouble::Unreadable)
    }

    fn marks(&mut self, question: More) -> Result<Vec<(u32, Marks)>, Trouble> {
        let mut found = Vec::new();
        self.reader.ask(Question::More(question), |part| {
            let Response::Fetch(_, values) = part else { return };
            let flags = values.iter().find_map(|v| if let AttributeValue::Flags(all) = v { Some(all) } else { None });
            if let (Some(uid), Some(flags)) = (mail::uid(part), flags) {
                let has = |flag: &str| flags.iter().any(|f| f.eq_ignore_ascii_case(flag));
                found.push((uid, Marks { unread: !has("\\Seen"), starred: has("\\Flagged"), answered: has("\\Answered"), deleted: has("\\Deleted") }));
            }
        })?;
        Ok(found)
    }

    /// Adds messages of the open folder, newest first.
    fn add(&mut self, folder: usize, validity: u32, uids: &[u32], mirror: &mut dyn Mirror) -> Result<Vec<String>, Stop> {
        let (key, mut ids) = (self.key(folder), Vec::new());
        for (page, some) in uids.chunks(PAGE).enumerate() {
            if uids.len() > PAGE {
                mirror.progress("Reading your mail", page * PAGE, uids.len());
            }
            let gmail = self.gmail();
            let mut entries = HashMap::new();
            self.reader.ask(Question::More(More::Dates { uids: some, gmail }), |part| {
                let Response::Fetch(_, values) = part else { return };
                let number = values.iter().find_map(|v| if let AttributeValue::GmailMsgId(n) = v { Some(*n) } else { None });
                if let Some(entry) = mail::entry(part, folder, validity) {
                    entries.insert(entry.uid, (entry, number));
                }
            })?;
            let id = |uid: u32, number: Option<u64>| match number {
                Some(number) => format!("{number:x}"),
                None => mail::id(&self.folders[folder].name, validity, uid),
            };
            // In Gmail one message is in several folders, and was read in the first of them.
            let mut unread_yet = Vec::new();
            for uid in some {
                let Some((_, number)) = entries.get(uid) else { continue };
                if gmail && number.is_none() {
                    return Err(Trouble::Unreadable.into());
                }
                let id = id(*uid, *number);
                if mirror.has(&id)? { mirror.put_in(&id, &key, *uid)? } else { unread_yet.push(*uid) }
                ids.push(id);
            }
            let dates: HashMap<u32, &mail::Entry> = entries.iter().map(|(uid, (entry, _))| (*uid, entry)).collect();
            let ids_now: HashMap<u32, String> = entries.iter().map(|(uid, (_, number))| (*uid, id(*uid, *number))).collect();
            let mut found = self.summaries(folder, &dates, &unread_yet)?;
            for uid in unread_yet {
                let (entry, id) = (dates[&uid], &ids_now[&uid]);
                let marks = Marks { unread: entry.unread, starred: entry.pinned, answered: entry.answered, deleted: entry.deleted };
                let message = found.remove(&uid).unwrap_or_else(|| Message {
                    subject: "This message couldn't be read".into(),
                    received_at: entry.received_at,
                    unread: entry.unread,
                    ..Message::default()
                });
                mirror.add(Message { id: id.clone(), ..message }, marks)?;
                mirror.put_in(id, &key, uid)?;
            }
            mirror.keep()?;
        }
        Ok(ids)
    }

    /// A sender can write a message that no answer about it can be read. It must not
    /// keep the others from being read, so the list is cut in half until it is alone.
    fn summaries(&mut self, folder: usize, entries: &HashMap<u32, &mail::Entry>, uids: &[u32]) -> Result<HashMap<u32, Message>, Trouble> {
        match self.reader.summaries(self.provider, &self.folders[folder], entries, uids) {
            Err(Trouble::Unreadable) => {
                self.open = None;
                self.reader = self.login.connect()?;
                self.go_to(folder)?;
                if uids.len() < 2 {
                    return Ok(HashMap::new());
                }
                let (some, others) = uids.split_at(uids.len() / 2);
                let mut found = self.summaries(folder, entries, some)?;
                found.extend(self.summaries(folder, entries, others)?);
                Ok(found)
            }
            done => done,
        }
    }

    /// Who the person writes to, and in iCloud their contacts. Elsewhere the phone's
    /// own address book has those.
    fn learn_people(&mut self, mirror: &mut dyn Mirror) -> Result<(), Stop> {
        mirror.add_written_to(std::slice::from_ref(&self.address))?;
        match self.with_role(Role::Sent) {
            Some(sent) => self.learn_from(sent, mirror)?,
            None => mirror.notice("Couldn't find the Sent folder, so people you've written to may look like strangers.".into())?,
        }
        if self.provider == Provider::ICloud {
            let read_at: Option<DateTime<Utc>> = load(mirror, "contacts")?;
            if read_at.is_none_or(|at| Utc::now() - at > Duration::hours(CONTACTS_AGE)) {
                let contacts = carddav::http().and_then(|http| carddav::Client { http, user: &self.address, password: &self.login.password }.addresses(carddav::ICLOUD, |_, _| {}));
                match contacts {
                    Ok(found) => {
                        mirror.set_contacts(&found.into_iter().collect::<Vec<_>>())?;
                        save(mirror, "contacts", &Utc::now())?;
                    }
                    Err(why) => mirror.notice(format!("Your iCloud contacts weren't read ({why})."))?,
                }
            }
        }
        mirror.set_state(PEOPLE_READ, "yes")?;
        Ok(mirror.keep()?)
    }

    fn learn_from(&mut self, sent: usize, mirror: &mut dyn Mirror) -> Result<(), Stop> {
        let key = "sent";
        // What its numbers mean, and the first that wasn't there yet.
        let old: Option<(u32, u32)> = load(mirror, key)?;
        if !self.is_open(sent) {
            let status = self.reader.status(&self.folders[sent].name, false)?;
            if old == Some((status.validity, status.next)) || status.count == 0 {
                return Ok(());
            }
        }
        let Status { validity, count, next, .. } = self.look_into(sent)?;
        if count == 0 {
            return Ok(());
        }
        let first = match old {
            Some((before, next)) if before == validity => next,
            _ => self.number_of_newest(count, MAX_SENT)?,
        };
        let new: Vec<u32> = self.reader.numbers(More::NumbersFrom(first))?.into_iter().filter(|uid| *uid >= first).collect();
        for (page, some) in new.chunks(PAGE).enumerate() {
            mirror.progress("Learning who you write to", page * PAGE, new.len());
            let mut found = BTreeSet::new();
            self.reader.ask(Question::Recipients(some), |part| found.extend(data(part, is_header).into_iter().flat_map(recipients)))?;
            mirror.add_written_to(&found.into_iter().collect::<Vec<_>>())?;
        }
        // Some services don't say which number comes next when a folder is opened.
        let next = next.max(new.last().map_or(first, |uid| uid + 1));
        Ok(save(mirror, key, &(validity, next))?)
    }

    /// Opens the folder a message is in, and gives its number there.
    fn find(&mut self, id: &str) -> Result<Option<u32>, Trouble> {
        if self.gmail() {
            let Ok(number) = u64::from_str_radix(id, 16) else { return Ok(None) };
            let places = self.folders.iter().enumerate().filter(|(_, f)| f.view == Some(View::All) || matches!(f.role, Role::Trash | Role::Spam));
            for folder in places.map(|(i, _)| i).collect::<Vec<_>>() {
                self.go_to(folder)?;
                if let Some(uid) = self.reader.numbers(More::GmailNumber(number))?.first() {
                    return Ok(Some(*uid));
                }
            }
            return Ok(None);
        }
        let Some((folder, validity, uid)) = mail::place(&self.folders, id) else { return Ok(None) };
        let folder = self.folders.iter().position(|f| f.name == folder.name);
        let Some(folder) = folder else { return Ok(None) };
        self.go_to(folder)?;
        Ok(self.open.as_ref().is_some_and(|(_, now)| *now == validity).then_some(uid))
    }

    fn slice(&mut self, uid: u32, part: &str, from: usize) -> Result<Vec<u8>, Trouble> {
        let mut found = Vec::new();
        self.reader.ask(Question::More(More::Slice { uid, part, from, most: SLICE }), |answer| {
            if let Some(bytes) = data(answer, |s| matches!(s, SectionPath::Part(_, None))) {
                found = bytes.to_vec();
            }
        })?;
        Ok(found)
    }

    fn download(&mut self, id: &str, part: &str) -> Result<Option<Vec<u8>>, Trouble> {
        let Some(uid) = self.find(id)? else { return Ok(None) };
        let headers = self.reader.part_headers(uid, &[part.to_string()])?;
        let Some(mut raw) = headers.get(part).cloned() else { return Ok(None) };
        let start = raw.len();
        // What is sent takes a third more than what comes out of it.
        while raw.len() - start < MAX_ATTACHMENT / 3 * 4 {
            let more = self.slice(uid, part, raw.len() - start)?;
            raw.extend(&more);
            if more.len() < SLICE {
                return Ok(parse(&raw).map(|p| p.root_part().decoded().into_owned()));
            }
        }
        Err(Trouble::Refused)
    }

    fn search_all(&mut self, words: &str, mirror: &mut dyn Mirror) -> Result<Vec<String>, Stop> {
        let literal = self.literals;
        let searched: Vec<usize> = (0..self.folders.len())
            .filter(|i| if self.gmail() { self.folders[*i].view == Some(View::All) } else { !matches!(self.folders[*i].role, Role::Trash | Role::Spam) })
            .take(MAX_SEARCHED)
            .collect();
        let (mut ids, mut refused) = (Vec::new(), 0);
        for folder in &searched {
            self.go_to(*folder)?;
            let question = if self.gmail() { More::GmailSearch { words, literal } } else { More::Search { words, literal } };
            let found = match self.reader.numbers(question) {
                Err(Trouble::Refused) => {
                    refused += 1;
                    continue;
                }
                found => found?,
            };
            let known = mirror.numbers(&self.key(*folder))?;
            let newest: Vec<u32> = found.into_iter().rev().take(MAX_FOUND).collect();
            ids.extend(newest.iter().filter_map(|uid| known.get(uid).cloned()));
            let new: Vec<u32> = newest.into_iter().filter(|uid| !known.contains_key(uid)).collect();
            if !new.is_empty() {
                let validity = self.look_into(*folder)?.validity;
                ids.extend(self.add(*folder, validity, &new, mirror)?);
            }
        }
        if refused == searched.len() {
            return Err(Problem::from(format!("{} couldn't search for that. Try other words.", self.login.words.name)).into());
        }
        Ok(ids)
    }
}

/// The folders that can be opened, each with the part it plays. Gmail's "All Mail"
/// is where archived mail is; other views only repeat what is elsewhere.
pub(super) fn folders(reader: &mut Reader, provider: Provider) -> Result<Vec<mail::Folder>, Trouble> {
    let mut all = every_folder(reader)?;
    let gmail = provider == Provider::Gmail;
    all.retain(|f| f.opens && (f.view.is_none() || gmail && f.view == Some(View::All)));
    for folder in all.iter_mut().filter(|f| f.view == Some(View::All)) {
        folder.role = Role::Archive;
    }
    Ok(all)
}

impl Reading for Mail {
    fn sync(&mut self, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        let done = self.sync_all(mirror);
        self.used_at = if matches!(done, Err(Stop::Trouble(why)) if why != Trouble::Refused) { DateTime::UNIX_EPOCH } else { Utc::now() };
        done.map_err(|why| self.explain(why))
    }

    fn older(&mut self, folder: &str, mirror: &mut dyn Mirror) -> Result<bool, Problem> {
        let mut work = || {
            self.wake()?;
            let Some(folder) = (0..self.folders.len()).find(|i| self.key(*i) == folder) else { return Ok(false) };
            if mirror.state(&state_key(&self.key(folder)))?.is_none() {
                self.bring(folder, PAGE, mirror)?;
                return Ok(true);
            }
            self.reach_back(folder, PAGE, mirror)
        };
        work().map_err(|why| self.explain(why))
    }

    fn read(&mut self, id: &str, look_for_codes: bool) -> Result<Option<super::Content>, Problem> {
        self.try_twice(|mail| {
            let Some(uid) = mail.find(id)? else { return Ok(None) };
            let Some(contents) = mail.reader.contents(uid)? else { return Ok(None) };
            let mut body = phishing::read_body(&contents.html, &contents.plain, contents.attachments());
            if look_for_codes {
                body.qr_sites = Allowance::default().read(&contents.pictures, |p| mail.reader.picture(uid, p)).sites;
            }
            let files = contents.files.into_iter().map(|f| File { part: f.number, name: clean_text(&f.name, MAX_NAME), kind: f.kind, size: f.size, content_id: f.content_id }).collect();
            Ok(Some(super::Content { html: contents.html, plain: contents.plain, files, body }))
        })
    }

    fn headers(&mut self, id: &str) -> Result<Option<Vec<Header>>, Problem> {
        self.try_twice(|mail| {
            let Some(uid) = mail.find(id)? else { return Ok(None) };
            let Some(raw) = mail.reader.header(uid)? else { return Ok(None) };
            Ok(parse(&raw).map(|parsed| {
                let all: Vec<_> = parsed.root_part().headers().iter().map(|h| (h.raw_name().to_string(), String::from_utf8_lossy(h.raw_value()).into_owned())).collect();
                Source::new(all.iter().map(|(name, value)| (name.as_str(), value.as_str())), "", "").headers
            }))
        })
    }

    fn file(&mut self, id: &str, part: &str) -> Result<Vec<u8>, Problem> {
        let place = self.login.words.place;
        self.try_twice(|mail| mail.download(id, part))?.ok_or_else(|| Problem::new(Kind::Gone, format!("That attachment isn't in {place} any more.")))
    }

    fn search(&mut self, words: &str, mirror: &mut dyn Mirror) -> Result<Vec<String>, Problem> {
        let mut work = || {
            self.wake()?;
            self.search_all(words.trim(), mirror)
        };
        work().map_err(|why| self.explain(why))
    }
}

#[cfg(test)]
mod tests;
