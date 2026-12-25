//! What the models of Fireworks and Claude cost. Neither service says so in its own
//! list of models, so the prices come from models.dev, a public list. All of it is
//! downloaded, so models.dev doesn't learn which model is used.
//!
//! The list is other people's work. A price is only ever shown: it picks no model.

use super::client::Usage;
use super::settings::{Choice, CLAUDE_PLACE, FIREWORKS_PLACE};
use crate::accounts::Store;
use crate::download::download;
use crate::{clean_text, write_private, MAX_NAME};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;

/// MIT license: https://github.com/sst/models.dev
const ADDRESS: &str = "https://models.dev/api.json";
/// Not "ai-…": those files go when AI reading is turned off.
pub(crate) const FILE: &str = "prices.json";
/// By then a price may have changed.
const OLD: TimeDelta = TimeDelta::days(7);
/// After a failure.
const WAIT: TimeDelta = TimeDelta::hours(12);
/// Dollars for a million tokens. Anything above is a mistake in the list.
const MAX_PRICE: f64 = 1_000.0;
/// The part of a typical price list that is ours, in its words.
const PROVIDERS: [(&str, &str); 2] = [(FIREWORKS_PLACE, "fireworks-ai"), (CLAUDE_PLACE, "anthropic")];

/// In dollars for a million tokens. Some models cost more for a very long message,
/// such as Claude Haiku 5.5 above 100,000 tokens. That is left out, because
/// `MAX_TEXT` keeps every message far shorter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub cached: f64,
    pub output: f64,
}

impl Price {
    /// In dollars.
    pub fn of(&self, usage: Usage) -> f64 {
        let fresh = usage.input.saturating_sub(usage.cached);
        (fresh as f64 * self.input + usage.cached as f64 * self.cached + usage.output as f64 * self.output) / 1e6
    }

