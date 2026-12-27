//! What the person flagged messages as: a scam, spam, or something in their own
//! words. A flag also covers later mail from the sender where that is safe, which
//! the caller decides. That a message is real is a mark, in `marks`.
//!
//! A flag counts for more than an earlier mark and leaves it in place, so taking the
//! flag back restores what was there.

use crate::accounts::{delete, Account, Store};
use crate::marks::message_key;
use crate::phishing::worth_remembering;
use crate::{clean_address, clean_text};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const FILE: &str = "flagged-mail.json";
const WHAT: &str = "messages you flagged";
const MAX_NOTE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum Flag {
    Scam,
    Spam,
    /// Shown and told to the AI. The fixed rules can't tell what it means, so they ignore it.
    Other { note: String },
}

impl Flag {
    /// None for a note with nothing in it.
    fn cleaned(self) -> Option<Self> {
        match self {
            Flag::Other { note } => Some(clean_text(&note, MAX_NOTE)).filter(|n| !n.is_empty()).map(|note| Flag::Other { note }),
            same => Some(same),
        }
    }
    pub(crate) fn is_unwanted(&self) -> bool {
        matches!(self, Flag::Scam | Flag::Spam)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Flagged {
    flag: Flag,
    /// The address it covers too, if any.
    sender: Option<String>,
    /// For a scam, the sites it led to that are remembered.
    #[serde(default)]
    sites: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Flags {
    /// By `message_key`.
    messages: BTreeMap<String, Flagged>,
    /// By address.
    pub(crate) senders: BTreeMap<String, Flag>,
    /// Where flagged scams led, as registered domains. Like senders, they count in
    /// every account and outlive the message.
    #[serde(default)]
    pub(crate) sites: BTreeSet<String>,
}

impl Flags {
    pub(crate) fn len(&self) -> usize {
        self.messages.len()
    }

    /// The flags on one account's messages, by message id.
    pub(crate) fn on_messages(&self, account: &Account) -> HashMap<String, Flag> {
        let prefix = message_key(&account.id(), "");
        self.messages.iter().filter_map(|(key, f)| Some((key.strip_prefix(&prefix)?.to_string(), f.flag.clone()))).collect()
    }

    /// Drops whatever isn't in the form the app itself writes.
    pub(crate) fn checked(self, names_a_message: impl Fn(&String) -> bool) -> Self {
        let is_address = |email: &String| !email.is_empty() && clean_address(email) == *email;
        let messages = self.messages.into_iter().filter(|(key, _)| names_a_message(key));
        let senders = self.senders.into_iter().filter(|(email, _)| is_address(email));
        Flags {
            messages: messages.filter_map(|(key, f)| Some((key, {
                let sites = f.sites.into_iter().filter(|s| worth_remembering(s)).collect();
                Flagged { flag: f.flag.cleaned()?, sender: f.sender.filter(is_address), sites }
            }))).collect(),
            senders: senders.filter_map(|(email, flag)| Some((email, flag.cleaned()?))).collect(),
            sites: self.sites.into_iter().filter(|s| worth_remembering(s)).collect(),
        }
    }

    /// Whether there was one. The sender's goes too, unless they were flagged as something
    /// else since, and so do its sites, unless another flagged scam led there.
    fn remove(&mut self, key: &str) -> bool {
        let Some(Flagged { flag, sender, sites }) = self.messages.remove(key) else { return false };
        if let Some(email) = sender.filter(|email| self.senders.get(email) == Some(&flag)) {
            self.senders.remove(&email);
        }
        for site in sites {
            if !self.messages.values().any(|other| other.sites.contains(&site)) {
                self.sites.remove(&site);
            }
        }
        true
    }
}

impl Store {
    pub(crate) fn flags(&self) -> Result<Flags, String> {
        self.saved(FILE, WHAT)
    }

    /// `sender` is given only if the flag may cover their later mail.
    pub fn flag(&self, account: &str, message: &str, flag: Flag, sender: Option<&str>) -> Result<(), String> {
        self.save_flag(account, message, flag, sender, &[])
    }

    /// `sites` are those of `ReadItem::scam_sites`.
    pub fn flag_scam(&self, account: &str, message: &str, sender: Option<&str>, sites: &[String]) -> Result<(), String> {
        self.save_flag(account, message, Flag::Scam, sender, sites)
    }

    fn save_flag(&self, account: &str, message: &str, flag: Flag, sender: Option<&str>, sites: &[String]) -> Result<(), String> {
        let flag = flag.cleaned().ok_or("Type a few words first.")?;
        let key = message_key(account, message);
        self.change_flags(|all| {
            all.remove(&key);
            if let Some(email) = sender {
                all.senders.insert(email.to_string(), flag.clone());
            }
            all.sites.extend(sites.iter().cloned());
            all.messages.insert(key, Flagged { flag, sender: sender.map(str::to_string), sites: sites.to_vec() });
        })
    }

    /// Whether the message had a flag.
    pub fn unflag(&self, account: &str, message: &str) -> Result<bool, String> {
        let mut had_one = false;
        self.change_flags(|all| had_one = all.remove(&message_key(account, message)))?;
        Ok(had_one)
    }

    /// For when she says something better about the message, and about `sender` if given.
    pub fn forget_flags_on(&self, account: &str, message: &str, sender: Option<&str>) -> Result<(), String> {
        self.change_flags(|all| {
            all.remove(&message_key(account, message));
            if let Some(email) = sender {
                all.senders.remove(email);
            }
        })
    }

    pub fn unflag_sender(&self, email: &str) -> Result<(), String> {
        self.change_flags(|all| _ = all.senders.remove(email))
    }

    /// For a site that turned out to be innocent.
    pub fn unflag_site(&self, site: &str) -> Result<(), String> {
        self.change_flags(|all| _ = all.sites.remove(site))
    }

    /// Adds what was flagged on another computer. What was flagged here counts for more.
    pub(crate) fn add_flags(&self, others: Flags) -> Result<(), String> {
        self.change_flags(|all| {
            for (key, flagged) in others.messages {
                all.messages.entry(key).or_insert(flagged);
            }
            for (email, flag) in others.senders {
                all.senders.entry(email).or_insert(flag);
            }
            all.sites.extend(others.sites);
        })
    }

    /// For an account that is being disconnected. A damaged file can't be sorted by
    /// account, so all of it goes: keeping it would stop anyone from disconnecting.
    pub(crate) fn forget_flags(&self, account: &Account) -> Result<(), String> {
        if self.flags().is_err() {
            return delete(&self.file(FILE));
        }
        let prefix = message_key(&account.id(), "");
        self.change_flags(|all| all.messages.retain(|key, _| !key.starts_with(&prefix)))
    }

    fn change_flags(&self, change: impl FnOnce(&mut Flags)) -> Result<(), String> {
        self.change_saved(FILE, WHAT, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;

    const SHOP: &str = "shop@x.example";

    fn note(text: &str) -> Flag {
        Flag::Other { note: text.into() }
    }

    #[test]
    fn a_flag_replaces_the_last_one_and_can_be_taken_back() {
        let store = TempStore::new("flags");
        let [a, b] = ["a@x.example", "b@x.example"].map(|address| Account::new(Provider::Gmail, address));
        store.flag(&a.id(), "M1", Flag::Scam, Some(SHOP)).unwrap();
        store.flag(&b.id(), "M1", Flag::Spam, None).unwrap();
        assert_eq!(store.flags().unwrap().senders, [(SHOP.to_string(), Flag::Scam)].into());

        store.flag(&a.id(), "M1", Flag::Spam, None).unwrap();
        let all = store.flags().unwrap();
        assert!(all.senders.is_empty(), "this one covers only the message");
        assert_eq!(all.on_messages(&a), [("M1".to_string(), Flag::Spam)].into());

        assert!(store.unflag(&a.id(), "M1").unwrap() && !store.unflag(&a.id(), "M1").unwrap());
        assert_eq!(store.flags().unwrap().on_messages(&b).len(), 1, "same id, other account");
        store.forget_flags(&b).unwrap();
        assert_eq!(store.flags().unwrap(), Flags::default());
    }

    #[test]
    fn taking_a_flag_back_leaves_what_was_said_about_the_sender_since() {
        let store = TempStore::new("flags-since");
        store.flag("a", "M1", Flag::Scam, Some(SHOP)).unwrap();
        store.flag("a", "M2", Flag::Spam, Some(SHOP)).unwrap();
        store.unflag("a", "M1").unwrap();
        assert_eq!(store.flags().unwrap().senders[SHOP], Flag::Spam);
        store.unflag_sender(SHOP).unwrap();
        assert!(store.flags().unwrap().senders.is_empty() && store.flags().unwrap().len() == 1);
    }

    #[test]
    fn a_site_is_remembered_as_long_as_one_flagged_scam_led_there() {
        let store = TempStore::new("flags-sites");
        let sites = || store.flags().unwrap().sites.into_iter().collect::<Vec<_>>();
        store.flag_scam("a", "M1", None, &["trick.example".into(), "other.example".into()]).unwrap();
        store.flag_scam("a", "M2", None, &["trick.example".into()]).unwrap();
        store.unflag("a", "M1").unwrap();
        assert_eq!(sites(), ["trick.example"]);
        store.flag("a", "M2", Flag::Spam, None).unwrap();
        assert!(sites().is_empty(), "it isn't a scam after all");

        store.flag_scam("a", "M1", None, &["trick.example".into()]).unwrap();
        store.unflag_site("trick.example").unwrap();
        assert!(sites().is_empty() && store.flags().unwrap().len() == 2, "both messages stay flagged");
    }

    #[test]
    fn a_note_is_one_short_line_with_words_in_it() {
        let store = TempStore::new("flags-note");
        store.flag("a", "M1", note(&format!(" My\nland\u{202e}lord {}", "x".repeat(500))), Some(SHOP)).unwrap();
        let Flag::Other { note: saved } = store.flags().unwrap().senders[SHOP].clone() else { panic!("a note") };
        assert!(saved.starts_with("My landlord x") && saved.chars().count() == MAX_NOTE);
        assert!(store.flag("a", "M2", note(" \n\u{200b}"), None).is_err());
        assert_eq!(store.flags().unwrap().len(), 1);
    }

    #[test]
    fn a_damaged_file_is_reported_and_does_not_stop_disconnecting() {
        let store = TempStore::new("flags-damaged");
        let account = Account::new(Provider::Gmail, "a@x.example");
        store.flag(&account.id(), "M1", Flag::Scam, None).unwrap();
        std::fs::write(store.file(FILE), "{").unwrap();
        assert!(store.flags().unwrap_err().contains("damaged") && store.flag("a", "M1", Flag::Scam, None).is_err());
        assert_eq!(std::fs::read_to_string(store.file(FILE)).unwrap(), "{");
        store.forget_flags(&account).unwrap();
        assert!(!store.file(FILE).exists());
    }
}
