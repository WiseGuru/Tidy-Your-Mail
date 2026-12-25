//! Messages the person is done with, or wants to see again later. This is only
//! about what the app lists. What happens to the mail itself is in `filing`.

use crate::accounts::{delete, Account, Store};
use crate::filing::Move;
use crate::marks::message_key;
use chrono::{DateTime, Days, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub(crate) const FILE: &str = "reviewed-messages.json";
const WHAT: &str = "messages you cleared";

/// By `message_key`.
pub(crate) type Reviewed = BTreeMap<String, SetAside>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum SetAside {
    Done,
    /// Listed again from this moment on.
    Later { until: DateTime<Utc> },
    /// Marked as read in the mail service too.
    MarkedRead,
    /// Moved to a folder in the mail service.
    Filed { path: String, change: Move },
}

impl SetAside {
    fn holds(&self, now: DateTime<Utc>) -> bool {
        match self {
            SetAside::Later { until } => now < *until,
            SetAside::Done | SetAside::MarkedRead | SetAside::Filed { .. } => true,
        }
    }
}

/// What the window may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    Done,
    /// Until tomorrow.
    Later,
    MarkRead,
    PutBack,
}

impl Choice {
    /// `now` is in the person's own time zone, which decides when tomorrow starts.
    pub fn at<Tz: TimeZone>(self, now: DateTime<Tz>) -> Option<SetAside> {
        match self {
            Choice::Done => Some(SetAside::Done),
            Choice::Later => Some(SetAside::Later { until: tomorrow(now) }),
            Choice::MarkRead => Some(SetAside::MarkedRead),
            Choice::PutBack => None,
        }
    }

