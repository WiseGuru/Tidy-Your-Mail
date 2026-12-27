//! Writes what a sync finds into the database, one account at a time.

use crate::db::Db;
use mail_tidy_core::phone::{Folder, Marks, Mirror};
use mail_tidy_core::problem::{Kind, Problem};
use mail_tidy_core::Message;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};

/// Messages the app moved: their first ids, by the ones they have now.
pub type FirstIds = RwLock<HashMap<String, String>>;

pub struct Copy<'a> {
    pub db: &'a Db,
    pub account: &'a str,
    pub first_ids: &'a FirstIds,
    pub stop: &'a AtomicBool,
    pub progress: &'a dyn Fn(&str, usize, usize),
    /// Called whenever a part is done.
    pub kept: &'a mut dyn FnMut(),
}

impl Copy<'_> {
    /// The id that marks and notes go by.
    fn first(&self, id: &str) -> String {
        self.first_ids.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().unwrap_or_else(|| id.to_string())
    }
}

impl Mirror for Copy<'_> {
    fn state(&self, key: &str) -> Result<Option<String>, Problem> {
        self.db.state(self.account, key)
    }
    fn set_state(&mut self, key: &str, value: &str) -> Result<(), Problem> {
        self.db.set_state(self.account, key, value)
    }
    fn set_folders(&mut self, folders: &[Folder]) -> Result<(), Problem> {
        self.db.set_folders(self.account, folders)
    }
    fn numbers(&self, folder: &str) -> Result<BTreeMap<u32, String>, Problem> {
        self.db.numbers(self.account, folder)
    }
    fn ids(&self) -> Result<Vec<String>, Problem> {
        self.db.ids(self.account)
    }
    fn has(&self, id: &str) -> Result<bool, Problem> {
        self.db.has(self.account, &self.first(id))
    }
    fn add(&mut self, message: Message, marks: Marks) -> Result<(), Problem> {
        let id = self.first(&message.id);
        self.db.add(self.account, &Message { id, ..message }, marks)
    }
    fn put_in(&mut self, id: &str, folder: &str, number: u32) -> Result<(), Problem> {
        self.db.put_in(self.account, &self.first(id), folder, number)
    }
    fn set_places(&mut self, id: &str, folders: &[String]) -> Result<(), Problem> {
        self.db.set_places(self.account, &self.first(id), folders)
    }
    fn set_marks(&mut self, id: &str, marks: Marks) -> Result<(), Problem> {
        self.db.sync_marks(self.account, &self.first(id), marks)
    }
    fn take_out(&mut self, folder: &str, number: u32) -> Result<(), Problem> {
        self.db.take_out(self.account, folder, number)
    }
    fn remove(&mut self, id: &str) -> Result<(), Problem> {
        self.db.remove(self.account, &self.first(id))
    }
    fn forget_folder(&mut self, folder: &str) -> Result<(), Problem> {
        self.db.forget_folder(self.account, folder)
    }
    fn add_written_to(&mut self, addresses: &[String]) -> Result<(), Problem> {
        self.db.add_people(self.account, addresses, false)
    }
    fn set_contacts(&mut self, addresses: &[String]) -> Result<(), Problem> {
        self.db.set_contacts(self.account, addresses)
    }
    fn notice(&mut self, text: String) -> Result<(), Problem> {
        self.db.notice(self.account, &text)
    }
    fn progress(&mut self, what: &str, done: usize, of: usize) {
        (self.progress)(what, done, of);
    }
    fn keep(&mut self) -> Result<(), Problem> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(Problem::new(Kind::Offline, "Stopped."));
        }
        (self.kept)();
        Ok(())
    }
}
