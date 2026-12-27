//! Brings an account up to date without reading all of it again.
//!
//! A whole check leaves a mark where it began: the cursor. An update asks the mail
//! service what changed since then, puts that into the saved mailbox, and runs the same
//! rules over all of it. What comes out has to be what a whole check would have found,
//! and the tests of each service compare the two.
//!
//! Everything here reads. It has no way to change mail.

use crate::accounts::{Account, Progress, Store};
use crate::phishing::{self, Bodies};
use crate::problem::Problem;
use crate::review::SetAside;
use crate::waiting::Listener;
use crate::{gmail, icloud, jmap, google, Mailbox, Message, People};
use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, HashSet};

/// An update could miss something small, such as a sent message that was deleted. Reading
/// everything again now and then keeps that from adding up.
const WHOLE_EVERY: Duration = Duration::days(7);
const CONTACTS_EVERY: Duration = Duration::days(1);

/// Gets what is happening, how much is done, and out of how much.
pub(crate) type Say<'a> = &'a dyn Fn(&str, usize, usize);

/// How far an update looks, for a service where looking everywhere takes long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Where new mail arrives.
    Near,
    Everywhere,
}

/// What each mail service does its own way.
pub(crate) trait Updates: Send {
    /// Where changes start from now on. Asked for before a whole check, so that mail that
    /// arrives during it is found by the next update.
    fn cursor(&mut self) -> Result<String, Problem>;

    fn whole(&mut self, limit: usize, others: &People, say: Say) -> Result<Mailbox, Problem>;

    /// Whether anything changed. Has to cost next to nothing.
    fn has_news(&mut self, cursor: &str) -> Result<bool, Problem>;

    /// Puts what changed into the mailbox: messages, people written to, folders and the
    /// total. New messages have no `body` yet. Returns the next cursor, or None if only a
    /// whole check will do. The mailbox is of no use then, or after an error.
    fn changes(&mut self, mailbox: &mut Mailbox, cursor: &str, limit: usize, reach: Reach, say: Say) -> Result<Option<String>, Problem>;

    /// The addresses of all contacts.
    fn contacts(&mut self) -> Result<HashSet<String>, Problem>;

    fn texts(&mut self, ids: &[String], strangers: &HashSet<String>, say: Say) -> Bodies;

    /// How many messages of Trash and of Spam a whole check reads.
    fn most(&self) -> (usize, usize);

    fn listener(&self) -> Result<Listener, Problem>;
}

/// A signed-in connection that can only read.
pub struct Connection {
    service: Box<dyn Updates>,
    pub address: String,
}

impl Connection {
    pub fn fastmail(token: &str) -> Result<Self, Problem> {
        let client = jmap::Client::sign_in(token)?;
        Ok(Connection { address: client.username.clone(), service: Box::new(client) })
    }

    pub fn gmail(credentials: google::Credentials, store: &Store, account: &Account) -> Result<Self, Problem> {
        let client = gmail::Client::connect(credentials, |_| store.gmail_cache(account))?;
        Ok(Connection { address: client.address.clone(), service: Box::new(client) })
    }

    pub fn icloud(address: &str, password: &str) -> Result<Self, Problem> {
        let client = icloud::Client::sign_in(address, password)?;
        Ok(Connection { address: client.address.clone(), service: Box::new(client) })
    }

    /// Waits for word of new mail, on a connection of its own.
    pub fn listener(&self) -> Result<Listener, Problem> {
        self.service.listener()
    }

    /// Whether anything changed since the last check. Yes if that isn't known.
    pub fn has_news(&mut self, cursor: Option<&str>) -> Result<bool, Problem> {
        cursor.map_or(Ok(true), |cursor| self.service.has_news(cursor))
    }

    /// Checks the account and saves what was found: only what changed if that is possible,
    /// otherwise everything. A `limit` comes from the person, who asked for this check.
    /// Without one it is that of the last check, and an account that was never checked is
    /// left alone.
    pub fn check(&mut self, store: &Store, account: &Account, limit: Option<usize>, reach: Reach, say: Say) -> Result<Checked, Problem> {
        let compare = |mailbox: &mut Mailbox| {
            say("Comparing links with lists of scam sites", 0, 0);
            store.bad_sites().compare(mailbox);
        };
        check(self.service.as_mut(), store, account, limit, reach, Utc::now(), &compare, say)
    }
}

/// What a check did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Messages that weren't there at the check before. Empty after a whole check.
    pub new: Vec<String>,
    /// Where the next update starts. None if nothing was checked.
    pub cursor: Option<String>,
    pub whole: bool,
}

