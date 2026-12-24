//! Saved sign-ins, in the Mac's Keychain, the Linux desktop keyring or Windows
//! Credential Manager. The dashboard can save or remove them but has no way to
//! read them back. One mail account is connected at a time.
//! The URLScan key is kept the same way.

use keyring::{Entry, Error};
use mail_tidy_core::google::Credentials;

const FASTMAIL: &str = "fastmail-read-only-token";
const GOOGLE: &str = "google-read-only-sign-in";
const URLSCAN: &str = "urlscan-api-key";

pub enum Account {
    Fastmail(String),
    Google(Credentials),
}

fn explain(e: Error) -> String {
    match e {
        Error::PlatformFailure(_) | Error::NoStorageAccess(_) => {
            format!("This computer's password store isn't available, so the sign-in can't be saved. On Linux, unlock or install GNOME Keyring or KWallet. ({e})")
        }
        e => format!("The computer's password store returned an error: {e}"),
    }
}
fn entry(name: &str) -> Result<Entry, String> {
    Entry::new("Mail Tidy", name).map_err(explain)
}
fn read(name: &str) -> Result<Option<String>, String> {
    match entry(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(explain(e)),
    }
}
fn remove(name: &str) -> Result<(), String> {
    match entry(name)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(e) => Err(explain(e)),
    }
}

pub fn save(account: &Account) -> Result<(), String> {
    let (name, secret, other) = match account {
        Account::Fastmail(token) => (FASTMAIL, token.clone(), GOOGLE),
        Account::Google(c) => (GOOGLE, serde_json::to_string(c).map_err(|e| e.to_string())?, FASTMAIL),
    };
    entry(name)?.set_password(&secret).map_err(explain)?;
    remove(other)
}

pub fn load() -> Result<Option<Account>, String> {
    if let Some(saved) = read(GOOGLE)? {
        return serde_json::from_str(&saved)
            .map(|c| Some(Account::Google(c)))
            .map_err(|_| "The saved Google sign-in is damaged. Disconnect, then connect again.".into());
    }
    Ok(read(FASTMAIL)?.map(Account::Fastmail))
}

pub fn forget() -> Result<(), String> {
    remove(GOOGLE).and(remove(FASTMAIL)).and(remove(URLSCAN))
}

pub fn save_urlscan_key(key: &str) -> Result<(), String> {
    entry(URLSCAN)?.set_password(key).map_err(explain)
}
pub fn urlscan_key() -> Result<Option<String>, String> {
    read(URLSCAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses the real password store, so it only runs when asked:
    /// cargo test -- --ignored
    #[test]
    #[ignore]
    fn saves_switches_and_forgets() {
        forget().unwrap();
        assert!(load().unwrap().is_none());
        save(&Account::Fastmail("fmu1-test".into())).unwrap();
        assert!(matches!(load().unwrap(), Some(Account::Fastmail(t)) if t == "fmu1-test"));
        let c: Credentials = serde_json::from_str(r#"{"client_id":"a","client_secret":"b","refresh_token":"c"}"#).unwrap();
        save(&Account::Google(c)).unwrap();
        assert!(matches!(load().unwrap(), Some(Account::Google(_))));
        assert!(read(FASTMAIL).unwrap().is_none());
        save_urlscan_key("test-key").unwrap();
        assert_eq!(urlscan_key().unwrap().as_deref(), Some("test-key"));
        forget().unwrap();
        assert!(load().unwrap().is_none() && urlscan_key().unwrap().is_none());
    }
}
