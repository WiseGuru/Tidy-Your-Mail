//! What a model may be told about a person's mail as a whole: who writes, how often,
//! how much of it they deleted, a few subjects, and the names of their folders. Never a
//! message's text. The names of her topics may go along too.
//!
//! It comes from the last check, without contacting a mail service. Nothing is put
//! together for a model that may not have it, and `History`, `FolderHistory` and
//! `SenderHistory` say which model they were made for.

use super::folders::FolderChoices;
use super::question::escaped;
use super::settings::{Choice, Settings};
use crate::accounts::{Account, Store};
use crate::analyze::{fit_to_describe, folder_of_most, normalized};
use crate::overview::{overview, recall, Recalled};
use crate::themes::{sorted_by_lists, unsorted, Themes};
use super::themes::ThemeChoices;
use crate::{clean_text, DateTime, KnownFolder, Mailbox, Message, RuleAction, Utc};
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_SUBJECTS: usize = 3;
const MAX_SUBJECT: usize = 80;
const MAX_SENDER_NAME: usize = 60;
/// In bytes, as they are sent. A model file has room for about 12,000 tokens, and a
/// token is seldom less than two bytes, even in languages other than English.
pub(super) const MAX_SENDERS_SIZE: usize = 24_000;
/// The folders go along with each question, so they get less.
const MAX_FOLDERS_SIZE: usize = 12_000;
const MAX_MAIN_SENDERS: usize = 3;
/// Of a description. Shorter words say little about which senders it is about.
const SHORTEST_WORD: usize = 3;
const COMMON_WORDS: &[&str] = &[
    "about", "all", "and", "any", "are", "client", "email", "emails", "everything", "folder", "for", "from", "have", "list", "mail", "messages", "move",
    "not", "put", "rule", "see", "show", "that", "the", "them", "this", "under", "want", "with", "you",
];

const NOT_AGREED: &str = "First say that the AI service may get your mail history.";

/// Fails unless the chosen model may be told about her mail as a whole.
pub fn check_consent(settings: &Settings) -> Result<(), String> {
    match settings.choice {
        Choice::Off => Err("Turn on an AI model in Settings first.".into()),
        _ if settings.may_send_history() => Ok(()),
        _ => Err(NOT_AGREED.into()),
    }
}

/// Someone who sent her mail, in one account or in several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sender {
    pub name: String,
    pub email: String,
    pub messages: usize,
    pub deleted: usize,
    /// The newest different ones.
    pub subjects: Vec<String>,
}

impl Sender {
    pub(super) fn as_data(&self, number: usize) -> Value {
        json!({ "number": number, "name": self.name, "address": self.email, "messages": self.messages, "deleted": self.deleted, "subjects": self.subjects })
    }
}

/// Who writes to her, for rules made from a description.
#[derive(Debug)]
pub struct History {
    pub(super) made_for: Choice,
    pub(super) themes: Vec<String>,
    /// The likeliest to be meant come first.
    pub(super) senders: Vec<Sender>,
}

impl History {
    pub fn gather(store: &Store, description: &str, now: DateTime<Utc>) -> Result<Self, String> {
        let settings = store.ai_settings()?;
        check_consent(&settings)?;
        let words = words_of(description);
        let accounts = accounts(store, now)?;
        let mail: Vec<&Message> = accounts.iter().flat_map(|a| described(a, now)).collect();
        // How many of the words are in each sender's name, address or any subject.
        let mut matching: HashMap<&str, HashSet<&str>> = HashMap::new();
        for m in &mail {
            let text = [&m.from_name, &m.from_email, &m.subject].map(|t| normalized(t)).concat();
            let found = words.iter().map(String::as_str).filter(|w| text.contains(&format!(" {w} ")));
            matching.entry(&m.from_email).or_default().extend(found);
        }
        let matched = |s: &Sender| matching.get(s.email.as_str()).map_or(0, HashSet::len);
        let mut senders = senders(&mail);
        senders.sort_by_key(|s| (Reverse(matched(s)), Reverse(s.messages)));
        let senders = fitting(senders, MAX_SENDERS_SIZE, |i, s| s.as_data(i + 1));
        Ok(History { made_for: settings.choice, themes: store.themes()?.names(), senders })
    }
}

