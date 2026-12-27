//! What the app does while it receives mail by itself: which new messages are worth a
//! notification, and what the person chose about notifications and the background.

use crate::accounts::Store;
use crate::ai::question::Importance;
use crate::overview::Overview;
use crate::ReadItem;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) const FILE: &str = "background.json";
const WHAT: &str = "choices about running in the background";
/// Older mail can turn up as new, such as when it is moved to the inbox.
const RECENT: Duration = Duration::hours(24);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    /// Closing the window leaves the app running.
    pub keeps_running: bool,
    pub notifies: bool,
    /// The person was told once that the app is still running.
    pub told: bool,
}

impl Default for Background {
    fn default() -> Self {
        Background { keeps_running: true, notifies: true, told: false }
    }
}

impl Store {
    pub fn background(&self) -> Result<Background, String> {
        self.saved(FILE, WHAT)
    }

    pub fn change_background(&self, change: impl FnOnce(&mut Background)) -> Result<(), String> {
        self.change_saved(FILE, WHAT, change)
    }
}

/// An account and a message in it.
pub type Key = (String, String);

/// The messages among `new` that a notification may name, each once: from people she knows,
/// about something urgent, or found important by the AI. This goes by the lists that the
/// rules made, so a possible scam, spam or an ad is never one, whatever the AI said.
pub fn worth_telling<'a>(all: &'a Overview, new: &HashSet<Key>, now: DateTime<Utc>) -> Vec<(Key, &'a ReadItem)> {
    let important = |item: &&ReadItem| item.ai.as_ref().is_some_and(|note| note.importance == Some(Importance::Act) && note.cautions.is_empty());
    let sure = all.read_known.iter().chain(&all.read_urgent);
    let by_ai = all.read_services.iter().chain(&all.read_check).chain(&all.read_unverified).filter(important);
    let mut seen = HashSet::new();
    sure.chain(by_ai)
        .filter(|item| item.places.iter().any(|p| p == "Inbox") && item.set_aside.is_none() && now - item.received_at < RECENT)
        .filter_map(|item| Some(((item.account.clone(), item.id.clone()?), item)))
        .filter(|(key, _)| new.contains(key) && seen.insert(key.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::reading::Note;
    use crate::overview::practice;

    #[test]
    fn only_wanted_mail_is_worth_telling() {
        let now = Utc::now();
        let template = practice(now).read_known.remove(0);
        let item = |id: &str| ReadItem { account: "a".into(), id: Some(id.into()), places: vec!["Inbox".into()], received_at: now, set_aside: None, ai: None, ..template.clone() };
        let noted = |id: &str, importance, cautions: Vec<&'static str>| ReadItem { ai: Some(Note { importance: Some(importance), cautions, ..Default::default() }), ..item(id) };
        let act = |id: &str| noted(id, Importance::Act, Vec::new());
        let all = Overview {
            read_known: vec![item("friend"), item("seen before"), ReadItem { places: vec!["Bills".into()], ..item("filed") }, ReadItem { received_at: now - Duration::days(2), ..item("old") }],
            read_urgent: vec![item("alert"), item("friend")],
            read_services: vec![item("shop"), act("bill")],
            read_check: vec![noted("later", Importance::Look, Vec::new()), noted("odd", Importance::Act, vec!["It asks for money."])],
            read_suspicious: vec![act("scam")],
            spam_rescues: vec![act("rescue")],
            likely_spam: vec![act("spam")],
            ads_by_rule: vec![act("ad")],
            new_list_mail: vec![act("list")],
            set_aside: vec![act("aside")],
            ..Default::default()
        };
        let new = ["friend", "filed", "old", "alert", "shop", "bill", "later", "odd", "scam", "rescue", "spam", "ad", "list", "aside"].map(|id| ("a".to_string(), id.to_string())).into();
        let told: Vec<String> = worth_telling(&all, &new, now).into_iter().map(|((_, id), _)| id).collect();
        assert_eq!(told, ["friend", "alert", "bill"]);
        let other_account = HashSet::from([("b".to_string(), "friend".to_string())]);
        assert!(worth_telling(&all, &other_account, now).is_empty());
    }

    #[test]
    fn both_are_on_until_the_person_says_otherwise() {
        let store = TempStore::new("background");
        assert_eq!(store.background().unwrap(), Background { keeps_running: true, notifies: true, told: false });
        store.change_background(|b| b.notifies = false).unwrap();
        assert_eq!(store.background().unwrap(), Background { keeps_running: true, notifies: false, told: false });
    }
}
