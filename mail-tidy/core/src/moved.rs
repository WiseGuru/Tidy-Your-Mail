//! Keeps one id for a message that the app moved, where the mail service gives it
//! a new one. Marks, notes and undoing all go by the id a message had at first.
//! Only here is that turned into the id it has now, and back after a check.
//!
//! Fastmail and Gmail keep a message's id, so for them nothing is ever saved.

use crate::accounts::{delete, Account, Store};
use crate::filing::{Folders, Service};
use crate::marks::message_key;
use crate::problem::Problem;
use crate::source::{Source, Sources};
use crate::Message;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) const FILE: &str = "moved-messages.json";
const WHAT: &str = "messages the app moved";

/// The id a message has now, by the `message_key` of the one it had at first.
pub(crate) type Moved = BTreeMap<String, String>;

impl Store {
    pub(crate) fn all_moved(&self) -> Result<Moved, String> {
        self.saved(FILE, WHAT)
    }

    /// For moves made on another computer.
    pub(crate) fn add_moved(&self, others: Moved) -> Result<(), String> {
        self.change_saved(FILE, WHAT, |all: &mut Moved| {
            for (key, now) in others {
                all.entry(key).or_insert(now);
            }
        })
    }

    /// The account's messages that the app moved: the first id, then the one now.
    fn moved_in(&self, account: &Account) -> Result<HashMap<String, String>, String> {
        let prefix = message_key(&account.id(), "");
        Ok(self.all_moved()?.into_iter().filter_map(|(key, now)| Some((key.strip_prefix(&prefix)?.to_string(), now))).collect())
    }

    /// Gives messages from a check the ids they had at first.
    pub(crate) fn restore_ids(&self, account: &Account, messages: &mut Vec<Message>) {
        // Without the file the check still counts. Only marks on moved mail are lost.
        let first: HashMap<String, String> = self.moved_in(account).unwrap_or_default().into_iter().map(|(first, now)| (now, first)).collect();
        // A message moved during the check may have been seen in both places.
        let seen: HashSet<String> = messages.iter().filter_map(|m| first.get(&m.id).cloned()).collect();
        messages.retain(|m| !seen.contains(&m.id));
        for message in messages {
            if let Some(first) = first.get(&message.id) {
                message.id = first.clone();
            }
        }
    }

    /// The other way round: gives saved messages the ids they have at the service now.
    pub(crate) fn current_ids(&self, account: &Account, messages: &mut [Message]) -> Result<(), String> {
        let moved = self.moved_in(account)?;
        for message in messages {
            if let Some(now) = moved.get(&message.id) {
                message.id = now.clone();
            }
        }
        Ok(())
    }

    /// For an account that is being disconnected.
    pub(crate) fn forget_moved(&self, account: &Account) -> Result<(), String> {
        if self.all_moved().is_err() {
            return delete(&self.file(FILE));
        }
        let prefix = message_key(&account.id(), "");
        self.change_saved(FILE, WHAT, |all: &mut Moved| all.retain(|key, _| !key.starts_with(&prefix)))
    }
}

/// A mail service that finds messages by their first ids.
pub struct Followed<'a, S: Service + ?Sized> {
    service: &'a mut S,
    store: &'a Store,
    account: &'a Account,
}

impl<'a, S: Service + ?Sized> Followed<'a, S> {
    pub fn new(service: &'a mut S, store: &'a Store, account: &'a Account) -> Self {
        Followed { service, store, account }
    }

    fn now(&self, message: &str) -> Result<String, String> {
        Ok(self.store.moved_in(self.account)?.remove(message).unwrap_or_else(|| message.to_string()))
    }
}

impl<S: Service + ?Sized> Service for Followed<'_, S> {
    fn folders(&mut self) -> Result<Folders, Problem> {
        self.service.folders()
    }
    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem> {
        let now = self.now(message)?;
        self.service.folders_of(&now)
    }
    fn make_folder(&mut self, folders: &Folders, parent: &str, name: &str) -> Result<String, Problem> {
        self.service.make_folder(folders, parent, name)
    }
    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
        let now = self.now(message)?;
        let new = self.service.relocate(&now, add, remove)?;
        if let Some(new) = &new {
            let key = message_key(&self.account.id(), message);
            let noted = self.store.change_saved(FILE, WHAT, |all: &mut Moved| _ = all.insert(key, new.clone()));
            noted.map_err(|why| format!("The message was moved, but the app couldn't make a note of that. Look for it in your mail. {why}"))?;
        }
        Ok(new)
    }
    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem> {
        let now = self.now(message)?;
        self.service.set_read(&now, read)
    }
}