    /// None unless the whole price makes sense. A price of nothing counts as unknown.
    fn read(cost: &Value) -> Option<Self> {
        let price = |name: &str| cost[name].as_f64().filter(|p| (0.0..=MAX_PRICE).contains(p));
        let (input, output) = (price("input")?, price("output")?);
        let cached = if cost["cache_read"].is_null() { input } else { price("cache_read")? };
        (input > 0.0 && output > 0.0).then_some(Price { input, cached, output })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Priced {
    pub name: String,
    pub price: Price,
}

/// By `Choice::place`, then by the service's own name for the model.
type Places = BTreeMap<String, BTreeMap<String, Priced>>;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prices {
    pub fetched_at: Option<DateTime<Utc>>,
    tried_at: Option<DateTime<Utc>>,
    places: Places,
}

impl Prices {
    pub fn find(&self, place: Option<&str>, model: &str) -> Option<&Priced> {
        self.places.get(place?)?.get(model)
    }

    /// Whether the list has the prices of this service at all.
    pub fn cover(choice: &Choice) -> bool {
        matches!(choice, Choice::Remote { .. }) && PROVIDERS.iter().any(|(place, _)| choice.place() == Some(place))
    }

    fn are_due(&self, now: DateTime<Utc>) -> bool {
        // A time in the future comes from a clock that was wrong.
        let within = |time: Option<DateTime<Utc>>, limit| time.is_some_and(|t| t <= now && now - t < limit);
        !within(self.fetched_at, OLD) && !within(self.tried_at, WAIT)
    }
}

/// Leaves out a model whose entry doesn't make sense, and refuses a list without
/// any price for one of the services.
fn read(bytes: &[u8]) -> Result<Places, String> {
    #[derive(Deserialize)]
    struct Provider {
        models: BTreeMap<String, Value>,
    }
    let broken = || "The list of prices isn't complete.".to_string();
    let mut all: BTreeMap<String, Value> = serde_json::from_slice(bytes).map_err(|_| broken())?;
    let mut places = Places::new();
    for (place, provider) in PROVIDERS {
        let provider: Provider = all.remove(provider).and_then(|p| serde_json::from_value(p).ok()).ok_or_else(broken)?;
        let models: BTreeMap<_, _> = provider.models.into_iter().filter_map(|(id, model)| {
            let price = Price::read(&model["cost"])?;
            let name = clean_text(model["name"].as_str()?, MAX_NAME);
            let is_plain = !name.is_empty() && clean_text(&id, MAX_NAME) == id;
            is_plain.then_some((id, Priced { name, price }))
        }).collect();
        if models.is_empty() {
            return Err(broken());
        }
        places.insert(place.into(), models);
    }
    Ok(places)
}

impl Store {
    /// The prices from the last download. A damaged file counts as none.
    pub fn prices(&self) -> Prices {
        fs::read(self.file(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Downloads the prices. If that fails, the saved ones stay, and the reason comes with them.
    pub fn fetch_prices(&self, now: DateTime<Utc>) -> (Prices, Option<String>) {
        self.fetch_prices_from(|| download(ADDRESS), now)
    }

    fn fetch_prices_from(&self, download: impl Fn() -> Result<Vec<u8>, String>, now: DateTime<Utc>) -> (Prices, Option<String>) {
        let (prices, problem) = match download().and_then(|bytes| read(&bytes)) {
            Ok(places) => (Prices { fetched_at: Some(now), tried_at: Some(now), places }, None),
            Err(why) => (Prices { tried_at: Some(now), ..self.prices() }, Some(why)),
        };
        let saved = serde_json::to_vec(&prices).map_err(|e| e.to_string()).and_then(|bytes| write_private(&self.file(FILE), &bytes).map_err(|e| e.to_string()));
        let problem = problem.or(saved.err().map(|e| format!("The prices couldn't be saved: {e}")));
        (prices, problem)
    }

    /// Before a model is used: downloads the prices if they are missing or old.
    /// A failure is no reason not to read mail. Usage then says that no price is known.
    pub fn refresh_prices(&self, choice: &Choice, now: DateTime<Utc>) {
        self.refresh_prices_from(|| download(ADDRESS), choice, now);
    }

    fn refresh_prices_from(&self, download: impl Fn() -> Result<Vec<u8>, String>, choice: &Choice, now: DateTime<Utc>) {
        if Prices::cover(choice) && self.prices().are_due(now) {
            self.fetch_prices_from(download, now);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::question::tests::now;
    use crate::ai::settings::Service;
    use serde_json::json;
    use std::cell::Cell;

    pub(crate) const GLM: &str = "accounts/fireworks/models/glm-5p3-flash";

    pub(crate) fn fireworks(model: &str) -> Choice {
        Choice::Remote { service: Service::Fireworks, address: String::new(), model: model.into() }
    }

    /// A list in the form of models.dev, with these costs for models at Fireworks.
    fn list(costs: &[(&str, Value)]) -> Vec<u8> {
        let models: serde_json::Map<_, _> = costs.iter().map(|(id, cost)| (id.to_string(), json!({ "name": format!("Name of {id}"), "cost": cost }))).collect();
        let claude = json!({ "claude-haiku-5-5": { "name": "Claude Haiku 5.5", "cost": { "input": 0.1, "output": 0.5, "cache_read": 0.01, "cache_write": 0.125 } } });
        json!({ "someone-else": { "models": 7 }, "fireworks-ai": { "models": models }, "anthropic": { "models": claude } }).to_string().into_bytes()
    }

    /// Saves prices for GLM 5.3 Flash and Claude Haiku 5.5, with this one for GLM's input.
    pub(crate) fn save_prices(store: &Store, input: f64) {
        let list = list(&[(GLM, json!({ "input": input, "output": 0.5, "cache_read": 0.03 }))]);
        assert_eq!(store.fetch_prices_from(|| Ok(list.clone()), now()).1, None);
    }

    #[test]
    fn counts_kept_input_at_its_own_price() {
        let price = Price { input: 2.0, cached: 0.5, output: 10.0 };
        // 600,000 at $2, 400,000 at $0.50 and 100,000 at $10.
        assert_eq!(price.of(Usage { input: 1_000_000, cached: 400_000, output: 100_000 }), 2.4);
    }

    #[test]
    fn keeps_only_prices_that_make_sense() {
        let places = read(&list(&[
            ("good", json!({ "input": 1, "output": 2, "cache_read": 0.5 })),
            ("no-cache-price", json!({ "input": 1, "output": 2 })),
            ("free", json!({ "input": 0, "output": 0 })),
            ("negative", json!({ "input": -1, "output": 2 })),
            ("huge", json!({ "input": 1, "output": 1e9 })),
            ("text", json!({ "input": "1", "output": 2 })),
            ("bad-cache-price", json!({ "input": 1, "output": 2, "cache_read": -3 })),
            ("none", Value::Null),
            ("hid\u{202e}den", json!({ "input": 1, "output": 2 })),
        ])).unwrap();
        let fireworks = &places[FIREWORKS_PLACE];
        assert_eq!(fireworks.keys().collect::<Vec<_>>(), ["good", "no-cache-price"]);
        assert_eq!(fireworks["no-cache-price"].price, Price { input: 1.0, cached: 1.0, output: 2.0 });
        assert_eq!(places[CLAUDE_PLACE]["claude-haiku-5-5"].name, "Claude Haiku 5.5");
        for broken in [&b"<html>"[..], b"{}", b"[]", &list(&[])] {
            assert!(read(broken).is_err());
        }
    }

    #[test]
    #[ignore = "downloads the list of prices"]
    fn the_real_list_has_the_models_the_app_fills_in() {
        let places = read(&download(ADDRESS).unwrap()).unwrap();
        assert!(places[FIREWORKS_PLACE].contains_key(GLM) && places[CLAUDE_PLACE].contains_key("claude-haiku-5-5"));
    }

    #[test]
    fn a_failed_download_keeps_the_old_prices() {
        let store = TempStore::new("prices-failed");
        save_prices(&store, 0.15);
        let (prices, problem) = store.fetch_prices_from(|| Err("No internet.".into()), now() + TimeDelta::days(30));
        assert_eq!(problem.as_deref(), Some("No internet."));
        assert_eq!((prices.fetched_at, prices.find(Some(FIREWORKS_PLACE), GLM).unwrap().price.input), (Some(now()), 0.15));
        assert_eq!(store.prices(), prices);
    }

    #[test]
    fn prices_are_downloaded_before_use_only_if_they_are_old() {
        let store = TempStore::new("prices-old");
        let asked = Cell::new(0);
        let refresh = |choice: &Choice, days: i64, hours: i64, works: bool| {
            asked.set(0);
            let list = list(&[(GLM, json!({ "input": 1, "output": 2 }))]);
            store.refresh_prices_from(|| { asked.set(asked.get() + 1); if works { Ok(list.clone()) } else { Err("No internet.".into()) } }, choice, now() + TimeDelta::days(days) + TimeDelta::hours(hours));
            asked.get()
        };
        let server = Choice::Server { address: "localhost".into(), model: GLM.into() };
        let other = Choice::Remote { service: Service::Other, address: "https://ai.example/v1/".into(), model: GLM.into() };
        for never in [Choice::Off, server, other] {
            assert_eq!(refresh(&never, 0, 0, true), 0);
        }
        let choice = fireworks(GLM);
        assert_eq!((refresh(&choice, 0, 0, false), refresh(&choice, 0, 11, true), refresh(&choice, 0, 12, true)), (1, 0, 1), "waits after a failure");
        assert_eq!((refresh(&choice, 7, 11, true), refresh(&choice, 7, 12, true)), (0, 1));
        assert_eq!(refresh(&choice, 0, 0, true), 1, "the clock was wrong");
    }
}