/// `compare` looks for sites that are on a list of scam sites.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check(service: &mut dyn Updates, store: &Store, account: &Account, limit: Option<usize>, reach: Reach, now: DateTime<Utc>, compare: &dyn Fn(&mut Mailbox), say: Say) -> Result<Checked, Problem> {
    let others = store.people_elsewhere(account)?;
    let asked = limit.is_some();
    let saved = store.saved_mailbox(account).and_then(|saved| Some((saved.mailbox, saved.progress?, saved.held)));
    let Some(limit) = limit.or(saved.as_ref().map(|(_, p, _)| p.limit)) else { return Ok(Checked::default()) };

    if let Some((mailbox, progress, held)) = saved.filter(|(_, p, _)| p.limit == limit && now - p.whole_at < WHOLE_EVERY) {
        let before: HashSet<String> = mailbox.messages.iter().map(|m| m.id.clone()).collect();
        let held = if asked { Vec::new() } else { hold(store, account, held, &mailbox, now) };
        if let Some((mut mailbox, progress)) = update(service, store, account, mailbox, progress, &others, reach, now, say)? {
            compare(&mut mailbox);
            let cursor = Some(progress.cursor.clone());
            store.restore_ids(account, &mut mailbox.messages);
            let new = mailbox.messages.iter().filter(|m| !before.contains(&m.id)).map(|m| m.id.clone()).collect();
            store.save_progress(account, mailbox, now, Some(progress), held)?;
            return Ok(Checked { new, cursor, whole: false });
        }
    }

    let cursor = service.cursor()?;
    let mut mailbox = service.whole(limit, &others, say)?;
    compare(&mut mailbox);
    store.save_progress(account, mailbox, now, Some(Progress { cursor: cursor.clone(), limit, whole_at: now, contacts_at: now }), Vec::new())?;
    Ok(Checked { new: Vec::new(), cursor: Some(cursor), whole: true })
}

/// The messages to keep showing as they were, because the person marked them as read or
/// moved them in the app. An update that nobody asked for would otherwise take them off the
/// page within seconds, and the way to undo it too.
fn hold(store: &Store, account: &Account, mut held: Vec<Message>, before: &Mailbox, now: DateTime<Utc>) -> Vec<Message> {
    // Without the file there is nothing to undo either.
    let aside = store.messages_set_aside(account, now).unwrap_or_default();
    let changed = |id: &String| matches!(aside.get(id), Some(SetAside::MarkedRead | SetAside::Filed { .. }));
    held.retain(|m| changed(&m.id));
    let have: HashSet<String> = held.iter().map(|m| m.id.clone()).collect();
    // One that isn't unread any more was dealt with before the last check she asked for.
    held.extend(before.messages.iter().filter(|m| m.unread && !m.trashed && changed(&m.id) && !have.contains(&m.id)).cloned());
    held
}

/// The saved mailbox, brought up to date. None if everything has to be read.
#[allow(clippy::too_many_arguments)]
fn update(service: &mut dyn Updates, store: &Store, account: &Account, mut mailbox: Mailbox, mut progress: Progress, others: &People, reach: Reach, now: DateTime<Utc>, say: Say) -> Result<Option<(Mailbox, Progress)>, Problem> {
    say("Looking for new mail", 0, 0);
    store.current_ids(account, &mut mailbox.messages)?;
    let folders = mailbox.folders.clone();
    let Some(cursor) = service.changes(&mut mailbox, &progress.cursor, progress.limit, reach, say)? else { return Ok(None) };
    progress.cursor = cursor;
    // Messages that didn't change would still have the old name of a folder.
    if folders.iter().any(|old| !mailbox.folders.contains(old)) {
        return Ok(None);
    }
    if now - progress.contacts_at >= CONTACTS_EVERY {
        // Otherwise the ones from before still protect people. It is tried again next time.
        if let Ok(found) = service.contacts() {
            mailbox.people.contacts = found;
            progress.contacts_at = now;
        }
    }
    keep_newest(&mut mailbox.messages, progress.limit, service.most());
    read_texts(service, &mut mailbox, others, now, say);
    Ok(Some((mailbox, progress)))
}

/// Trash first, then Spam, then the rest, each with the newest first and no more than a
/// whole check would read.
fn keep_newest(messages: &mut Vec<Message>, limit: usize, (trash, spam): (usize, usize)) {
    let group = |m: &Message| if m.trashed { 0 } else if m.spam { 1 } else { 2 };
    messages.sort_by_key(|m| (group(m), std::cmp::Reverse(m.received_at)));
    let mut left = [trash, spam, limit];
    messages.retain(|m| {
        let left = &mut left[group(m)];
        let fits = *left > 0;
        *left -= usize::from(fits);
        fits
    });
}

