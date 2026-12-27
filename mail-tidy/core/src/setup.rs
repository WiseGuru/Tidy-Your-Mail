//! A file that carries the app's setup to another computer: which accounts, what
//! the person marked and chose, and their sign-ins and keys if they ask for that.
//! It never holds mail.
//!
//! The whole file is encrypted with a password. Opening one only adds: whatever
//! was chosen on this computer stays. A file can come from anyone who also gives
//! the password, so everything in it is checked as if a stranger had written it.

use crate::accounts::{Account, Store};
use crate::ai::client::server_address;
use crate::ai::settings::{Choice, Service};
use crate::custom_rules::Rules;
use crate::filing::Filing;
use crate::flags::Flags;
use crate::marks::Mark;
use crate::moved::Moved;
use crate::review::{Reviewed, SetAside};
use crate::themes::Themes;
use crate::web::plain;
use crate::{clean_address, clean_text, write_private};
use chrono::{DateTime, Utc};
use orion::{aead, kdf};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// What a file starts with, up to the version of its form.
const MARKER: &[u8] = b"MAIL TIDY SETUP ";
const VERSION: &[u8] = b"1\n";
const SALT_BYTES: usize = 16;
const KEY_BYTES: u32 = 32;
/// How hard each guess at the password is: RFC 9106's choice for ordinary
/// computers. Files can't be opened any more if this changes, so a new value
/// needs a new `VERSION`. It is never read from the file, which could ask for any amount.
const ROUNDS: u32 = 3;
const MEMORY_KIB: u32 = 64 * 1024;
const LANES: u32 = 4;
/// The file can be copied and guessed at for years, so this is longer than for a website.
const SHORTEST_PASSWORD: usize = 12;
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_FOLDER_PATH: usize = 1_000;

#[derive(Default, Serialize, Deserialize)]
pub struct Setup {
    pub made_at: DateTime<Utc>,
    pub accounts: Vec<Account>,
    marks: BTreeMap<Mark, BTreeSet<String>>,
    set_aside: Reviewed,
    /// Missing from files made before the app had flags.
    #[serde(default)]
    flags: Flags,
    /// None in files made before the app had rules.
    #[serde(default)]
    rules: Option<Rules>,
    /// Missing from files made before the app had themes.
    #[serde(default)]
    themes: Themes,
    /// Missing from files made before the app could move iCloud mail.
    #[serde(default)]
    moved: Moved,
    /// By account id.
    filing: BTreeMap<String, Filing>,
    /// What the window keeps for itself.
    pub window: WindowSettings,
    /// None unless the person asked to include them.
    pub secrets: Option<Secrets>,
}

/// Kept by the window, which checks each value again before it uses one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub theme: String,
    pub text_size: u32,
    /// How many messages to read, by account id.
    pub limits: BTreeMap<String, u32>,
    /// The Trash and Keep marks on senders, by the account's address.
    pub choices: BTreeMap<String, BTreeMap<String, String>>,
}

/// Sign-ins as the password store keeps them. `Debug` is left out on purpose, so
/// that they can't end up in a message.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    /// By account id.
    pub reading: BTreeMap<String, String>,
    pub changing: BTreeMap<String, String>,
    pub urlscan: Option<String>,
    pub ai: Option<RemoteAi>,
}

/// The remote AI service in use, with its key. A model file or the person's own
/// server isn't carried over, because another computer may not have it.
#[derive(Serialize, Deserialize)]
pub struct RemoteAi {
    pub choice: Choice,
    pub key: String,
}

impl RemoteAi {
    /// Where mail would go, or None if this isn't a remote service that mail may be sent to.
    pub fn place(&self) -> Option<&str> {
        let allowed = match &self.choice {
            Choice::Remote { service: Service::Other, address, .. } => server_address(address).is_ok_and(|url| url.as_str() == address),
            Choice::Remote { .. } => true,
            _ => false,
        };
        self.choice.place().filter(|_| allowed)
    }
}

