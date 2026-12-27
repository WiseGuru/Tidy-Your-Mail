//! Saved sign-ins, in the Mac's Keychain, the Linux desktop keyring or Windows
//! Credential Manager. Each account has its own entry, and a second one if the
//! person allowed the app to change its mail and the service has separate sign-ins
//! for that. A third is only for taking secrets out of contacts. The dashboard
//! can save or remove them but has no way to read them back. The URLScan key and the keys
//! for AI services are kept the same way. On a Mac, all of these are inside one
//! Keychain entry: see `together`.

use keyring::{Entry, Error};
use mail_tidy_core::google::Credentials;
use mail_tidy_core::{accounts::Account, Provider};
use serde::{Deserialize, Serialize};

/// Tests have a place of their own, so they can't touch real sign-ins.
const SERVICE: &str = if cfg!(test) { "Mail Tidy tests" } else { "Mail Tidy" };
const URLSCAN: &str = "urlscan-api-key";
/// Where the only sign-in was kept before there could be several.
const OLD_FASTMAIL: &str = "fastmail-read-only-token";
const OLD_GOOGLE: &str = "google-read-only-sign-in";

#[derive(Clone)]
pub enum SignIn {
    Fastmail(String),
    Google(Credentials),
    ICloud(ICloudSignIn),
}

/// iCloud's sign-in doesn't say whose it is, so the address is kept with it.
#[derive(Clone, Serialize, Deserialize)]
pub struct ICloudSignIn {
    pub address: String,
    pub password: String,
}

impl SignIn {
    /// From the form that `secret` gives.
    pub fn read(provider: Provider, secret: String) -> Result<Self, String> {
        match provider {
            Provider::Fastmail => Ok(SignIn::Fastmail(secret)),
            Provider::Gmail => serde_json::from_str(&secret)
                .map(SignIn::Google)
                .map_err(|_| "The saved Google sign-in is damaged. In Settings, choose Sign in again.".into()),
            Provider::ICloud => serde_json::from_str(&secret)
                .map(SignIn::ICloud)
                .map_err(|_| "The saved iCloud sign-in is damaged. In Settings, choose Sign in again.".into()),
        }
    }

    /// As the password store keeps it.
    fn secret(&self) -> Result<String, String> {
        match self {
            SignIn::Fastmail(token) => Ok(token.clone()),
            SignIn::Google(c) => serde_json::to_string(c).map_err(|e| e.to_string()),
            SignIn::ICloud(s) => serde_json::to_string(s).map_err(|e| e.to_string()),
        }
    }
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
    Entry::new(SERVICE, name).map_err(explain)
}
fn read_entry(name: &str) -> Result<Option<String>, String> {
    match entry(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(explain(e)),
    }
}
fn write_entry(name: &str, secret: &str) -> Result<(), String> {
    entry(name)?.set_password(secret).map_err(explain)
}
fn remove_entry(name: &str) -> Result<(), String> {
    match entry(name)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(e) => Err(explain(e)),
    }
}

#[cfg(not(target_os = "macos"))]
use {read_entry as read, remove_entry as remove, write_entry as write};
#[cfg(target_os = "macos")]
use together::{read, remove, write};

/// After every update, macOS asks the person about each Keychain entry the app
/// reads, because the app isn't signed by a known developer. So everything is in
/// one entry, read once and then kept in memory until the app closes. Other
/// systems don't ask like that, and Windows limits how long an entry can be.
#[cfg(target_os = "macos")]
mod together {
    use super::{read_entry, remove_entry, write_entry};
    use std::collections::BTreeMap;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    pub const ALL: &str = "all-sign-ins";
    type Secrets = BTreeMap<String, String>;

    /// Held while macOS asks, so that two reads at once don't ask twice.
    static KNOWN: Mutex<Option<Secrets>> = Mutex::new(None);

    fn known() -> MutexGuard<'static, Option<Secrets>> {
        KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn saved() -> Result<Secrets, String> {
        let Some(all) = read_entry(ALL)? else { return Ok(Secrets::new()) };
        serde_json::from_str(&all).map_err(|_| {
            format!("The saved sign-ins are damaged. In Keychain Access, delete the \"Mail Tidy\" entry named {ALL}, then sign in again.")
        })
    }