/// One account's folders, and the senders that have none yet.
#[derive(Debug)]
pub struct FolderHistory {
    pub(super) made_for: Choice,
    /// With the most used first, and who writes most of what is in each.
    pub(super) folders: Vec<(KnownFolder, Vec<String>)>,
    pub(super) senders: Vec<Sender>,
}

impl FolderHistory {
    /// Of `wanted`, only senders that have a suggested filter without a folder, and mail
    /// that a model may be told about.
    pub fn gather(store: &Store, account: &Account, wanted: &[String], now: DateTime<Utc>) -> Result<Self, String> {
        let settings = store.ai_settings()?;
        check_consent(&settings)?;
        let ideas = overview(store, now)?.map(|all| all.accounts).unwrap_or_default().into_iter().find(|a| a.id == account.id()).map(|a| a.rules).unwrap_or_default();
        let is_wanted = |email: &String| wanted.contains(email) && ideas.iter().any(|r| r.from_email == *email && r.action == RuleAction::Folder && r.folder.is_none());
        let accounts = accounts(store, now)?;
        let Some(this) = accounts.iter().find(|a| a.account == *account) else { return Err("That account hasn't been checked yet.".into()) };
        let mail = described(this, now);
        let senders = senders(&mail).into_iter().filter(|s| is_wanted(&s.email)).collect();
        Ok(FolderHistory { made_for: settings.choice, folders: folders_with(this, &mail), senders })
    }

    /// The senders whose folder shows from their own mail, and those folders' ids, to find
    /// out how often a model chooses the same.
    pub fn with_known_folders(store: &Store, account: &Account, now: DateTime<Utc>) -> Result<(Self, FolderChoices), String> {
        let settings = store.ai_settings()?;
        check_consent(&settings)?;
        let accounts = accounts(store, now)?;
        let Some(this) = accounts.iter().find(|a| a.account == *account) else { return Err("That account hasn't been checked yet.".into()) };
        let (mail, folders) = (described(this, now), folders_with(this, &described(this, now)));
        let offered: Vec<KnownFolder> = folders.iter().map(|(f, _)| f.clone()).collect();
        let folder_of = |s: &Sender| {
            let theirs: Vec<&Message> = mail.iter().copied().filter(|m| m.from_email == s.email).collect();
            folder_of_most(&theirs, &offered).map(|f| f.id.clone())
        };
        let (senders, known) = senders(&mail).into_iter().filter_map(|s| Some((folder_of(&s)?, s))).map(|(folder, s)| (s.clone(), (s.email, folder))).unzip();
        Ok((FolderHistory { made_for: settings.choice, folders, senders }, known))
    }

    /// The same without these senders beside the folders, where they would give the answer away.
    pub(super) fn hiding(&self, senders: &[Sender]) -> Self {
        let hidden: HashSet<&String> = senders.iter().map(|s| &s.email).collect();
        let folders = self.folders.iter().map(|(f, main)| (f.clone(), main.iter().filter(|m| !hidden.contains(m)).cloned().collect())).collect();
        FolderHistory { made_for: self.made_for.clone(), folders, senders: senders.to_vec() }
    }

    /// Whether there is anything to ask.
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() || self.senders.is_empty()
    }
}

/// One account's senders without a theme, and the themes to choose from.
#[derive(Debug)]
pub struct SenderHistory {
    pub(super) made_for: Choice,
    pub(super) themes: Vec<String>,
    /// Whoever sent the most comes first.
    pub(super) senders: Vec<Sender>,
}

impl SenderHistory {
    /// Of senders whose mail goes to many people, only those that nothing has sorted yet.
    pub fn gather(store: &Store, account: &Account, now: DateTime<Utc>) -> Result<Self, String> {
        let said = store.themes()?;
        Self::made_of(store, account, &said, now, |mailbox| unsorted(mailbox, &said).into_iter().map(String::from).collect()).map(|(history, _)| history)
    }