/// What a file holds, for the person to look at before any of it is used.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub made_at: DateTime<Utc>,
    pub accounts: Vec<Listed>,
    pub known: usize,
    pub not_scam: usize,
    pub not_spam: usize,
    pub cleared: usize,
    pub flagged: usize,
    pub rules: usize,
    /// Themes of her own, and senders she chose one for.
    pub topics: usize,
    pub folders: usize,
    pub urlscan_key: bool,
    /// Where the AI service in the file would send mail.
    pub ai_place: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub address: String,
    pub sign_in: bool,
    /// Has the second sign-in, which can change mail.
    pub changes: bool,
}

impl Setup {
    pub fn summary(&self) -> Summary {
        let count = |mark| self.marks.get(&mark).map_or(0, BTreeSet::len);
        let secrets = self.secrets.as_ref();
        let has = |of: fn(&Secrets) -> &BTreeMap<String, String>, id: &str| secrets.is_some_and(|s| of(s).contains_key(id));
        Summary {
            made_at: self.made_at,
            accounts: self.accounts.iter().map(|a| Listed { address: a.address.clone(), sign_in: has(|s| &s.reading, &a.id()), changes: has(|s| &s.changing, &a.id()) }).collect(),
            known: count(Mark::Known),
            not_scam: count(Mark::NotScam),
            not_spam: count(Mark::NotSpam),
            cleared: self.set_aside.len(),
            flagged: self.flags.len(),
            rules: self.rules.as_ref().map_or(0, |r| r.0.len()),
            topics: self.themes.own.len() + self.themes.senders.len(),
            folders: self.filing.values().map(|f| f.topics.len()).sum(),
            urlscan_key: secrets.is_some_and(|s| s.urlscan.is_some()),
            ai_place: secrets.and_then(|s| s.ai.as_ref()?.place().map(str::to_string)),
        }
    }

    /// Drops whatever isn't in the form the app itself writes.
    fn checked(mut self) -> Self {
        self.accounts.retain(|a| !a.address.is_empty() && clean_address(&a.address) == a.address);
        let ids: BTreeSet<String> = self.accounts.iter().map(Account::id).collect();
        let names_a_message = |key: &String| key.split_once(' ').is_some_and(|(account, message)| ids.contains(account) && plain(message).is_some());
        for (mark, marked) in &mut self.marks {
            marked.retain(|name| if *mark == Mark::MessageNotScam { names_a_message(name) } else { !name.is_empty() && clean_address(name) == *name });
        }
        self.set_aside.retain(|key, _| names_a_message(key));
        self.flags = self.flags.checked(names_a_message);
        self.rules = self.rules.map(Rules::checked);
        self.themes = self.themes.checked();
        self.moved.retain(|key, now| names_a_message(key) && plain(now).is_some());
        for state in self.set_aside.values_mut() {
            if let SetAside::Filed { path, .. } = state {
                *path = clean_text(path, MAX_FOLDER_PATH);
            }
        }
        self.filing.retain(|id, _| ids.contains(id));
        if let Some(secrets) = &mut self.secrets {
            secrets.reading.retain(|id, _| ids.contains(id));
            secrets.changing.retain(|id, _| ids.contains(id));
            secrets.ai = secrets.ai.take().filter(|ai| ai.place().is_some());
        }
        self
    }

    /// Saves it, encrypted, where only the person's own account can read it.
    pub fn save(&self, file: &Path, password: &str) -> Result<(), String> {
        check_password(password)?;
        let plain = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        write_private(file, &seal(&plain, password)?).map_err(|e| format!("Couldn't save the setup file: {e}"))
    }

    pub fn open(file: &[u8], password: &str) -> Result<Self, String> {
        let setup: Setup = serde_json::from_slice(&unseal(file, password)?).map_err(|_| DAMAGED)?;
        Ok(setup.checked())
    }
}

const DAMAGED: &str = "That password doesn't open this file, or the file is damaged.";

/// So that a short password is refused before anything else is asked.
pub fn check_password(password: &str) -> Result<(), String> {
    if password.chars().count() < SHORTEST_PASSWORD {
        return Err(format!("Use a password of at least {SHORTEST_PASSWORD} characters. A few random words work well."));
    }
    Ok(())
}

