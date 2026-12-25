//! How much AI reading was used, by day and model, and what that cost. Holds
//! nothing about the mail. It outlives AI reading being turned off, so that the
//! month's total stays right.
//!
//! The cost is an estimate from public prices. The service's bill is what counts.

use super::client::Usage;
use super::settings::Choice;
use crate::accounts::Store;
use crate::write_private;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::ops::AddAssign;

/// Not "ai-…": those files go when AI reading is turned off.
pub(crate) const FILE: &str = "usage.json";
const KEEP_DAYS: u64 = 400;

/// What a model was asked, before it is known what that cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub messages: u64,
    /// A message can take up to three.
    pub requests: u64,
    pub tokens: Usage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Total {
    pub messages: u64,
    pub requests: u64,
    pub input: u64,
    /// The part of `input` at a lower price.
    pub cached: u64,
    pub output: u64,
    /// None if nothing in it has a known price.
    pub dollars: Option<f64>,
    /// Requests to a remote service at a price the app doesn't know.
    pub unpriced: u64,
}

impl AddAssign for Total {
    fn add_assign(&mut self, other: Self) {
        self.messages += other.messages;
        self.requests += other.requests;
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
        self.dollars = match (self.dollars, other.dollars) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        self.unpriced += other.unpriced;
    }
}

impl Total {
    pub fn tokens(&self) -> Usage {
        Usage { input: self.input, cached: self.cached, output: self.output }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// On this computer's calendar.
    day: NaiveDate,
    /// `Choice::place`.
    place: Option<String>,
    model: String,
    total: Total,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// When it started, which tells runs apart.
    pub at: DateTime<Utc>,
    pub total: Total,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    entries: Vec<Entry>,
    last_run: Option<Run>,
}

/// What one model was used for in a month.
#[derive(Debug, PartialEq, Serialize)]
pub struct ModelTotal {
    pub place: Option<String>,
    pub model: String,
    pub total: Total,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Summary {
    pub last_run: Option<Run>,
    pub today: Total,
    pub month: Total,
    /// This month, the most used first.
    pub models: Vec<ModelTotal>,
}

impl History {
    fn add(&mut self, day: NaiveDate, choice: &Choice, run: Option<DateTime<Utc>>, total: Total) {
        let (place, model) = (choice.place().map(str::to_string), choice.model());
        match self.entries.iter_mut().find(|e| e.day == day && e.place == place && e.model == model) {
            Some(entry) => entry.total += total,
            None => self.entries.push(Entry { day, place, model, total }),
        }
        self.entries.retain(|e| day <= e.day + Days::new(KEEP_DAYS));
        match (&mut self.last_run, run) {
            (_, None) => {}
            (Some(last), Some(at)) if last.at == at => last.total += total,
            (last, Some(at)) => *last = Some(Run { at, total }),
        }
    }

    /// Everything this model was used for.
    pub fn of_model(&self, place: Option<&str>, model: &str) -> Total {
        sum(self.entries.iter().filter(|e| e.place.as_deref() == place && e.model == model))
    }