/// Which texts are needed is decided for the whole mailbox, as in a whole check, but only
/// those that weren't read before are asked for.
fn read_texts(service: &mut dyn Updates, mailbox: &mut Mailbox, others: &People, now: DateTime<Utc>, say: Say) {
    let everyone = &mailbox.people.with(others);
    // `to_read` leaves out what is an obvious scam by its headers. With a text it would be
    // obvious more often, and what was found in that text would be lost here.
    let mut read: HashMap<String, phishing::Body> = mailbox.messages.iter_mut().filter_map(|m| Some((m.id.clone(), m.body.take()?))).collect();
    let (ids, more) = phishing::to_read(&mailbox.messages, everyone, now);
    for m in &mut mailbox.messages {
        if ids.contains(&m.id) {
            m.body = read.remove(&m.id);
        }
    }
    let has_text: HashSet<&str> = mailbox.messages.iter().filter(|m| m.body.is_some()).map(|m| m.id.as_str()).collect();
    let missing: Vec<String> = ids.into_iter().filter(|id| !has_text.contains(id.as_str())).collect();
    mailbox.text_notices.clear();
    let bodies = if missing.is_empty() { Bodies::default() } else { service.texts(&missing, &phishing::from_strangers(&mailbox.messages, everyone), say) };
    phishing::add_bodies(&mut mailbox.messages, missing.len(), more, bodies, &mut mailbox.text_notices);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;
    use serde_json::Value;

    /// Checks a stand-in account, lets `happen` change it, updates, and compares the result
    /// with a whole check of the same mail. Returns the update and what it saved.
    pub(crate) fn updated_like_new(name: &str, provider: Provider, address: &str, mut connect: impl FnMut() -> Box<dyn Updates>, happen: impl FnOnce()) -> (Checked, Mailbox) {
        let store = TempStore::new(name);
        let account = Account::new(provider, address);
        store.add(&account).unwrap();
        let now = Utc::now();
        let mut service = connect();
        let mut run = |limit| check(service.as_mut(), &store, &account, limit, Reach::Everywhere, now, &|_| {}, &|_, _, _| {}).unwrap();
        assert!(run(None) == Checked::default() && store.saved_mailbox(&account).is_none(), "an account that was never checked is left alone");
        assert!(run(Some(1_000)).whole);
        let nothing = run(None);
        assert!(!nothing.whole && nothing.new.is_empty(), "{nothing:?}");
        happen();
        let checked = run(Some(1_000));
        assert!(!checked.whole);
        let saved = store.saved_mailbox(&account).unwrap().mailbox;
        same(&saved, &connect().whole(1_000, &People::default(), &|_, _, _| {}).unwrap());
        assert!(run(Some(999)).whole, "another limit needs everything");
        (checked, saved)
    }

    fn same(updated: &Mailbox, whole: &Mailbox) {
        let all = |mailbox: &Mailbox| {
            let mut all: Vec<Value> = mailbox.messages.iter().map(|m| serde_json::to_value(m).unwrap()).collect();
            all.sort_by_key(|m| m["id"].as_str().unwrap().to_string());
            all
        };
        for (a, b) in all(updated).iter().zip(&all(whole)) {
            assert_eq!(a, b);
        }
        assert_eq!((updated.messages.len(), updated.total, &updated.folders), (whole.messages.len(), whole.total, &whole.folders));
        assert_eq!((&updated.people.contacts, &updated.people.written_to, &updated.people.own), (&whole.people.contacts, &whole.people.written_to, &whole.people.own));
    }

    /// A service whose cursor can be refused, and that counts whole checks.
    #[derive(Default)]
    struct Stub {
        refuses: bool,
        whole: usize,
        contacts: usize,
        renamed: bool,
        mail: Vec<Message>,
    }

    impl Updates for Stub {
        fn cursor(&mut self) -> Result<String, Problem> {
            Ok("1".into())
        }
        fn whole(&mut self, _: usize, _: &People, _: Say) -> Result<Mailbox, Problem> {
            self.whole += 1;
            Ok(Mailbox { folders: vec![crate::KnownFolder { id: "a".into(), path: "Bills".into() }], messages: self.mail.clone(), ..Default::default() })
        }
        fn has_news(&mut self, _: &str) -> Result<bool, Problem> {
            Ok(true)
        }
        fn changes(&mut self, mailbox: &mut Mailbox, _: &str, _: usize, _: Reach, _: Say) -> Result<Option<String>, Problem> {
            if self.renamed {
                mailbox.folders[0].path = "Invoices".into();
            }
            mailbox.messages = self.mail.clone();
            Ok((!self.refuses).then(|| "2".into()))
        }
        fn contacts(&mut self) -> Result<HashSet<String>, Problem> {
            self.contacts += 1;
            Ok(HashSet::new())
        }
        fn texts(&mut self, _: &[String], _: &HashSet<String>, _: Say) -> Bodies {
            Bodies::default()
        }
        fn most(&self) -> (usize, usize) {
            (10, 10)
        }
        fn listener(&self) -> Result<Listener, Problem> {
            unreachable!()
        }
    }

    #[test]
    fn everything_is_read_again_only_when_it_has_to_be() {
        let store = TempStore::new("update-whole");
        let account = Account::new(Provider::Fastmail, "pat@fastmail.example");
        store.add(&account).unwrap();
        let start = Utc::now();
        let mut stub = Stub::default();
        let run = |stub: &mut Stub, days: i64| {
            let done = check(stub, &store, &account, Some(10), Reach::Near, start + Duration::days(days), &|_| {}, &|_, _, _| {}).unwrap();
            (done.whole, done.cursor.unwrap())
        };
        assert_eq!(run(&mut stub, 0), (true, "1".into()));
        assert_eq!((run(&mut stub, 0), stub.contacts), ((false, "2".into()), 0));
        assert_eq!((run(&mut stub, 1), run(&mut stub, 1), stub.contacts), ((false, "2".into()), (false, "2".into()), 1), "contacts once a day");
        stub.refuses = true;
        assert!(run(&mut stub, 1).0, "the service forgot where the changes start");
        stub = Stub { renamed: true, ..Default::default() };
        assert!(run(&mut stub, 1).0, "mail that didn't change would keep the old name");
        stub.renamed = false;
        assert!(!run(&mut stub, 7).0 && run(&mut stub, 8).0, "once a week");
    }

    #[test]
    fn what_the_person_changed_can_be_undone_until_the_next_check_she_asks_for() {
        let store = TempStore::new("update-held");
        let account = Account::new(Provider::Fastmail, "pat@fastmail.example");
        store.add(&account).unwrap();
        let now = Utc::now();
        let mail = |id: &str, unread| Message { id: id.into(), from_email: "a@x.example".into(), unread, received_at: now, ..Default::default() };
        let mut stub = Stub { mail: vec![mail("m1", true), mail("m2", true)], ..Default::default() };
        let run = |stub: &mut Stub, limit| check(stub, &store, &account, limit, Reach::Near, now, &|_| {}, &|_, _, _| {}).unwrap();
        run(&mut stub, Some(10));
        let shown = || store.shown_mailbox(&account).unwrap().mailbox.messages.iter().map(|m| (m.id.clone(), m.unread)).collect::<std::collections::BTreeMap<_, _>>();
        let both = |first, second| [("m1".to_string(), first), ("m2".to_string(), second)].into();

        // She marks one as read in the app, and the other somewhere else.
        store.set_aside(&account.id(), "m1", Some(SetAside::MarkedRead)).unwrap();
        stub.mail = vec![mail("m1", false), mail("m2", false)];
        for _ in 0..2 {
            run(&mut stub, None);
            assert_eq!(shown(), both(true, false));
            assert!(store.saved_mailbox(&account).unwrap().mailbox.messages.iter().all(|m| !m.unread), "what is saved is how it is");
        }
        // Undone, so it is as the service says.
        store.set_aside(&account.id(), "m1", None).unwrap();
        stub.mail[0].unread = true;
        run(&mut stub, None);
        assert!(store.saved_mailbox(&account).unwrap().held.is_empty());
        // Moved where no update looks, then checked by hand.
        store.set_aside(&account.id(), "m1", Some(SetAside::MarkedRead)).unwrap();
        stub.mail.remove(0);
        run(&mut stub, None);
        assert_eq!(shown(), both(true, false));
        run(&mut stub, Some(10));
        assert_eq!(shown(), [("m2".to_string(), false)].into());
    }

    #[test]
    fn the_newest_are_kept_in_each_group() {
        let message = |id: &str, days: i64, trashed, spam| Message { id: id.into(), received_at: Utc::now() - Duration::days(days), trashed, spam, ..Default::default() };
        let mut all = vec![message("old", 9, false, false), message("new", 1, false, false), message("mid", 5, false, false), message("t1", 3, true, false), message("t2", 2, true, false), message("s", 4, false, true)];
        keep_newest(&mut all, 2, (1, 1));
        assert_eq!(all.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["t2", "s", "new", "mid"]);
    }
}