    /// Starts from what is saved, not from memory, in case another copy of the
    /// app has saved something since.
    fn change(known: &mut Option<Secrets>, change: impl FnOnce(&mut Secrets)) -> Result<(), String> {
        let mut all = saved()?;
        change(&mut all);
        if all.is_empty() {
            remove_entry(ALL)?;
        } else {
            write_entry(ALL, &serde_json::to_string(&all).map_err(|e| e.to_string())?)?;
        }
        *known = Some(all);
        Ok(())
    }

    /// Something saved in an entry of its own by an earlier version is moved in.
    pub fn read(name: &str) -> Result<Option<String>, String> {
        let mut known = known();
        if known.is_none() {
            *known = Some(saved()?);
        }
        if let Some(secret) = known.as_ref().and_then(|all| all.get(name)) {
            return Ok(Some(secret.clone()));
        }
        let Some(secret) = read_entry(name)? else { return Ok(None) };
        // If it can't be moved, it stays where it was and still works.
        if change(&mut known, |all| drop(all.insert(name.into(), secret.clone()))).is_ok() {
            let _ = remove_entry(name);
        }
        Ok(Some(secret))
    }

    pub fn write(name: &str, secret: &str) -> Result<(), String> {
        change(&mut known(), |all| drop(all.insert(name.into(), secret.into())))?;
        // The new one is saved and comes first, so an old one left behind isn't used.
        let _ = remove_entry(name);
        Ok(())
    }

    /// The old entry goes first, or `read` could bring it back.
    pub fn remove(name: &str) -> Result<(), String> {
        let mut known = known();
        remove_entry(name)?;
        change(&mut known, |all| drop(all.remove(name)))
    }

    /// As if the app had been closed and opened again.
    #[cfg(test)]
    pub fn reopen() {
        *known() = None;
    }
}

fn entry_name(account: &Account) -> String {
    format!("sign-in-{}", account.id())
}

fn changing_entry_name(account: &Account) -> String {
    format!("change-mail-{}", account.id())
}

fn contacts_entry_name(account: &Account) -> String {
    format!("change-contacts-{}", account.id())
}

pub fn save(account: &Account, sign_in: &SignIn) -> Result<(), String> {
    save_as(&entry_name(account), sign_in)
}

/// Apple has no sign-in that can only read, so a second one would add nothing.
fn has_second_sign_in(account: &Account) -> bool {
    account.provider != Provider::ICloud
}

/// The sign-in that can change mail. Never used for reading it. For iCloud there
/// is nothing to save: see `load_changing`.
pub fn save_changing(account: &Account, sign_in: &SignIn) -> Result<(), String> {
    if !has_second_sign_in(account) {
        return Ok(());
    }
    save_as(&changing_entry_name(account), sign_in)
}

/// The sign-in that can change contacts. A setup file never holds it.
pub fn save_changing_contacts(account: &Account, sign_in: &SignIn) -> Result<(), String> {
    if !has_second_sign_in(account) {
        return Ok(());
    }
    save_as(&contacts_entry_name(account), sign_in)
}

fn save_as(name: &str, sign_in: &SignIn) -> Result<(), String> {
    write(name, &sign_in.secret()?)
}

/// The account's two sign-ins, for a setup file. None for one that isn't saved.
pub fn secrets(account: &Account) -> Result<(Option<String>, Option<String>), String> {
    Ok((read(&entry_name(account))?, read(&changing_entry_name(account))?))
}

pub fn load(account: &Account) -> Result<SignIn, String> {
    let secret = read(&entry_name(account))?.ok_or("This account's sign-in is missing. In Settings, choose Sign in again.")?;
    SignIn::read(account.provider, secret)
}

/// Whether the person allowed changes is up to the caller: see `Store::filing`.
pub fn load_changing(account: &Account) -> Result<SignIn, String> {
    if !has_second_sign_in(account) {
        return load(account);
    }
    let missing = "The app isn't allowed to change this account's mail. Allow it in Settings.";
    let secret = read(&changing_entry_name(account))?.ok_or(missing)?;
    SignIn::read(account.provider, secret)
}

