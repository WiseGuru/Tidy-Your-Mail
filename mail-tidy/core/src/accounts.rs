//! The connected accounts and what was last read from each, kept in private
//! files on this computer. Sign-ins are not here: the app keeps those in the
//! system's password store.
//!
//! A damaged list of accounts is reported, and set aside rather than overwritten.
//! A damaged mailbox only means that the account has to be checked again.

use crate::ai::{prices, settings, usage};
use crate::bad_sites;
use crate::custom_rules;
use crate::phishing::FINDINGS_VERSION;
use crate::filing;
use crate::flags;
use crate::marks::Mark;
use crate::moved;
use crate::review;
use crate::themes;
use crate::{app_updates, arrivals, write_private, Mailbox, Message, People, Provider};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const LIST: &str = "accounts.json";
const DAMAGED_LIST: &str = "accounts.damaged.json";
/// Where Gmail details were kept when only one account could be connected.
const OLD_GMAIL_CACHE: &str = "gmail-cache.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub provider: Provider,
    /// Lowercased.
    pub address: String,
}

impl Account {
    pub fn new(provider: Provider, address: &str) -> Self {
        Account { provider, address: address.to_lowercase() }
    }

    /// Names the account to the window, in file names and in the password store.
    /// Worked out from the account, so signing in again finds the same one, and
    /// nothing outside can choose it.
    pub fn id(&self) -> String {
        let hash = Sha256::digest(format!("{:?} {}", self.provider, self.address));
        hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// What an account held when it was last checked.
#[derive(Serialize, Deserialize)]
pub(crate) struct SavedMailbox {
    pub checked_at: DateTime<Utc>,
    findings_version: u32,
    pub mailbox: Mailbox,
    /// Where the next update starts. None in files from before there were updates.
    #[serde(default)]
    pub progress: Option<Progress>,
    /// Messages that the person marked as read or moved in the app, as they were before.
    /// See `Store::shown_mailbox`.
    #[serde(default)]
    pub held: Vec<Message>,
}

/// How far an account was read. Kept in one file with the mailbox, so that they always
/// belong together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Progress {
    /// Where the changes start that haven't been looked at. Only its service can read it.
    pub cursor: String,
    /// The most messages that were asked for.
    pub limit: usize,
    /// When everything was last read, and when the contacts were.
    pub whole_at: DateTime<Utc>,
    pub contacts_at: DateTime<Utc>,
}

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Store { folder }
    }

    pub fn list(&self) -> Result<Vec<Account>, String> {
        match fs::read(self.folder.join(LIST)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "The saved list of your accounts is damaged. Connect each account again to start a new list.".into()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("Couldn't read the saved list of your accounts: {e}")),
        }
    }

    /// The connected account with this id. An id from the window has to pass
    /// through here before anything is done with it.
    pub fn find(&self, id: &str) -> Result<Account, String> {
        self.list()?.into_iter().find(|a| a.id() == id).ok_or_else(|| "That account isn't connected any more.".into())
    }

    /// Adds the account, unless it is there already.
    pub fn add(&self, account: &Account) -> Result<(), String> {
        let mut all = match self.list() {
            Ok(all) => all,
            Err(_) => {
                fs::rename(self.folder.join(LIST), self.folder.join(DAMAGED_LIST)).map_err(|e| format!("Couldn't start a new list of accounts: {e}"))?;
                Vec::new()
            }
        };
        if !all.contains(account) {
            all.push(account.clone());
            self.save_list(&all)?;
        }
        Ok(())
    }

    /// Deletes everything saved from the account. Its place in the list goes
    /// last, so that a failure can be tried again.
    pub fn remove(&self, account: &Account) -> Result<(), String> {
        let left: Vec<Account> = self.list()?.into_iter().filter(|a| a != account).collect();
        delete(&self.mailbox_file(account))?;
        delete(&self.gmail_cache(account))?;
        delete(&self.readings_file(account))?;
        delete(&self.folder_choices_file(account))?;
        delete(&self.theme_choices_file(account))?;
        delete(&self.site_checks_file(account))?;
        if left.is_empty() {
            for name in bad_sites::files() {
                delete(&self.folder.join(name))?;
            }
            for name in Mark::ALL.map(Mark::file).into_iter().chain([review::FILE, flags::FILE, custom_rules::FILE, themes::FILE, filing::FILE, moved::FILE, settings::FILE, prices::FILE, usage::FILE, arrivals::FILE, DAMAGED_LIST, OLD_GMAIL_CACHE, LIST]) {
                delete(&self.folder.join(name))?;
            }
            // About the app and not the accounts, so it goes only if it is damaged.
            if self.app_updates().is_err() {
                delete(&self.file(app_updates::FILE))?;
            }
            return Ok(());
        }
        self.forget_cleared_messages(account)?;
        self.forget_set_aside(account)?;
        self.forget_flags(account)?;
        self.forget_filing(account)?;
        self.forget_moved(account)?;
        self.save_list(&left)
    }

    fn save_list(&self, all: &[Account]) -> Result<(), String> {
        let bytes = serde_json::to_vec(all).map_err(|e| e.to_string())?;
        write_private(&self.folder.join(LIST), &bytes).map_err(|e| format!("Couldn't save the list of your accounts: {e}"))
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Senders, subjects and previews already read from Gmail, and which senders were written to.
    pub fn gmail_cache(&self, account: &Account) -> PathBuf {
        self.folder.join(format!("gmail-{}.json", account.id()))
    }

    /// Gives this account the Gmail details saved before there could be several,
    /// so they aren't all read again. If they are another account's, the Gmail
    /// reader sees that and doesn't use them.
    pub fn take_over_old_gmail_cache(&self, account: &Account) -> Result<(), String> {
        let (old, new) = (self.folder.join(OLD_GMAIL_CACHE), self.gmail_cache(account));
        if new.exists() {
            return delete(&old);
        }
        match fs::rename(old, new) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("Couldn't keep the saved mail details: {e}")),
            _ => Ok(()),
        }
    }

    fn mailbox_file(&self, account: &Account) -> PathBuf {
        self.folder.join(format!("mailbox-{}.json", account.id()))
    }

    /// Without a place for updates to start, so the next check reads everything.
    pub fn save_mailbox(&self, account: &Account, mailbox: Mailbox, checked_at: DateTime<Utc>) -> Result<(), String> {
        self.save_progress(account, mailbox, checked_at, None, Vec::new())
    }

    pub(crate) fn save_progress(&self, account: &Account, mut mailbox: Mailbox, checked_at: DateTime<Utc>, progress: Option<Progress>, held: Vec<Message>) -> Result<(), String> {
        self.restore_ids(account, &mut mailbox.messages);
        let saved = SavedMailbox { checked_at, findings_version: FINDINGS_VERSION, mailbox, progress, held };
        let bytes = serde_json::to_vec(&saved).map_err(|e| e.to_string())?;
        write_private(&self.mailbox_file(account), &bytes).map_err(|e| format!("Mail was checked, but the results couldn't be saved: {e}"))
    }

    /// None if the account hasn't been checked, or only by older rules, whose
    /// findings could miss a scam.
    pub(crate) fn saved_mailbox(&self, account: &Account) -> Option<SavedMailbox> {
        let saved: SavedMailbox = serde_json::from_slice(&fs::read(self.mailbox_file(account)).ok()?).ok()?;
        (saved.findings_version == FINDINGS_VERSION).then_some(saved)
    }

    /// The mailbox to make lists from. A message she just marked as read or moved is in it as
    /// it was, so that she can still undo that, though the app has heard of the change since.
    pub(crate) fn shown_mailbox(&self, account: &Account) -> Option<SavedMailbox> {
        let mut saved = self.saved_mailbox(account)?;
        for old in std::mem::take(&mut saved.held) {
            match saved.mailbox.messages.iter_mut().find(|m| m.id == old.id) {
                Some(now) => *now = old,
                None => saved.mailbox.messages.push(old),
            }
        }
        Some(saved)
    }

    /// People known from everywhere but this account: her marks and rules, and her
    /// other accounts. Marks that can't be read are left out here; `overview` says so.
    pub fn people_elsewhere(&self, account: &Account) -> Result<People, String> {
        let marks = |mark| self.marks(mark).unwrap_or_default();
        let mut people = People { marked: marks(Mark::Known), not_scam: marks(Mark::NotScam), rules: self.custom_rules().unwrap_or_default(), ..Default::default() };
        for other in self.list()?.iter().filter(|a| *a != account) {
            if let Some(saved) = self.saved_mailbox(other) {
                people.add(&saved.mailbox.people);
            }
        }
        Ok(people)
    }
}