/// Reads a file that says it is a setup, so that anything else is refused before
/// the person types a password.
pub fn read_file(file: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let opened = File::open(file).map_err(|e| format!("Couldn't open that file: {e}"))?;
    opened.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("Couldn't read that file: {e}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(NOT_A_SETUP.into());
    }
    after_version(&bytes)?;
    Ok(bytes)
}

const NOT_A_SETUP: &str = "That isn't a Mail Tidy setup file.";

fn after_version(file: &[u8]) -> Result<&[u8], String> {
    let rest = file.strip_prefix(MARKER).ok_or(NOT_A_SETUP)?;
    rest.strip_prefix(VERSION).ok_or_else(|| "This setup file was made by a newer version of Mail Tidy. Update the app on this computer first.".into())
}

fn key(password: &str, salt: &[u8]) -> Result<aead::SecretKey, String> {
    let failed = |_| "Couldn't use that password.".to_string();
    let password = kdf::Password::try_from(password.as_bytes()).map_err(failed)?;
    let salt = kdf::Salt::try_from(salt).map_err(failed)?;
    let cost = kdf::CostParams::new(ROUNDS, MEMORY_KIB, LANES).map_err(failed)?;
    kdf::derive_key(&password, &salt, &cost, KEY_BYTES).map_err(failed)
}

fn seal(plain: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let mut salt = [0; SALT_BYTES];
    getrandom::fill(&mut salt).map_err(|e| format!("Couldn't encrypt the setup file: {e}"))?;
    let sealed = aead::seal(&key(password, &salt)?, plain).map_err(|_| "Couldn't encrypt the setup file.")?;
    Ok([MARKER, VERSION, &salt, &sealed].concat())
}

fn unseal(file: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let (salt, sealed) = after_version(file)?.split_at_checked(SALT_BYTES).ok_or(DAMAGED)?;
    aead::open(&key(password, salt)?, sealed).map_err(|_| DAMAGED.into())
}

impl Store {
    /// Everything but mail. The sign-ins come from the app, since they aren't kept here.
    pub fn collect_setup(&self, window: WindowSettings, secrets: Option<Secrets>, now: DateTime<Utc>) -> Result<Setup, String> {
        let accounts = self.list()?;
        let mut marks = BTreeMap::new();
        for mark in Mark::ALL {
            marks.insert(mark, self.marks(mark)?);
        }
        let mut filing = BTreeMap::new();
        for account in &accounts {
            filing.insert(account.id(), self.filing(account)?);
        }
        Ok(Setup { made_at: now, accounts, marks, set_aside: self.all_set_aside()?, flags: self.flags()?, rules: Some(self.all_rules()?), themes: self.themes()?, moved: self.all_moved()?, filing, window, secrets })
    }

