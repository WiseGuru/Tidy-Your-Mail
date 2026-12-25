//! The models a service offers, as the person chooses from them: with a name they
//! can read, what reading mail would cost, and which ones did well when tested.

use super::client::{Found, Usage};
use super::prices::Prices;
use super::settings::{Choice, CLAUDE_PLACE, FIREWORKS_PLACE};
use super::usage::History;
use serde::Serialize;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    Recommended,
    DidWell,
}

/// From the results in docs/AI_BENCHMARK.md. A model that was tested and missed
/// tasks or raised many false alarms has no mark.
const MARKS: [(&str, &str, Mark); 5] = [
    (FIREWORKS_PLACE, "accounts/fireworks/models/glm-5p3-flash", Mark::Recommended),
    (FIREWORKS_PLACE, "accounts/fireworks/models/deepseek-v4p1-flash-1214", Mark::DidWell),
    (CLAUDE_PLACE, "claude-haiku-5-5", Mark::DidWell),
    (CLAUDE_PLACE, "claude-sonnet-5-6", Mark::DidWell),
    (CLAUDE_PLACE, "claude-opus-5-6", Mark::DidWell),
];

/// The tokens of an average message, worked out in docs/AI_BENCHMARK.md.
const TYPICAL: Usage = Usage { input: 3_070, cached: 1_090, output: 80 };
/// Claude counts more tokens in the same text, and the app doesn't use its cache.
const TYPICAL_FOR_CLAUDE: Usage = Usage { input: 4_500, cached: 0, output: 200 };
/// From here on, the person's own average says more.
const ENOUGH_MESSAGES: u64 = 50;

#[derive(Debug, PartialEq, Serialize)]
pub struct Offer {
    /// The service's own name for it.
    pub id: String,
    pub name: String,
    pub mark: Option<Mark>,
    /// About what 1,000 messages cost. None if the price isn't known.
    pub dollars: Option<f64>,
}

/// The recommended ones first, then the cheapest.
pub fn offers(found: Vec<Found>, choice: &Choice, prices: &Prices, history: &History) -> Vec<Offer> {
    let place = choice.place();
    let mut all: Vec<Offer> = found.into_iter().map(|Found { id, name }| {
        let mark = MARKS.iter().find(|(p, m, _)| Prices::cover(choice) && place == Some(p) && *m == id).map(|(.., mark)| *mark);
        let name = name.unwrap_or_else(|| readable_name(prices, place, &id));
        Offer { mark, dollars: for_1000(prices, history, place, &id), name, id }
    }).collect();
    all.sort_by(|a, b| {
        let unmarked_last = |o: &Offer| (o.mark.is_none(), o.mark);
        unmarked_last(a).cmp(&unmarked_last(b)).then_with(|| cheapest(a.dollars, b.dollars)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    all
}

fn cheapest(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

/// Without one in the list of prices, the last part of the id, which is all that
/// differs between most models of a service.
pub fn readable_name(prices: &Prices, place: Option<&str>, id: &str) -> String {
    match prices.find(place, id) {
        Some(priced) => priced.name.clone(),
        None => id.rsplit('/').find(|part| !part.is_empty()).unwrap_or(id).to_string(),
    }
}

fn for_1000(prices: &Prices, history: &History, place: Option<&str>, id: &str) -> Option<f64> {
    let price = prices.find(place, id)?.price;
    let used = history.of_model(place, id);
    let (tokens, messages) = match place {
        _ if used.messages >= ENOUGH_MESSAGES => (used.tokens(), used.messages),
        Some(CLAUDE_PLACE) => (TYPICAL_FOR_CLAUDE, 1),
        _ => (TYPICAL, 1),
    };
    Some(price.of(tokens) / messages as f64 * 1_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::prices::tests::{fireworks, save_prices, GLM};
    use crate::ai::prices::Price;
    use crate::ai::question::tests::now;
    use crate::ai::settings::Service;
    use crate::ai::usage::tests::million;

    fn found(ids: &[&str]) -> Vec<Found> {
        ids.iter().map(|id| Found { id: id.to_string(), name: None }).collect()
    }

    /// The costs that docs/AI_BENCHMARK.md measured on real mail, with the prices of that day.
    #[test]
    fn the_typical_message_costs_what_real_mail_did() {
        let measured = [(0.15, 0.03, 0.5, 0.37), (0.15, 0.003, 0.6, 0.35), (0.07, 0.003, 0.281, 0.17)];
        for (input, cached, output, dollars) in measured {
            let estimate = Price { input, cached, output }.of(TYPICAL) * 1_000.0;
            assert!((estimate - dollars).abs() < 0.01, "{estimate} instead of {dollars}");
        }
    }

    #[test]
    fn marked_models_come_first_then_the_cheapest_then_those_without_a_price() {
        let store = TempStore::new("models-order");
        save_prices(&store, 0.15);
        let deepseek = "accounts/fireworks/models/deepseek-v4p1-flash-1214";
        let all = offers(found(&["zeta/b", "zeta/A", deepseek, GLM]), &fireworks(""), &store.prices(), &store.ai_usage());
        let seen: Vec<_> = all.iter().map(|o| (o.name.as_str(), o.mark, o.dollars.is_some())).collect();
        let glm = format!("Name of {GLM}");
        assert_eq!(seen, [(glm.as_str(), Some(Mark::Recommended), true), ("deepseek-v4p1-flash-1214", Some(Mark::DidWell), false), ("A", None, false), ("b", None, false)]);
        assert_eq!([Some(2.0), None, Some(1.0)].map(|d| cheapest(d, Some(1.5))), [Ordering::Greater, Ordering::Greater, Ordering::Less]);
    }

    #[test]
    fn the_same_name_elsewhere_has_no_mark_and_no_price() {
        let store = TempStore::new("models-elsewhere");
        save_prices(&store, 0.15);
        let other = |address: &str| Choice::Remote { service: Service::Other, address: address.into(), model: String::new() };
        for choice in [other("https://ai.example/v1/"), Choice::Server { address: FIREWORKS_PLACE.into(), model: String::new() }] {
            let offer = offers(found(&[GLM]), &choice, &Prices::default(), &store.ai_usage()).remove(0);
            assert_eq!((offer.mark, offer.dollars, offer.name.as_str()), (None, None, "glm-5p3-flash"));
        }
    }

    #[test]
    fn the_persons_own_average_replaces_the_typical_message() {
        let store = TempStore::new("models-average");
        save_prices(&store, 0.15);
        let estimate = || offers(found(&[GLM]), &fireworks(""), &store.prices(), &store.ai_usage())[0].dollars.unwrap();
        let typical = estimate();
        store.add_ai_usage(&fireworks(GLM), million(49), None, now()).unwrap();
        assert_eq!(estimate(), typical);
        store.add_ai_usage(&fireworks(GLM), million(1), None, now()).unwrap();
        // Two million tokens at $0.15 for 50 messages.
        assert!((estimate() - 6.0).abs() < 1e-9);
    }
}