/// Whether the person allowed it is up to the caller: see `Store::filing`.
pub fn load_changing_contacts(account: &Account) -> Result<SignIn, String> {
    if !has_second_sign_in(account) {
        return load(account);
    }
    let missing = "The app isn't allowed to change this account's contacts. Allow it in Settings.";
    let secret = read(&contacts_entry_name(account))?.ok_or(missing)?;
    SignIn::read(account.provider, secret)
}

pub fn forget(account: &Account) -> Result<(), String> {
    forget_changing(account)?;
    forget_changing_contacts(account)?;
    remove(&entry_name(account))
}
pub fn forget_changing(account: &Account) -> Result<(), String> {
    remove(&changing_entry_name(account))
}

pub fn forget_changing_contacts(account: &Account) -> Result<(), String> {
    remove(&contacts_entry_name(account))
}

/// None for a service that came later.
fn old_entry(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Fastmail => Some(OLD_FASTMAIL),
        Provider::Gmail => Some(OLD_GOOGLE),
        Provider::ICloud => None,
    }
}

/// A sign-in saved before there could be several, which doesn't say whose it is.
pub fn load_old(provider: Provider) -> Result<Option<SignIn>, String> {
    let old = old_entry(provider).map(read).transpose()?.flatten();
    old.map(|secret| SignIn::read(provider, secret)).transpose()
}
pub fn forget_old(provider: Provider) -> Result<(), String> {
    old_entry(provider).map_or(Ok(()), remove)
}

pub fn save_urlscan_key(key: &str) -> Result<(), String> {
    write(URLSCAN, key)
}
pub fn urlscan_key() -> Result<Option<String>, String> {
    read(URLSCAN)
}
pub fn remove_urlscan_key() -> Result<(), String> {
    remove(URLSCAN)
}