#[cfg(feature = "phone")]
impl<S: crate::phone::Changing + ?Sized> crate::phone::Changing for Followed<'_, S> {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem> {
        let now = self.now(message)?;
        self.service.set_star(&now, on)
    }
    fn one_folder_only(&self) -> bool {
        self.service.one_folder_only()
    }
    fn make_archive(&mut self) -> Result<String, Problem> {
        self.service.make_archive()
    }
}

#[cfg(feature = "phone")]
impl Store {
    /// The first ids of the messages the app moved, by the ones they have now.
    pub fn first_ids(&self, account: &Account) -> Result<HashMap<String, String>, String> {
        Ok(self.moved_in(account)?.into_iter().map(|(first, now)| (now, first)).collect())
    }
    /// The id a message has at the service, given its first one.
    pub fn id_now(&self, account: &Account, message: &str) -> Result<String, String> {
        Ok(self.moved_in(account)?.remove(message).unwrap_or_else(|| message.to_string()))
    }
}

/// Reads whole messages by their first ids.
pub struct FollowedSources {
    mail: Box<dyn Sources>,
    moved: HashMap<String, String>,
}

impl FollowedSources {
    pub fn new(mail: Box<dyn Sources>, store: &Store, account: &Account) -> Result<Self, String> {
        Ok(FollowedSources { mail, moved: store.moved_in(account)? })
    }
}

impl Sources for FollowedSources {
    fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
        self.mail.source(self.moved.get(id).map_or(id, String::as_str))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;

    fn moved(account: &Account, first: &str, now: &str) -> Moved {
        Moved::from([(message_key(&account.id(), first), now.into())])
    }

    #[test]
    fn a_message_is_known_by_its_first_id_in_its_own_account_only() {
        let store = TempStore::new("moved");
        let [a, b] = ["a@icloud.com", "b@icloud.com"].map(|address| Account::new(Provider::ICloud, address));
        store.add_moved(moved(&a, "first", "now")).unwrap();
        let ids = |account: &Account, ids: &[&str]| {
            let mut messages: Vec<_> = ids.iter().map(|id| Message { id: id.to_string(), ..Default::default() }).collect();
            store.restore_ids(account, &mut messages);
            messages.into_iter().map(|m| m.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&a, &["now", "x"]), ["first", "x"]);
        assert_eq!(ids(&a, &["first", "x", "now"]), ["x", "first"], "seen in both places, it is listed once");
        assert_eq!(ids(&b, &["now"]), ["now"]);

        store.add_moved(moved(&a, "first", "older")).unwrap();
        assert_eq!(store.moved_in(&a).unwrap()["first"], "now", "what happened here counts for more");
        store.forget_moved(&b).unwrap();
        assert_eq!(store.moved_in(&a).unwrap().len(), 1);
        store.forget_moved(&a).unwrap();
        assert!(store.all_moved().unwrap().is_empty());
    }

    #[test]
    fn a_damaged_file_stops_changes_but_not_a_check() {
        let store = TempStore::new("damaged-moved");
        let account = Account::new(Provider::ICloud, "a@icloud.com");
        store.add_moved(moved(&account, "first", "now")).unwrap();
        std::fs::write(store.file(FILE), "{").unwrap();
        let mut messages = vec![Message { id: "now".into(), ..Default::default() }];
        store.restore_ids(&account, &mut messages);
        assert_eq!(messages[0].id, "now");
        assert!(store.moved_in(&account).is_err());
        store.forget_moved(&account).unwrap();
        assert!(!store.file(FILE).exists());
    }

    #[test]
    fn a_whole_message_is_read_by_its_id_of_now() {
        struct Mail;
        impl Sources for Mail {
            fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
                Err(id.into())
            }
        }
        let store = TempStore::new("moved-sources");
        let account = Account::new(Provider::ICloud, "a@icloud.com");
        store.add_moved(moved(&account, "first", "now")).unwrap();
        let mut mail = FollowedSources::new(Box::new(Mail), &store, &account).unwrap();
        assert_eq!((mail.source("first").unwrap_err(), mail.source("x").unwrap_err()), ("now".into(), "x".into()));
    }
}
