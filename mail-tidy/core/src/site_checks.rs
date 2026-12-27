//! What was found out about pages that listed messages link to, by message, in a
//! private file for each account. Kept apart from what the AI wrote, because the
//! person can check a site without one.

use crate::accounts::{Account, Store};
use crate::page_verdict::{Finding, Level};
use crate::{write_private, DateTime, Utc};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// By then the message has long left the lists.
const KEEP_DAYS: i64 = 90;

/// The person and the AI can both check a site at the same moment.
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteCheck {
    pub site: String,
    pub finding: Finding,
    pub at: DateTime<Utc>,
    /// Something was left out of the link.
    #[serde(default)]
    pub cut: bool,
    /// A made-up mail address was put in place of one in the link.
    #[serde(default)]
    pub stand_in: bool,
    /// The scan at URLScan, if there was one.
    #[serde(default)]
    pub scan: Option<String>,
    /// That scan is the person's own, so they may ask for its removal.
    #[serde(default)]
    pub own: bool,
}

impl SiteCheck {
    pub fn new(site: &str, finding: Finding, at: DateTime<Utc>) -> Self {
        SiteCheck { site: site.into(), finding, at, cut: false, stand_in: false, scan: None, own: false }
    }

    pub(crate) fn shown(&self) -> ShownCheck {
        ShownCheck {
            site: self.site.clone(),
            level: self.finding.level(),
            text: self.finding.text(self.cut, self.stand_in),
            can_scan_whole: (self.cut || self.stand_in) && !self.finding.is_warning(),
            has_report: self.scan.is_some(),
            own_scan: self.own,
        }
    }
}

/// A check as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShownCheck {
    pub site: String,
    pub level: Level,
    pub text: String,
    /// The whole link could tell more.
    pub can_scan_whole: bool,
    pub has_report: bool,
    pub own_scan: bool,
}

/// By message id.
pub type SiteChecks = HashMap<String, Vec<SiteCheck>>;

pub(crate) fn any_warning(checks: &[SiteCheck]) -> bool {
    checks.iter().any(|c| c.finding.is_warning())
}

impl Store {
    pub(crate) fn site_checks_file(&self, account: &Account) -> PathBuf {
        self.file(&format!("sites-{}.json", account.id()))
    }

    /// A damaged file counts as empty: a site can be checked again.
    pub(crate) fn site_checks(&self, account: &Account) -> SiteChecks {
        fs::read(self.site_checks_file(account)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Replaces what was known about this site for this message.
    pub fn save_site_check(&self, account: &Account, message: &str, check: SiteCheck) -> Result<(), String> {
        let _guard = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let now = check.at;
        let mut all = self.site_checks(account);
        let checks = all.entry(message.to_string()).or_default();
        checks.retain(|c| c.site != check.site);
        checks.push(check);
        all.values_mut().for_each(|checks| checks.retain(|c| now - c.at < Duration::days(KEEP_DAYS)));
        all.retain(|_, checks| !checks.is_empty());
        let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        write_private(&self.site_checks_file(account), &bytes).map_err(|e| format!("Couldn't save what was found out about a link: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;

    #[test]
    fn the_newest_check_of_a_site_counts_and_old_ones_are_dropped() {
        let store = TempStore::new("sites");
        let account = Account::new(Provider::Fastmail, "a@one.example");
        store.add(&account).unwrap();
        let start: DateTime<Utc> = "2026-12-24T12:00:00Z".parse().unwrap();
        let save = |message: &str, site: &str, finding, days| store.save_site_check(&account, message, SiteCheck::new(site, finding, start + Duration::days(days))).unwrap();
        save("a", "x.example", Finding::Nothing, 0);
        save("a", "x.example", Finding::Malicious, 1);
        save("a", "y.example", Finding::Nothing, 1);
        let checks = &store.site_checks(&account)["a"];
        assert_eq!(checks.iter().map(|c| (c.site.as_str(), c.finding.clone())).collect::<Vec<_>>(), [("x.example", Finding::Malicious), ("y.example", Finding::Nothing)]);
        save("b", "x.example", Finding::Nothing, 95);
        assert_eq!(store.site_checks(&account).keys().collect::<Vec<_>>(), ["b"]);

        let from_before = r#"{"c":[{"site":"x.example","finding":"nothing","at":"2026-12-24T12:00:00Z"}]}"#;
        fs::write(store.site_checks_file(&account), from_before).unwrap();
        assert_eq!(store.site_checks(&account)["c"], [SiteCheck::new("x.example", Finding::Nothing, start)]);
        fs::write(store.site_checks_file(&account), "{").unwrap();
        assert!(store.site_checks(&account).is_empty());
        store.remove(&account).unwrap();
        assert!(!store.site_checks_file(&account).exists());
    }
}
