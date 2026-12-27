//! When the desktop app looks for a new version of itself, and when it may install one
//! without being asked. Bringing mail up to date is in `update.rs`.

use crate::accounts::Store;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

pub(crate) const FILE: &str = "app-updates.json";
const WHAT: &str = "choices about new versions of the app";
const EVERY: Duration = Duration::days(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppUpdates {
    /// The app looks for new versions, downloads them and installs them by itself.
    pub automatic: bool,
    /// The version that it last tried to install when the person quit. One that didn't
    /// install then waits for the button, or every quit would try it again.
    pub tried: Option<String>,
}

impl Default for AppUpdates {
    fn default() -> Self {
        AppUpdates { automatic: true, tried: None }
    }
}

impl AppUpdates {
    /// `last` is when it last got an answer, since it was started.
    pub fn is_due(&self, last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
        // A clock that was set back would otherwise keep it from looking for a long time.
        self.automatic && last.is_none_or(|last| now - last >= EVERY || now < last)
    }

    pub fn may_install_on_quit(&self, version: &str) -> bool {
        self.automatic && self.tried.as_deref() != Some(version)
    }
}

/// Kept when the last account is removed: an app that was told not to update itself
/// shouldn't start to.
impl Store {
    pub fn app_updates(&self) -> Result<AppUpdates, String> {
        self.saved(FILE, WHAT)
    }

    pub fn change_app_updates(&self, change: impl FnOnce(&mut AppUpdates)) -> Result<(), String> {
        self.change_saved(FILE, WHAT, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{tests::TempStore, Account};
    use crate::Provider;

    #[test]
    fn it_looks_once_a_day_unless_that_is_off() {
        let now = Utc::now();
        let on = AppUpdates::default();
        assert!(on.is_due(None, now));
        assert!(!on.is_due(Some(now - Duration::hours(23)), now));
        assert!(on.is_due(Some(now - Duration::hours(24)), now));
        assert!(on.is_due(Some(now + Duration::days(30)), now), "the clock was set back");
        assert!(!AppUpdates { automatic: false, ..on }.is_due(None, now));
    }

    #[test]
    fn quitting_installs_a_version_once_and_only_if_that_is_on() {
        let mut choices = AppUpdates::default();
        assert!(choices.may_install_on_quit("0.4.1"));
        choices.tried = Some("0.4.1".into());
        assert!(!choices.may_install_on_quit("0.4.1") && choices.may_install_on_quit("0.4.2"));
        choices.automatic = false;
        assert!(!choices.may_install_on_quit("0.4.2"));
    }

    #[test]
    fn the_choice_outlasts_the_last_account() {
        let store = TempStore::new("app-updates");
        assert_eq!(store.app_updates().unwrap(), AppUpdates::default());
        let account = Account::new(Provider::Fastmail, "pat@fastmail.example");
        store.add(&account).unwrap();
        store.change_app_updates(|u| u.automatic = false).unwrap();
        store.remove(&account).unwrap();
        assert!(!store.app_updates().unwrap().automatic);
        // What the app says to do about a damaged file has to work.
        std::fs::write(store.file(FILE), "{").unwrap();
        assert!(store.app_updates().unwrap_err().contains("disconnect every account"));
        store.add(&account).unwrap();
        store.remove(&account).unwrap();
        assert_eq!(store.app_updates().unwrap(), AppUpdates::default());
    }
}