    /// What the mail service has to do for this, given what was done before.
    pub fn change(self, before: Option<&SetAside>) -> Result<Change, String> {
        match (self, before) {
            (Choice::PutBack, Some(SetAside::Filed { change, .. })) => Ok(Change::Unfile(change.clone())),
            (Choice::PutBack, Some(SetAside::MarkedRead)) => Ok(Change::SetRead(false)),
            // Another choice would lose what putting it back needs to know.
            (_, Some(SetAside::Filed { .. } | SetAside::MarkedRead)) => Err("Put this message back first.".into()),
            (Choice::MarkRead, _) => Ok(Change::SetRead(true)),
            _ => Ok(Change::Nothing),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    SetRead(bool),
    Unfile(Move),
}

fn tomorrow<Tz: TimeZone>(now: DateTime<Tz>) -> DateTime<Utc> {
    let a_day_on = now.clone() + Days::new(1);
    // Where the clocks change at midnight, that moment may not exist.
    a_day_on.with_time(NaiveTime::MIN).earliest().unwrap_or(a_day_on).with_timezone(&Utc)
}

impl Store {
    /// `None` puts the message back in the lists.
    pub fn set_aside(&self, account: &str, message: &str, state: Option<SetAside>) -> Result<(), String> {
        let key = message_key(account, message);
        self.change_saved(FILE, WHAT, |all: &mut Reviewed| {
            _ = match state {
                Some(state) => all.insert(key, state),
                None => all.remove(&key),
            }
        })
    }

    /// Everything she cleared, in every account.
    pub(crate) fn all_set_aside(&self) -> Result<Reviewed, String> {
        self.saved(FILE, WHAT)
    }

    /// Adds what was cleared on another computer. What was done here since counts for more.
    pub(crate) fn add_set_aside(&self, others: Reviewed) -> Result<(), String> {
        self.change_saved(FILE, WHAT, |all: &mut Reviewed| {
            for (key, state) in others {
                all.entry(key).or_insert(state);
            }
        })
    }

    /// What was last done with one message, whether or not it still holds.
    pub fn state(&self, account: &str, message: &str) -> Result<Option<SetAside>, String> {
        Ok(self.saved::<Reviewed>(FILE, WHAT)?.remove(&message_key(account, message)))
    }

    /// This account's messages that are set aside now, by id.
    pub(crate) fn messages_set_aside(&self, account: &Account, now: DateTime<Utc>) -> Result<HashMap<String, SetAside>, String> {
        let prefix = message_key(&account.id(), "");
        let all: Reviewed = self.saved(FILE, WHAT)?;
        Ok(all.into_iter().filter(|(_, s)| s.holds(now)).filter_map(|(key, s)| Some((key.strip_prefix(&prefix)?.to_string(), s))).collect())
    }

    /// For an account that is being disconnected. A damaged file can't be sorted by
    /// account, so all of it goes: that only brings messages back, and keeping it
    /// would stop anyone from disconnecting.
    pub(crate) fn forget_set_aside(&self, account: &Account) -> Result<(), String> {
        if self.saved::<Reviewed>(FILE, WHAT).is_err() {
            return delete(&self.file(FILE));
        }
        let prefix = message_key(&account.id(), "");
        self.change_saved(FILE, WHAT, |all: &mut Reviewed| all.retain(|key, _| !key.starts_with(&prefix)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;
    use chrono::FixedOffset;

    fn at(time: &str) -> DateTime<Utc> {
        time.parse().unwrap()
    }

    #[test]
    fn later_lasts_until_the_persons_own_midnight() {
        let evening_in_new_york: DateTime<FixedOffset> = "2026-12-24T21:30:00-05:00".parse().unwrap();
        let later = Choice::Later.at(evening_in_new_york).unwrap();
        assert_eq!(later, SetAside::Later { until: at("2026-12-25T05:00:00Z") });
        assert!(later.holds(at("2026-12-25T04:59:59Z")) && !later.holds(at("2026-12-25T05:00:00Z")));
    }

    #[test]
    fn putting_back_reverses_what_was_done_to_the_mail() {
        let moved: Move = serde_json::from_str(r#"{"from":["in"],"to":"b"}"#).unwrap();
        let filed = SetAside::Filed { path: "Bills".into(), change: moved.clone() };
        assert_eq!(Choice::PutBack.change(Some(&filed)), Ok(Change::Unfile(moved)));
        assert_eq!(Choice::PutBack.change(Some(&SetAside::MarkedRead)), Ok(Change::SetRead(false)));
        assert_eq!(Choice::MarkRead.change(None), Ok(Change::SetRead(true)));
        for before in [None, Some(&SetAside::Done)] {
            for choice in [Choice::Done, Choice::Later, Choice::PutBack] {
                assert_eq!(choice.change(before), Ok(Change::Nothing), "{choice:?}");
            }
        }
        assert!(Choice::Done.change(Some(&filed)).is_err() && Choice::Later.change(Some(&SetAside::MarkedRead)).is_err());
        let saved = serde_json::to_string(&filed).unwrap();
        assert_eq!(serde_json::from_str::<SetAside>(&saved).unwrap(), filed);
    }

    #[test]
    fn a_choice_belongs_to_one_account_and_can_be_taken_back() {
        let store = TempStore::new("review");
        let now = at("2026-12-24T12:00:00Z");
        let [a, b] = ["a@x.example", "b@x.example"].map(|address| Account::new(Provider::Gmail, address));
        store.set_aside(&a.id(), "M1", Choice::Done.at(now)).unwrap();
        store.set_aside(&b.id(), "M1", Choice::Later.at(now)).unwrap();
        assert_eq!(store.messages_set_aside(&a, now).unwrap(), HashMap::from([("M1".into(), SetAside::Done)]));

        store.set_aside(&a.id(), "M1", Choice::PutBack.at(now)).unwrap();
        assert!(store.messages_set_aside(&a, now).unwrap().is_empty());
        assert_eq!(store.messages_set_aside(&b, now).unwrap().len(), 1);
        store.forget_set_aside(&b).unwrap();
        assert!(store.messages_set_aside(&b, now).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let store = TempStore::new("damaged-review");
        let account = Account::new(Provider::Gmail, "a@x.example");
        let file = store.file(FILE);
        store.set_aside(&account.id(), "M1", Some(SetAside::Done)).unwrap();
        std::fs::write(&file, "{").unwrap();
        assert!(store.messages_set_aside(&account, Utc::now()).unwrap_err().contains("damaged"));
        assert!(store.set_aside(&account.id(), "M2", Some(SetAside::Done)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
        store.forget_set_aside(&account).unwrap();
        assert!(!file.exists(), "it doesn't stop her from disconnecting");
    }
}