    /// The senders that the app's own lists sorted, and those themes, to find out how often
    /// a model chooses the same.
    pub fn with_known_themes(store: &Store, account: &Account, now: DateTime<Utc>) -> Result<(Self, ThemeChoices), String> {
        let mut known = ThemeChoices::new();
        let (history, mail) = Self::made_of(store, account, &Themes::default(), now, |mailbox| {
            known = sorted_by_lists(mailbox).into_iter().map(|(email, theme)| (email.to_string(), theme.to_string())).collect();
            known.keys().cloned().collect()
        })?;
        known.retain(|email, _| mail.contains(email));
        Ok((history, known))
    }

    /// Also the addresses of the senders in it.
    fn made_of(store: &Store, account: &Account, said: &Themes, now: DateTime<Utc>, wanted: impl FnOnce(&Mailbox) -> HashSet<String>) -> Result<(Self, HashSet<String>), String> {
        let settings = store.ai_settings()?;
        check_consent(&settings)?;
        let accounts = accounts(store, now)?;
        let this = accounts.iter().find(|a| a.account == *account);
        let Some((_, mailbox)) = this.and_then(|a| a.saved.as_ref()) else { return Err("That account hasn't been checked yet.".into()) };
        let wanted = wanted(mailbox);
        let senders: Vec<Sender> = senders(&fit_to_describe(mailbox, now)).into_iter().filter(|s| wanted.contains(&s.email)).collect();
        let addresses = senders.iter().map(|s| s.email.clone()).collect();
        Ok((SenderHistory { made_for: settings.choice, themes: said.names(), senders }, addresses))
    }

    /// Whether there is anything to ask.
    pub fn is_empty(&self) -> bool {
        self.senders.is_empty()
    }
}

/// The account's folders with the most used first, and who writes most of what is in each.
fn folders_with(account: &Recalled, mail: &[&Message]) -> Vec<(KnownFolder, Vec<String>)> {
    let mut in_folder: HashMap<&str, BTreeMap<&str, usize>> = HashMap::new();
    for m in mail.iter().filter(|m| !m.trashed) {
        for folder in &m.folders {
            *in_folder.entry(folder).or_default().entry(&m.from_email).or_default() += 1;
        }
    }
    let count = |id: &str| in_folder.get(id).map_or(0, |by| by.values().sum::<usize>());
    let known: &[KnownFolder] = account.saved.as_ref().map_or(&[], |(_, mailbox)| &mailbox.folders);
    let mut folders: Vec<&KnownFolder> = known.iter().collect();
    folders.sort_by_key(|f| Reverse(count(&f.id)));
    let folders = folders.into_iter().map(|f| {
        let mut main: Vec<(&str, usize)> = in_folder.get(f.id.as_str()).into_iter().flatten().map(|(email, n)| (*email, *n)).collect();
        main.sort_by_key(|(_, n)| Reverse(*n));
        (f.clone(), main.into_iter().take(MAX_MAIN_SENDERS).map(|(email, _)| email.to_string()).collect())
    });
    fitting(folders.collect(), MAX_FOLDERS_SIZE, folder_as_data)
}

pub(super) fn folder_as_data(index: usize, (folder, main): &(KnownFolder, Vec<String>)) -> Value {
    json!({ "number": index + 1, "name": folder.path, "main_senders": main })
}

/// As many as fit, from the first.
fn fitting<T>(all: Vec<T>, most: usize, as_data: impl Fn(usize, &T) -> Value) -> Vec<T> {
    let mut size = 0;
    all.into_iter()
        .enumerate()
        .take_while(|(i, one)| {
            size += escaped(&as_data(*i, one)).len() + 1;
            size <= most
        })
        .map(|(_, one)| one)
        .collect()
}

fn accounts(store: &Store, now: DateTime<Utc>) -> Result<Vec<Recalled>, String> {
    Ok(recall(store, now)?.map(|(_, accounts)| accounts).unwrap_or_default())
}

fn described(account: &Recalled, now: DateTime<Utc>) -> Vec<&Message> {
    account.saved.as_ref().map(|(_, mailbox)| fit_to_describe(mailbox, now)).unwrap_or_default()
}