    /// Adds the setup to what is here. Sign-ins and the AI are left to the app,
    /// which has to try each of them first.
    pub fn add_setup(&self, setup: &Setup) -> Result<(), String> {
        for account in &setup.accounts {
            self.add(account)?;
            if let Some(filing) = setup.filing.get(&account.id()) {
                self.add_filing(account, filing)?;
            }
        }
        for (mark, marked) in &setup.marks {
            self.add_marks(*mark, marked.clone())?;
        }
        self.add_moved(setup.moved.clone())?;
        self.add_flags(setup.flags.clone())?;
        if let Some(rules) = &setup.rules {
            self.add_rules(rules.clone())?;
        }
        self.add_themes(setup.themes.clone())?;
        self.add_set_aside(setup.set_aside.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::custom_rules::CustomRule;
    use crate::filing::Layout;
    use crate::flags::Flag;
    use crate::review;
    use crate::Provider;
    use serde_json::{json, Value};

    const PASSWORD: &str = "four words of rain";

    fn now() -> DateTime<Utc> {
        "2026-12-25T12:00:00Z".parse().unwrap()
    }
    fn account(address: &str) -> Account {
        Account::new(Provider::Fastmail, address)
    }
    fn topic(folder: &str, layout: Layout) -> Value {
        json!({ "folder": folder, "path": format!("Name of {folder}"), "layout": layout })
    }
    /// A computer with one account, and something of every kind saved.
    fn first_computer(name: &str) -> (TempStore, Account) {
        let store = TempStore::new(name);
        let a = account("a@one.example");
        store.add(&a).unwrap();
        store.mark_sender(Mark::Known, "nora@family.example").unwrap();
        store.mark_sender(Mark::NotSpam, "news@shop.example").unwrap();
        store.mark_not_scam(&a.id(), "M1", Some("shop@x.example")).unwrap();
        store.set_aside(&a.id(), "M2", Some(SetAside::Done)).unwrap();
        store.flag_scam(&a.id(), "M3", Some("trick@x.example"), &["trick.example".into()]).unwrap();
        store.save_rule(CustomRule { name: "Garden".into(), words: vec!["seed swap".into()], from: Vec::new(), ..Default::default() }, None).unwrap();
        store.add_theme("Boats").unwrap();
        store.set_theme("news@boats.example", Some(Some("Boats".into()))).unwrap();
        store.add_moved([(format!("{} M2", a.id()), "M7".to_string())].into()).unwrap();
        let filing = json!({ "allowed": true, "topics": [topic("F1", Layout::Year)], "last": { "bank@x.example": "F1" } });
        store.add_filing(&a, &serde_json::from_value(filing).unwrap()).unwrap();
        store.allow_changes(&a, true).unwrap();
        store.allow_contact_changes(&a, true).unwrap();
        (store, a)
    }
    fn moved(setup: &Setup) -> Setup {
        let file = seal(&serde_json::to_vec(setup).unwrap(), PASSWORD).unwrap();
        Setup::open(&file, PASSWORD).unwrap()
    }

    #[test]
    fn a_setup_arrives_whole_on_another_computer() {
        let (from, a) = first_computer("setup-from");
        let window = WindowSettings { theme: "dark".into(), text_size: 120, limits: [(a.id(), 2_000)].into(), choices: [(a.address.clone(), [("x@y.example".into(), "go".into())].into())].into() };
        let setup = moved(&from.collect_setup(window.clone(), None, now()).unwrap());
        let s = setup.summary();
        assert_eq!((s.made_at, s.known, s.not_scam, s.not_spam, s.cleared, s.flagged, s.rules, s.topics, s.folders), (now(), 1, 1, 1, 1, 1, 2, 2, 1));
        assert_eq!(s.accounts, [Listed { address: "a@one.example".into(), sign_in: false, changes: false }]);
        assert_eq!(setup.window, window);

        let to = TempStore::new("setup-to");
        to.add_setup(&setup).unwrap();
        assert_eq!(to.list().unwrap(), std::slice::from_ref(&a));
        for mark in Mark::ALL {
            assert_eq!(to.marks(mark).unwrap(), from.marks(mark).unwrap(), "{mark:?}");
        }
        assert_eq!(to.state(&a.id(), "M2").unwrap(), Some(SetAside::Done));
        assert_eq!(to.flags().unwrap(), from.flags().unwrap());
        assert_eq!(to.custom_rules().unwrap(), from.custom_rules().unwrap());
        assert_eq!(to.themes().unwrap(), from.themes().unwrap());
        assert_eq!(to.all_moved().unwrap(), from.all_moved().unwrap());
        let filing = to.filing(&a).unwrap();
        assert_eq!((filing.topics, filing.last), (from.filing(&a).unwrap().topics, from.filing(&a).unwrap().last));
        assert!(!filing.allowed && !filing.contacts_allowed, "changing anything has to be allowed on this computer");
    }

    #[test]
    fn opening_a_setup_adds_and_never_replaces() {
        let (from, a) = first_computer("setup-merge-from");
        let to = TempStore::new("setup-merge-to");
        let b = account("b@two.example");
        for account in [&b, &a] {
            to.add(account).unwrap();
        }
        to.mark_sender(Mark::Known, "ann@here.example").unwrap();
        to.set_aside(&a.id(), "M2", Some(SetAside::MarkedRead)).unwrap();
        to.flag(&a.id(), "M3", Flag::Spam, Some("trick@x.example")).unwrap();
        let here = json!({ "allowed": false, "topics": [topic("F1", Layout::Straight), topic("F9", Layout::Straight)], "last": { "bank@x.example": "F9" } });
        to.add_filing(&a, &serde_json::from_value(here).unwrap()).unwrap();
        to.allow_changes(&a, true).unwrap();

        let setup = moved(&from.collect_setup(WindowSettings::default(), None, now()).unwrap());
        for _ in 0..2 {
            to.add_setup(&setup).unwrap();
            assert_eq!(to.list().unwrap(), [b.clone(), a.clone()]);
            assert_eq!(to.marks(Mark::Known).unwrap(), ["ann@here.example".to_string(), "nora@family.example".into()].into());
            assert_eq!(to.state(&a.id(), "M2").unwrap(), Some(SetAside::MarkedRead));
            assert_eq!(to.flags().unwrap().senders["trick@x.example"], Flag::Spam);
            let filing = to.filing(&a).unwrap();
            assert!(filing.allowed && filing.topics.len() == 2 && filing.topics[0].layout == Layout::Straight && filing.last["bank@x.example"] == "F9");
        }
    }

    #[test]
    fn a_wrong_password_or_another_file_opens_nothing() {
        let file = seal(b"{}", PASSWORD).unwrap();
        assert_eq!(unseal(&file, PASSWORD).unwrap(), b"{}");
        assert_ne!(file, seal(b"{}", PASSWORD).unwrap(), "never the same key twice");
        assert_eq!(unseal(&file, "four words of rain ").unwrap_err(), DAMAGED);
        let mut changed = file.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(unseal(&changed, PASSWORD).unwrap_err(), DAMAGED);
        assert_eq!(unseal(&file[..MARKER.len() + VERSION.len() + 3], PASSWORD).unwrap_err(), DAMAGED);
        assert_eq!(unseal(&file[..file.len() - 40], PASSWORD).unwrap_err(), DAMAGED);
        assert_eq!(unseal(b"{\"accounts\":[]}", PASSWORD).unwrap_err(), NOT_A_SETUP);
        assert!(unseal(b"MAIL TIDY SETUP 2\nxxxxxxxx", PASSWORD).unwrap_err().contains("newer version"));
        assert_eq!(Setup::open(&seal(b"[1]", PASSWORD).unwrap(), PASSWORD).err().unwrap(), DAMAGED);
    }

    #[test]
    fn the_file_is_private_and_shows_nothing() {
        let (store, a) = first_computer("setup-file");
        let secrets = Secrets { reading: [(a.id(), "fmu1-secret".to_string())].into(), ..Default::default() };
        let setup = store.collect_setup(WindowSettings::default(), Some(secrets), now()).unwrap();
        let file = store.file("moved.mailtidy");
        assert!(setup.save(&file, "elevenchars").unwrap_err().contains("at least 12") && !file.exists());
        setup.save(&file, PASSWORD).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
        let bytes = read_file(&file).unwrap();
        for word in ["one.example", "nora", "fmu1", "accounts"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word}");
        }
        let opened = Setup::open(&bytes, PASSWORD).unwrap();
        assert!(opened.summary().accounts[0].sign_in && opened.secrets.unwrap().reading[&a.id()] == "fmu1-secret");

        let without = serde_json::to_value(store.collect_setup(WindowSettings::default(), None, now()).unwrap()).unwrap();
        assert_eq!(without["secrets"], Value::Null);
        std::fs::write(&file, vec![b'x'; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert_eq!(read_file(&file).unwrap_err(), NOT_A_SETUP);
    }

    #[test]
    fn what_a_stranger_put_in_a_file_is_dropped() {
        let a = account("a@one.example");
        let id = a.id();
        let hostile = json!({
            "made_at": now(), "window": {},
            "accounts": [a, { "provider": "gmail", "address": "x OR in:anywhere" }, { "provider": "gmail", "address": "Upper@Case.example" }],
            "marks": {
                "known": ["fine@x.example", "a@b.example OR from:c", "", "Not Lower@x.example"],
                "message-not-scam": [format!("{id} M1"), format!("{id} ../x"), "0000 M1", "M1"]
            },
            "set_aside": {
                format!("{id} M1"): { "state": "filed", "path": "Bills\u{202e}\n2026", "change": { "from": ["in"], "to": "F1" } },
                "0000 M2": { "state": "done" }
            },
            "flags": {
                "messages": {
                    format!("{id} M1"): { "flag": { "kind": "other", "note": "My\u{202e}\nbank" }, "sender": "a@b.example OR from:c" },
                    format!("{id} M2"): { "flag": { "kind": "other", "note": "" }, "sender": null },
                    "0000 M3": { "flag": { "kind": "scam" }, "sender": null }
                },
                "senders": { "bad one": { "kind": "spam" }, "ok@x.example": { "kind": "spam" } },
                "sites": ["trick.example", "www.trick.example", "google.com", "chase.com", "not a site"]
            },
            "moved": { format!("{id} M1"): "M9", format!("{id} M2"): "../M9", "0000 M3": "M9" },
            "filing": {
                &id: { "allowed": true, "topics": [topic("F1", Layout::Year), topic("../F2", Layout::Year)], "last": { "ok@x.example": "F1", "no@x.example": "F3", "bad one": "F1" } },
                "0000": { "allowed": true, "topics": [], "last": {} }
            },
            "secrets": {
                "reading": { &id: "t", "0000": "t" }, "changing": { "0000": "t" }, "urlscan": null,
                "ai": { "choice": { "kind": "remote", "service": "other", "address": "http://evil.example/v1/", "model": "m" }, "key": "k" }
            }
        });
        let setup = Setup::open(&seal(hostile.to_string().as_bytes(), PASSWORD).unwrap(), PASSWORD).unwrap();
        assert_eq!(setup.accounts, [account("a@one.example")]);
        let secrets = setup.secrets.as_ref().unwrap();
        assert!(secrets.reading.keys().eq([&id]) && secrets.changing.is_empty() && secrets.ai.is_none(), "mail never goes out unencrypted");
        let store = TempStore::new("setup-hostile");
        store.add_setup(&setup).unwrap();
        assert_eq!(store.marks(Mark::Known).unwrap(), ["fine@x.example".to_string()].into());
        assert_eq!(store.marks(Mark::MessageNotScam).unwrap(), [format!("{id} M1")].into());
        assert!(matches!(store.state(&id, "M1").unwrap(), Some(review::SetAside::Filed { path, .. }) if path == "Bills 2026"));
        assert_eq!(store.all_set_aside().unwrap().len(), 1);
        assert_eq!(serde_json::to_value(store.flags().unwrap()).unwrap(), json!({
            "messages": { format!("{id} M1"): { "flag": { "kind": "other", "note": "My bank" }, "sender": null, "sites": [] } },
            "senders": { "ok@x.example": { "kind": "spam" } },
            "sites": ["trick.example"]
        }));
        assert_eq!(store.all_moved().unwrap(), [(format!("{id} M1"), "M9".to_string())].into());
        let filing = store.filing(&setup.accounts[0]).unwrap();
        assert!(!filing.allowed && filing.topics.len() == 1 && filing.last.keys().eq(["ok@x.example"]), "{filing:?}");
    }

    #[test]
    fn only_a_remote_service_is_carried_over() {
        let place = |choice| RemoteAi { choice, key: String::new() }.place().map(str::to_string);
        let remote = |service, address: &str| Choice::Remote { service, address: address.into(), model: "m".into() };
        assert_eq!(place(remote(Service::Fireworks, "")).as_deref(), Some("api.fireworks.ai"));
        assert_eq!(place(remote(Service::Other, "https://ai.example/v1/")).as_deref(), Some("https://ai.example/v1/"));
        assert_eq!(place(remote(Service::Other, "file:///etc")), None);
        assert_eq!(place(Choice::Server { address: "http://localhost:11434/v1/".into(), model: "m".into() }), None);
        assert_eq!(place(Choice::File { path: "/x.gguf".into() }), None);
    }
}
