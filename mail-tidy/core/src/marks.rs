//! What the person said about senders and messages, kept in private files on this
//! computer: one list for each kind of mark. Marks count in every account.
//!
//! A damaged file is reported and never replaced, so marks aren't lost silently.

use crate::accounts::{Account, Store};
use crate::write_private;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::sync::{Mutex, PoisonError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// An address to treat like a contact's.
    Known,
    /// An address whose confirmed mail isn't doubted for ordinary signs of a scam.
    NotScam,
    /// An address never listed as spam.
    NotSpam,
    /// One message that isn't a scam, whoever sent it. See `message_key`.
    MessageNotScam,
}

impl Mark {
    pub(crate) const ALL: [Mark; 4] = [Mark::Known, Mark::NotScam, Mark::NotSpam, Mark::MessageNotScam];

    pub(crate) fn file(self) -> &'static str {
        match self {
            Mark::Known => "known-senders.json",
            Mark::NotScam => "not-scam-senders.json",
            Mark::NotSpam => "not-spam-senders.json",
            Mark::MessageNotScam => "not-scam-messages.json",
        }
    }
    fn what(self) -> &'static str {
        match self {
            Mark::Known => "senders you marked as known",
            Mark::NotScam => "senders you said aren't scams",
            Mark::NotSpam => "senders you said aren't spam",
            Mark::MessageNotScam => "messages you said aren't scams",
        }
    }
}

/// Names a message among those the person said something about. Two accounts can use the same message id.
pub(crate) fn message_key(account: &str, message: &str) -> String {
    format!("{account} {message}")
}

impl Store {
    pub fn marks(&self, mark: Mark) -> Result<BTreeSet<String>, String> {
        self.saved(mark.file(), mark.what())
    }

    pub fn mark_sender(&self, mark: Mark, email: &str) -> Result<(), String> {
        self.change(mark, |all| _ = all.insert(email.to_string()))
    }

    /// For marks made on another computer.
    pub(crate) fn add_marks(&self, mark: Mark, others: BTreeSet<String>) -> Result<(), String> {
        self.change(mark, |all| all.extend(others))
    }

    pub fn unmark_sender(&self, mark: Mark, email: &str) -> Result<(), String> {
        self.change(mark, |all| _ = all.remove(email))
    }

    /// `sender` is given only when the mail service confirmed the address, so that
    /// a forged message can't clear whoever it poses as.
    pub fn mark_not_scam(&self, account: &str, message: &str, sender: Option<&str>) -> Result<(), String> {
        self.change(Mark::MessageNotScam, |all| _ = all.insert(message_key(account, message)))?;
        sender.map_or(Ok(()), |email| self.mark_sender(Mark::NotScam, email))
    }

    pub fn unmark_not_scam(&self, account: &str, message: &str, sender: &str) -> Result<(), String> {
        self.unmark_sender(Mark::NotScam, sender)?;
        self.change(Mark::MessageNotScam, |all| _ = all.remove(&message_key(account, message)))
    }

    /// The ids of this account's messages among those said not to be scams.
    pub(crate) fn cleared_messages(&self, account: &Account) -> Result<BTreeSet<String>, String> {
        let prefix = message_key(&account.id(), "");
        Ok(self.marks(Mark::MessageNotScam)?.iter().filter_map(|key| key.strip_prefix(&prefix)).map(str::to_string).collect())
    }

    /// For an account that is being disconnected.
    pub(crate) fn forget_cleared_messages(&self, account: &Account) -> Result<(), String> {
        let prefix = message_key(&account.id(), "");
        self.change(Mark::MessageNotScam, |all| all.retain(|key| !key.starts_with(&prefix)))
    }

    fn change(&self, mark: Mark, change: impl FnOnce(&mut BTreeSet<String>)) -> Result<(), String> {
        self.change_saved(mark.file(), mark.what(), change)
    }

    /// Something the person told the app, or nothing if there is no file yet.
    /// `what` names it in a message to them.
    pub(crate) fn saved<T: DeserializeOwned + Default>(&self, file: &str, what: &str) -> Result<T, String> {
        let bytes = match std::fs::read(self.file(file)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(format!("Couldn't read the {what}: {e}")),
        };
        serde_json::from_slice(&bytes)
            .map_err(|_| format!("The saved list of {what} is damaged. To start a new one, disconnect every account, then connect again."))
    }

    pub(crate) fn change_saved<T>(&self, file: &str, what: &str, change: impl FnOnce(&mut T)) -> Result<(), String>
    where
        T: Clone + Default + PartialEq + Serialize + DeserializeOwned,
    {
        // The phone app does several things at once, and one must not undo another's change.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let before: T = self.saved(file, what)?;
        let mut all = before.clone();
        change(&mut all);
        if all == before {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        write_private(&self.file(file), &bytes).map_err(|e| format!("Couldn't save the {what}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;

    #[test]
    fn each_kind_of_mark_is_saved_and_removed_apart() {
        let store = TempStore::new("marks");
        for mark in Mark::ALL {
            assert!(store.marks(mark).unwrap().is_empty(), "no file yet");
            store.mark_sender(mark, "a@shop.example").unwrap();
            store.mark_sender(mark, "b@shop.example").unwrap();
            assert_eq!(store.marks(mark).unwrap().len(), 2, "{mark:?}");
            #[cfg(unix)]
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(store.file(mark.file())).unwrap().permissions()) & 0o777, 0o600);
            store.unmark_sender(mark, "a@shop.example").unwrap();
            assert_eq!(store.marks(mark).unwrap(), BTreeSet::from(["b@shop.example".into()]));
        }
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let store = TempStore::new("damaged-marks");
        store.mark_sender(Mark::Known, "a@shop.example").unwrap();
        let file = store.file(Mark::Known.file());
        std::fs::write(&file, "[\"a@shop.example\"").unwrap();
        assert!(store.marks(Mark::Known).unwrap_err().contains("damaged"));
        assert!(store.mark_sender(Mark::Known, "b@shop.example").is_err() && store.unmark_sender(Mark::Known, "a@shop.example").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[\"a@shop.example\"");
    }

    #[test]
    fn a_cleared_message_belongs_to_one_account() {
        let store = TempStore::new("cleared");
        let [a, b] = ["a@x.example", "b@x.example"].map(|address| Account::new(Provider::Gmail, address));
        for account in [&a, &b] {
            store.mark_not_scam(&account.id(), "M1", None).unwrap();
        }
        store.mark_not_scam(&a.id(), "M2", Some("shop@x.example")).unwrap();
        assert_eq!(store.cleared_messages(&a).unwrap(), BTreeSet::from(["M1".into(), "M2".into()]));
        assert_eq!(store.marks(Mark::NotScam).unwrap(), BTreeSet::from(["shop@x.example".into()]));

        store.unmark_not_scam(&a.id(), "M2", "shop@x.example").unwrap();
        assert!(store.marks(Mark::NotScam).unwrap().is_empty());
        store.forget_cleared_messages(&a).unwrap();
        assert!(store.cleared_messages(&a).unwrap().is_empty());
        assert_eq!(store.cleared_messages(&b).unwrap().len(), 1);
    }
}