/// `place` is what the key is for, so that it can't be sent anywhere else.
fn ai_entry_name(place: &str) -> String {
    format!("ai-key-{place}")
}
pub fn save_ai_key(place: &str, key: &str) -> Result<(), String> {
    write(&ai_entry_name(place), key)
}
pub fn ai_key(place: &str) -> Result<Option<String>, String> {
    read(&ai_entry_name(place))
}
pub fn remove_ai_key(place: &str) -> Result<(), String> {
    remove(&ai_entry_name(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a working password store, so it only runs when asked:
    /// cargo test -- --ignored
    #[test]
    #[ignore]
    fn each_sign_in_is_saved_replaced_and_forgotten_by_itself() {
        let fastmail = Account::new(Provider::Fastmail, "a@x.example");
        let gmail = Account::new(Provider::Gmail, "a@x.example");
        let is_token = |expected: &str| matches!(load(&fastmail), Ok(SignIn::Fastmail(t)) if t == expected);
        const GOOGLE: &str = r#"{"client_id":"a","client_secret":"b","refresh_token":"c"}"#;

        save(&fastmail, &SignIn::Fastmail("fmu1-first".into())).unwrap();
        save(&gmail, &SignIn::read(Provider::Gmail, GOOGLE.into()).unwrap()).unwrap();
        save(&fastmail, &SignIn::Fastmail("fmu1-second".into())).unwrap();
        assert!(is_token("fmu1-second") && matches!(load(&gmail), Ok(SignIn::Google(_))));

        save_changing(&fastmail, &SignIn::Fastmail("fmu1-changes".into())).unwrap();
        assert!(is_token("fmu1-second") && matches!(load_changing(&fastmail), Ok(SignIn::Fastmail(t)) if t == "fmu1-changes"));
        assert_eq!(secrets(&fastmail).unwrap(), (Some("fmu1-second".into()), Some("fmu1-changes".into())));
        let (google, none) = secrets(&gmail).unwrap();
        assert!(none.is_none() && matches!(SignIn::read(Provider::Gmail, google.unwrap()), Ok(SignIn::Google(_))));
        forget_changing(&fastmail).unwrap();
        assert!(is_token("fmu1-second") && load_changing(&fastmail).is_err());
        save_changing(&fastmail, &SignIn::Fastmail("fmu1-changes".into())).unwrap();
        save_changing_contacts(&fastmail, &SignIn::Fastmail("fmu1-contacts".into())).unwrap();
        assert!(matches!(load_changing_contacts(&fastmail), Ok(SignIn::Fastmail(t)) if t == "fmu1-contacts"));
        assert_eq!(secrets(&fastmail).unwrap(), (Some("fmu1-second".into()), Some("fmu1-changes".into())), "not for a setup file");
        forget(&gmail).unwrap();
        assert!(load(&gmail).err().unwrap().contains("missing") && is_token("fmu1-second"));
        let icloud = Account::new(Provider::ICloud, "a@icloud.com");
        save(&icloud, &SignIn::ICloud(ICloudSignIn { address: "a@icloud.com".into(), password: "abcd-efgh".into() })).unwrap();
        assert!(matches!(load(&icloud), Ok(SignIn::ICloud(s)) if s.address == "a@icloud.com" && s.password == "abcd-efgh"));
        save_changing(&icloud, &load(&icloud).unwrap()).unwrap();
        assert!(secrets(&icloud).unwrap().1.is_none(), "the password isn't saved twice");
        forget_changing(&icloud).unwrap();
        assert!(matches!(load_changing(&icloud), Ok(SignIn::ICloud(s)) if s.password == "abcd-efgh"));
        assert!(matches!(load_changing_contacts(&icloud), Ok(SignIn::ICloud(s)) if s.password == "abcd-efgh"));
        forget(&icloud).unwrap();
        assert!(load(&icloud).is_err() && is_token("fmu1-second"));
        forget(&fastmail).unwrap();
        assert!(load(&fastmail).is_err() && load_changing(&fastmail).is_err() && load_changing_contacts(&fastmail).is_err());

        write(OLD_GOOGLE, GOOGLE).unwrap();
        assert!(load_old(Provider::Fastmail).unwrap().is_none());
        assert!(matches!(load_old(Provider::Gmail), Ok(Some(SignIn::Google(_)))));
        forget_old(Provider::Gmail).unwrap();
        assert!(load_old(Provider::Gmail).unwrap().is_none());

        save_urlscan_key("test-key").unwrap();
        assert_eq!(urlscan_key().unwrap().as_deref(), Some("test-key"));
        remove_urlscan_key().unwrap();
        assert!(urlscan_key().unwrap().is_none());

        save_ai_key("api.fireworks.ai", "key-1").unwrap();
        assert_eq!(ai_key("api.fireworks.ai").unwrap().as_deref(), Some("key-1"));
        assert!(ai_key("http://localhost:11434/v1/").unwrap().is_none());
        remove_ai_key("api.fireworks.ai").unwrap();
        assert!(ai_key("api.fireworks.ai").unwrap().is_none());

        #[cfg(target_os = "macos")]
        {
            use together::{reopen, ALL};
            assert!(read_entry(ALL).unwrap().is_none(), "nothing is left once everything is removed");

            write_entry(&entry_name(&fastmail), "fmu1-old").unwrap();
            write_entry(URLSCAN, "old-key").unwrap();
            reopen();
            assert!(is_token("fmu1-old") && urlscan_key().unwrap().as_deref() == Some("old-key"));
            assert!(read_entry(&entry_name(&fastmail)).unwrap().is_none() && read_entry(URLSCAN).unwrap().is_none(), "moved, not copied");
            reopen();
            assert!(is_token("fmu1-old") && urlscan_key().unwrap().as_deref() == Some("old-key"));

            write_entry(URLSCAN, "left-behind").unwrap();
            assert_eq!(urlscan_key().unwrap().as_deref(), Some("old-key"));
            remove_urlscan_key().unwrap();
            assert!(urlscan_key().unwrap().is_none(), "an old one doesn't come back");

            write_entry(ALL, "damaged").unwrap();
            reopen();
            assert!(load(&fastmail).is_err() && save_urlscan_key("new").is_err());
            assert_eq!(read_entry(ALL).unwrap().as_deref(), Some("damaged"), "not written over");
            remove_entry(ALL).unwrap();
            reopen();
        }
    }
}