    /// None if no model was ever used.
    fn summary(&self, today: NaiveDate) -> Option<Summary> {
        if self.entries.is_empty() {
            return None;
        }
        let month = || self.entries.iter().filter(|e| (e.day.year(), e.day.month()) == (today.year(), today.month()));
        let mut models: Vec<ModelTotal> = Vec::new();
        for Entry { place, model, total, .. } in month() {
            match models.iter_mut().find(|m| m.place == *place && m.model == *model) {
                Some(known) => known.total += *total,
                None => models.push(ModelTotal { place: place.clone(), model: model.clone(), total: *total }),
            }
        }
        models.sort_by_key(|m| std::cmp::Reverse(m.total.messages));
        Some(Summary { last_run: self.last_run, today: sum(self.entries.iter().filter(|e| e.day == today)), month: sum(month()), models })
    }
}

fn sum<'a>(entries: impl Iterator<Item = &'a Entry>) -> Total {
    entries.fold(Total::default(), |mut all, e| {
        all += e.total;
        all
    })
}

fn day(time: DateTime<Utc>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

impl Store {
    /// A damaged file counts as empty: only an estimate is lost.
    pub fn ai_usage(&self) -> History {
        fs::read(self.file(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn ai_usage_summary(&self, now: DateTime<Utc>) -> Option<Summary> {
        self.ai_usage().summary(day(now))
    }

    /// Adds what a model was asked at `now`, at today's price, so that a later
    /// one doesn't change the past. `run` is when the run it belongs to started.
    pub(super) fn add_ai_usage(&self, choice: &Choice, tally: Tally, run: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Result<(), String> {
        if tally == Tally::default() {
            return Ok(());
        }
        let price = self.prices().find(choice.place(), &choice.model()).map(|p| p.price);
        let Tally { messages, requests, tokens } = tally;
        let is_paid = matches!(choice, Choice::Remote { .. });
        let total = Total {
            messages, requests, input: tokens.input, cached: tokens.cached, output: tokens.output,
            dollars: price.map(|p| p.of(tokens)),
            unpriced: if is_paid && price.is_none() { requests } else { 0 },
        };
        let mut history = self.ai_usage();
        history.add(day(now), choice, run, total);
        let bytes = serde_json::to_vec(&history).map_err(|e| e.to_string())?;
        write_private(&self.file(FILE), &bytes).map_err(|e| format!("Couldn't save how much the AI was used: {e}"))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::prices::tests::{fireworks, save_prices, GLM};
    use crate::ai::question::tests::now;
    use crate::ai::settings::Settings;
    use crate::accounts::Account;
    use crate::Provider;
    use chrono::TimeDelta;

    /// A million tokens in and none out, so that the cost is the price of input.
    pub(crate) fn million(messages: u64) -> Tally {
        Tally { messages, requests: messages, tokens: Usage { input: 1_000_000, cached: 0, output: 0 } }
    }
    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn days_and_months_add_up() {
        let mut history = History::default();
        let total = |messages, dollars| Total { messages, dollars: Some(dollars), ..Default::default() };
        for (day, messages) in [("2026-11-30", 1), ("2026-12-01", 2), ("2026-12-25", 4), ("2026-12-25", 8), ("2025-12-25", 16)] {
            history.add(date(day), &fireworks(GLM), None, total(messages, messages as f64));
        }
        history.add(date("2026-12-25"), &fireworks("other"), None, total(32, 32.0));
        let summary = history.summary(date("2026-12-25")).unwrap();
        assert_eq!((summary.today, summary.month), (total(44, 44.0), total(46, 46.0)));
        assert_eq!(summary.models.iter().map(|m| (m.model.as_str(), m.total.messages)).collect::<Vec<_>>(), [("other", 32), (GLM, 14)]);
        assert_eq!(history.summary(date("2027-01-01")).unwrap().month, Total::default());
        assert_eq!(History::default().summary(date("2026-12-25")), None);

        history.add(date("2028-03-01"), &fireworks(GLM), None, total(1, 1.0));
        assert_eq!(history.entries.len(), 1, "old days are dropped");
    }

    #[test]
    fn one_run_can_take_several_steps_and_a_practice_message_is_none() {
        let store = TempStore::new("usage-run");
        let (first, second) = (now(), now() + TimeDelta::minutes(5));
        let add = |messages, run| store.add_ai_usage(&fireworks(GLM), million(messages), run, now()).unwrap();
        add(1, Some(first));
        add(2, Some(first));
        assert_eq!(store.ai_usage().last_run.unwrap().total.messages, 3);
        add(4, Some(second));
        add(0, None);
        let summary = store.ai_usage_summary(now()).unwrap();
        assert_eq!(summary.last_run.map(|r| (r.at, r.total.messages)), Some((second, 4)));
        assert_eq!((summary.today.messages, summary.today.requests, summary.today.input), (7, 7, 4_000_000));
    }

    #[test]
    fn a_new_price_doesnt_change_the_past_and_an_unknown_one_isnt_nothing() {
        let store = TempStore::new("usage-price");
        let add = |choice: &Choice| store.add_ai_usage(choice, million(1), None, now()).unwrap();
        let of = |choice: &Choice| {
            let total = store.ai_usage().of_model(choice.place(), &choice.model());
            (total.dollars, total.unpriced)
        };
        let choice = fireworks(GLM);
        add(&choice);
        assert_eq!(of(&choice), (None, 1));
        save_prices(&store, 2.0);
        add(&choice);
        save_prices(&store, 3.0);
        assert_eq!(of(&choice), (Some(2.0), 1));
        add(&choice);
        assert_eq!(of(&choice), (Some(5.0), 1));

        let own = Choice::Server { address: "http://localhost:11434/v1/".into(), model: GLM.into() };
        add(&own);
        assert_eq!(of(&own), (None, 0), "nobody charges for it");
    }

    #[test]
    fn usage_stays_when_ai_is_turned_off_and_goes_with_the_last_account() {
        let store = TempStore::new("usage-kept");
        let accounts = ["a@x.example", "b@x.example"].map(|a| Account::new(Provider::Gmail, a));
        accounts.iter().for_each(|a| store.add(a).unwrap());
        save_prices(&store, 1.0);
        store.add_ai_usage(&fireworks(GLM), million(1), None, now()).unwrap();
        store.save_ai_settings(&Settings::default()).unwrap();
        store.remove(&accounts[0]).unwrap();
        assert!(store.ai_usage_summary(now()).is_some());
        store.remove(&accounts[1]).unwrap();
        assert!(!store.file(FILE).exists() && !store.file(crate::ai::prices::FILE).exists());
    }
}