pub(crate) fn delete(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("Couldn't delete the saved mail details: {e}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::overview::overview;
    use crate::{gmail, jmap};
    use std::ops::Deref;

    /// A store in a folder of its own, removed even when the test fails.
    pub(crate) struct TempStore(Store);
    impl TempStore {
        pub(crate) fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("mail-tidy-store-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            TempStore(Store::new(folder))
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
        /// Two accounts, each checked once against its stand-in service.
        fn with_two_accounts(name: &str) -> (Self, Account, Account) {
            let store = TempStore::new(name);
            let fastmail = Account::new(Provider::Fastmail, "Pat@fastmail.example");
            let gmail = Account::new(Provider::Gmail, "Me@Gmail.example");
            for account in [&fastmail, &gmail] {
                store.add(account).unwrap();
            }
            store.save_mailbox(&fastmail, jmap::tests::scanned(&People::default()), Utc::now()).unwrap();
            store.save_mailbox(&gmail, gmail::tests::scanned(&store.gmail_cache(&gmail)), Utc::now()).unwrap();
            (store, fastmail, gmail)
        }
    }
    impl Deref for TempStore {
        type Target = Store;
        fn deref(&self) -> &Store {
            &self.0
        }
    }
    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    #[test]
    fn an_account_is_listed_once_and_found_only_by_its_own_id() {
        let store = TempStore::new("list");
        assert!(store.list().unwrap().is_empty());
        let account = Account::new(Provider::Gmail, "Me@Gmail.example");
        store.add(&account).unwrap();
        store.add(&Account::new(Provider::Gmail, "me@gmail.example")).unwrap();
        assert_eq!(store.list().unwrap(), std::slice::from_ref(&account));
        assert_eq!(store.find(&account.id()).unwrap(), account);
        assert_ne!(account.id(), Account::new(Provider::Fastmail, "me@gmail.example").id());
        for id in ["", "../accounts", "me@gmail.example"] {
            assert!(store.find(id).is_err(), "{id}");
        }
    }

    #[test]
    fn a_damaged_list_is_reported_and_set_aside() {
        let store = TempStore::new("damaged-list");
        let account = Account::new(Provider::Fastmail, "a@x.example");
        store.add(&account).unwrap();
        fs::write(store.folder.join(LIST), "[{").unwrap();
        assert!(store.list().unwrap_err().contains("damaged"));
        assert!(store.remove(&account).is_err());
        store.add(&account).unwrap();
        assert_eq!(store.list().unwrap(), [account]);
        assert_eq!(fs::read_to_string(store.folder.join(DAMAGED_LIST)).unwrap(), "[{");
    }

    #[test]
    fn what_is_saved_is_private_and_holds_no_message_text() {
        let (store, ..) = TempStore::with_two_accounts("private");
        assert_eq!(store.files().len(), 4, "{:?}", store.files());
        for name in store.files() {
            let file = store.folder.join(&name);
            #[cfg(unix)]
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600, "{name}");
            let text = fs::read_to_string(&file).unwrap();
            assert!(!text.contains("Private") && !text.contains("/token"), "{name}");
        }
    }

    #[test]
    fn a_damaged_or_outdated_mailbox_counts_as_not_checked() {
        let (store, fastmail, gmail) = TempStore::with_two_accounts("outdated");
        let file = store.mailbox_file(&fastmail);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace(&format!("\"findings_version\":{FINDINGS_VERSION}"), "\"findings_version\":0")).unwrap();
        assert!(store.saved_mailbox(&fastmail).is_none());
        fs::write(&file, &text[..text.len() / 2]).unwrap();
        assert!(store.saved_mailbox(&fastmail).is_none());
        assert!(store.saved_mailbox(&gmail).is_some());
    }

    #[test]
    fn people_are_shared_without_being_saved_in_the_other_account() {
        let (store, fastmail, gmail) = TempStore::with_two_accounts("people");
        store.mark_sender(Mark::Known, "marked@x.example").unwrap();
        let elsewhere = store.people_elsewhere(&gmail).unwrap();
        assert!(elsewhere.know("marked@x.example") && elsewhere.own.contains("pat@fastmail.example"));
        assert!(!elsewhere.own.contains("me@gmail.example"));
        assert!(!store.saved_mailbox(&gmail).unwrap().mailbox.people.know("pat@fastmail.example"));

        store.remove(&fastmail).unwrap();
        let left = store.people_elsewhere(&gmail).unwrap();
        assert!(left.know("marked@x.example") && !left.know("pat@fastmail.example"));
    }

    #[test]
    fn removing_an_account_leaves_the_other_whole_and_the_last_leaves_nothing() {
        let (store, fastmail, gmail) = TempStore::with_two_accounts("remove");
        store.mark_sender(Mark::Known, "marked@x.example").unwrap();
        store.mark_not_scam(&gmail.id(), "k1", Some("shop@x.example")).unwrap();
        store.mark_sender(Mark::NotSpam, "news@x.example").unwrap();
        store.set_aside(&gmail.id(), "k1", Some(review::SetAside::Done)).unwrap();
        store.flag(&gmail.id(), "k1", flags::Flag::Scam, Some("trick@x.example")).unwrap();
        store.allow_changes(&gmail, true).unwrap();
        store.remove_rule("Porsche Club").unwrap();
        store.remove(&gmail).unwrap();
        assert!(!store.filing(&gmail).unwrap().allowed);
        let id = fastmail.id();
        assert_eq!(store.files(), ["accounts.json", "custom-rules.json", "filing.json", "flagged-mail.json", "known-senders.json", &format!("mailbox-{id}.json"),
            "not-scam-messages.json", "not-scam-senders.json", "not-spam-senders.json", "reviewed-messages.json"]);
        assert!(store.marks(Mark::MessageNotScam).unwrap().is_empty());
        assert!(store.messages_set_aside(&gmail, Utc::now()).unwrap().is_empty());
        assert_eq!((store.flags().unwrap().len(), store.flags().unwrap().senders.len()), (0, 1), "the sender counts in every account");
        let left = overview(&store, Utc::now()).unwrap().unwrap();
        assert_eq!(left.accounts.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [id]);
        assert!(!left.read_suspicious.is_empty());

        for name in bad_sites::files() {
            write_private(&store.file(&name), b"").unwrap();
        }
        store.remove(&fastmail).unwrap();
        assert!(store.files().is_empty(), "{:?}", store.files());
        assert!(overview(&store, Utc::now()).unwrap().is_none());
    }

    #[test]
    fn old_gmail_details_are_taken_over_once() {
        let store = TempStore::new("old-cache");
        let account = Account::new(Provider::Gmail, "a@x.example");
        store.take_over_old_gmail_cache(&account).unwrap(); // nothing to take over
        let old = store.folder.join(OLD_GMAIL_CACHE);
        write_private(&old, b"old").unwrap();
        store.take_over_old_gmail_cache(&account).unwrap();
        assert_eq!(fs::read(store.gmail_cache(&account)).unwrap(), b"old");
        // Never over details the account has read since.
        write_private(&old, b"older").unwrap();
        store.take_over_old_gmail_cache(&account).unwrap();
        assert_eq!(fs::read(store.gmail_cache(&account)).unwrap(), b"old");
        assert!(!old.exists());
    }
}