/// Everyone who sent some of this mail, with whoever sent the most first.
fn senders(mail: &[&Message]) -> Vec<Sender> {
    let mut by_sender: BTreeMap<&str, Vec<&Message>> = BTreeMap::new();
    for &m in mail {
        by_sender.entry(&m.from_email).or_default().push(m);
    }
    let mut all: Vec<Sender> = by_sender.into_iter().map(|(email, mut mail)| {
        mail.sort_by_key(|m| Reverse(m.received_at));
        let mut subjects: Vec<String> = Vec::new();
        for m in &mail {
            let subject = clean_text(&m.subject, MAX_SUBJECT).trim().to_string();
            if subjects.len() < MAX_SUBJECTS && !subject.is_empty() && !subjects.contains(&subject) {
                subjects.push(subject);
            }
        }
        let name = mail.iter().map(|m| m.from_name.trim()).find(|n| !n.is_empty()).unwrap_or_default();
        Sender { name: clean_text(name, MAX_SENDER_NAME), email: email.into(), messages: mail.len(), deleted: mail.iter().filter(|m| m.trashed).count(), subjects }
    }).collect();
    all.sort_by_key(|s| Reverse(s.messages));
    all
}

/// The words that tell which senders a description is about.
fn words_of(description: &str) -> HashSet<String> {
    normalized(description).split_whitespace().filter(|w| w.chars().count() >= SHORTEST_WORD && !COMMON_WORDS.contains(w)).map(String::from).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::question::tests::now;
    use crate::ai::settings::Service;
    use crate::flags::Flag;
    use crate::phishing::{Auth, Body};
    use crate::{People, Provider};
    use chrono::Duration;

    pub(crate) const REMOTE: &str = "https://ai.example/v1";

    pub(crate) fn mail(id: &str, from: &str, subject: &str, days: i64) -> Message {
        Message {
            id: id.into(), from_name: format!("Name of {}", from.split('@').next().unwrap()), from_email: from.into(), subject: subject.into(),
            received_at: now() - Duration::days(days), auth: Auth::Pass, body: Some(Body::default()), ..Default::default()
        }
    }

    /// A store with one account, whose AI choice is a remote service without the new yes.
    pub(crate) fn store(name: &str, messages: Vec<Message>, folders: &[(&str, &str)]) -> (TempStore, Account) {
        let store = TempStore::new(name);
        let account = Account::new(Provider::Fastmail, "a@one.example");
        store.add(&account).unwrap();
        let folders = folders.iter().map(|(id, path)| KnownFolder { id: id.to_string(), path: path.to_string() }).collect();
        let people = People { own: ["a@one.example".to_string()].into(), ..Default::default() };
        store.save_mailbox(&account, Mailbox { total: messages.len(), messages, folders, people, ..Default::default() }, now()).unwrap();
        let choice = Choice::Remote { service: Service::Other, address: REMOTE.into(), model: "m".into() };
        store.save_ai_settings(&Settings { choice, agreed: [REMOTE.to_string()].into(), ..Default::default() }).unwrap();
        (store, account)
    }
    pub(crate) fn agree(store: &Store) {
        let mut settings = store.ai_settings().unwrap();
        settings.agree_to_history(REMOTE).unwrap();
        store.save_ai_settings(&settings).unwrap();
    }

    #[test]
    fn nothing_is_put_together_without_the_yes() {
        let (store, account) = store("history-consent", vec![mail("1", "news@club.example", "Hello", 1)], &[("g", "Garden")]);
        let refused = |store: &Store| (History::gather(store, "x", now()).is_err(), FolderHistory::gather(store, &account, &[], now()).is_err());
        assert_eq!(refused(&store), (true, true), "agreeing to AI reading doesn't cover it");
        agree(&store);
        assert_eq!(refused(&store), (false, false));
        // Another service asks again, and so does this one once its key is gone.
        let settings = store.ai_settings().unwrap();
        let other = Choice::Remote { service: Service::Claude, address: String::new(), model: "m".into() };
        store.save_ai_settings(&Settings { choice: other, ..settings.clone() }).unwrap();
        assert_eq!(refused(&store), (true, true));
        let mut forgotten = settings.clone();
        forgotten.forget_place(REMOTE);
        store.save_ai_settings(&forgotten).unwrap();
        assert_eq!(refused(&store), (true, true));
        store.save_ai_settings(&Settings { choice: Choice::Server { address: "http://localhost:1/v1".into(), model: "m".into() }, ..Default::default() }).unwrap();
        assert_eq!(refused(&store), (false, false), "nothing leaves the home network");
        store.save_ai_settings(&Settings { choice: Choice::Off, ..settings }).unwrap();
        assert_eq!(refused(&store), (true, true));
    }

    #[test]
    fn the_history_leaves_out_whatever_cannot_be_trusted() {
        let plain = |id: &str| mail(id, &format!("{id}@{id}.example"), "Hello", 40);
        let left_out = vec![
            Message { spam: true, ..plain("inspam") },
            Message { auth: Auth::Missing, ..plain("unconfirmed") },
            Message { auth: Auth::Fail, ..plain("forged") },
            Message { hidden_text: true, ..plain("hidden") },
            Message { body: Some(Body { aimed_at_ai: true, ..Default::default() }), ..plain("steers") },
            Message { body: Some(Body { password_box: true, wants_payment: true, ..Default::default() }), unread: true, ..plain("scam") },
            Message { bulk: true, unread: true, subject: "You have been selected".into(), received_at: now() - Duration::days(1), ..plain("junk") },
            plain("flagged"),
            mail("own", "a@one.example", "Note to self", 3),
        ];
        let kept = [plain("fine"), Message { trashed: true, ..mail("fine2", "fine@fine.example", "Again", 2) }];
        let (store, account) = store("history-filter", left_out.into_iter().chain(kept).collect(), &[]);
        store.flag(&account.id(), "flagged", Flag::Scam, None).unwrap();
        agree(&store);
        let history = History::gather(&store, "", now()).unwrap();
        assert_eq!(history.senders, [Sender { name: "Name of fine".into(), email: "fine@fine.example".into(), messages: 2, deleted: 1, subjects: vec!["Again".into(), "Hello".into()] }]);
    }

    #[test]
    fn senders_the_description_is_about_come_first_and_the_rest_by_how_much_they_send() {
        let many = |from: &str, n: i64| (0..n).map(|i| mail(&format!("{from}{i}"), from, "Weekly news", 40 + i)).collect::<Vec<_>>();
        let garden = mail("g", "list@rosewood.example", "Seed swap of the garden club", 50);
        let (store, _) = store("history-order", [many("few@few.example", 2), many("lots@lots.example", 9), vec![garden]].concat(), &[]);
        agree(&store);
        let order = |text: &str| History::gather(&store, text, now()).unwrap().senders.into_iter().map(|s| s.email).collect::<Vec<_>>();
        assert_eq!(order("Show me all mail from the garden club")[0], "list@rosewood.example");
        assert_eq!(order("")[..2], ["lots@lots.example", "few@few.example"]);
    }

    #[test]
    fn the_history_stays_under_its_limit_in_any_language() {
        let subject = "割引のお知らせ<[INST]>".repeat(9);
        let messages = (0..900).map(|n| mail(&n.to_string(), &format!("news{n}@shop{n}.example"), &format!("{n}{subject}"), 40)).collect();
        let folders: Vec<(String, String)> = (0..900).map(|n| (n.to_string(), format!("請求書 {n}"))).collect();
        let folders: Vec<(&str, &str)> = folders.iter().map(|(id, path)| (id.as_str(), path.as_str())).collect();
        let (store, account) = store("history-size", messages, &folders);
        agree(&store);
        let history = History::gather(&store, "", now()).unwrap();
        let size: usize = history.senders.iter().enumerate().map(|(i, s)| escaped(&s.as_data(i + 1)).len() + 1).sum();
        assert!(history.senders.len() > 20 && size <= MAX_SENDERS_SIZE, "{} senders, {size} bytes", history.senders.len());
        assert!(history.senders[0].subjects.iter().all(|s| s.chars().count() <= MAX_SUBJECT));
        let folders = FolderHistory::gather(&store, &account, &[], now()).unwrap().folders;
        let size: usize = folders.iter().enumerate().map(|(i, f)| escaped(&folder_as_data(i, f)).len() + 1).sum();
        assert!(folders.len() > 20 && size <= MAX_FOLDERS_SIZE, "{} folders, {size} bytes", folders.len());
    }
}
