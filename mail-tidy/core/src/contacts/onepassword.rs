//! Saves secrets in 1Password, through its command-line tool `op`.
//!
//! A secret goes to `op` through its standard input and comes back through its
//! standard output, never as an argument, in the environment or in a file, where
//! other programs could see it. Nothing that `op` prints is shown or logged:
//! `Failure` has the app's own words. 1Password asks the person before it answers.

use super::secrets::Kind;
use crate::web::plain;
use crate::{clean_text, MAX_NAME};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Finds the app's own items again.
const TAG: &str = "Mail Tidy";
/// The person may have to unlock 1Password first.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(50);

/// Everything this app can ask of 1Password. None of it holds a secret, because
/// it all becomes arguments.
enum Ask<'a> {
    Accounts,
    Vaults { account: &'a str },
    OurItems { vault: &'a Vault },
    Create { vault: &'a Vault },
    Item { vault: &'a Vault, id: &'a str },
}

impl Ask<'_> {
    fn arguments(&self) -> Vec<&str> {
        let mut all = match self {
            Ask::Accounts => vec!["account", "list"],
            Ask::Vaults { account } => vec!["vault", "list", "--account", account],
            Ask::OurItems { vault } => vec!["item", "list", "--tags", TAG, "--vault", &vault.id, "--account", &vault.account],
            Ask::Create { vault } => vec!["item", "create", "--vault", &vault.id, "--account", &vault.account],
            // What the cache holds says nothing about what 1Password holds now.
            Ask::Item { vault, id } => vec!["item", "get", id, "--reveal", "--cache=false", "--vault", &vault.id, "--account", &vault.account],
        };
        all.extend(["--format", "json"]);
        if matches!(self, Ask::Create { .. }) {
            all.push("-");
        }
        all
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `op` isn't on this computer.
    Missing,
    /// It has no account to use, which mostly means that the app integration is off.
    NoAccount,
    Declined,
    /// The item isn't there.
    Gone,
    TooSlow,
    Other,
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Missing => "1Password's command-line tool isn't on this computer. Install it from 1Password's website, then try again.",
            Failure::NoAccount => "1Password didn't let the app in. In 1Password, open Settings, then Developer, and turn on Integrate with 1Password CLI.",
            Failure::Declined => "1Password wasn't unlocked, or the request was declined. Try again and approve it.",
            Failure::Gone => "The item isn't in 1Password any more.",
            Failure::TooSlow => "1Password took too long to answer. Unlock it, then try again.",
            Failure::Other => "1Password couldn't do that. Open 1Password, check that it works, then try again.",
        }
        .into()
    }
}

/// Runs `op`. Tests have a stand-in.
trait Run: Send + Sync {
    fn run(&self, arguments: &[&str], input: &[u8]) -> Result<Vec<u8>, Failure>;
}

pub struct Op(Box<dyn Run>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Vault {
    pub account: String,
    /// The email address and site of the account, for a person with several.
    pub account_name: String,
    pub id: String,
    pub name: String,
}

/// What one item holds.
pub(super) struct Entry {
    /// 1Password doesn't hide titles, so it has no secret in it.
    pub title: String,
    pub parts: Vec<(Kind, String)>,
}

/// An item this app made.
pub struct Saved {
    vault: Vault,
    id: String,
}

impl Saved {
    pub fn vault_name(&self) -> &str {
        &self.vault.name
    }
}

/// How an item in 1Password compares with the contact.
#[derive(Debug, PartialEq, Eq)]
pub enum Record {
    Same,
    Different,
    Gone,
}

impl Op {
    /// None if `op` isn't installed.
    pub fn installed() -> Option<Self> {
        program().map(|program| Op(Box::new(Program(program))))
    }

    fn ask(&self, ask: Ask, input: &[u8]) -> Result<Value, Failure> {
        let answer = self.0.run(&ask.arguments(), input)?;
        serde_json::from_slice(&answer).map_err(|_| Failure::Other)
    }

    /// Every vault of every account.
    pub fn vaults(&self) -> Result<Vec<Vault>, String> {
        let accounts = self.ask(Ask::Accounts, b"")?;
        let mut all = Vec::new();
        for a in accounts.as_array().into_iter().flatten() {
            let Some(account) = a["user_uuid"].as_str().or(a["account_uuid"].as_str()).and_then(plain) else { continue };
            let text = |key: &str| clean_text(a[key].as_str().unwrap_or(""), MAX_NAME);
            let account_name = format!("{} ({})", text("email"), text("url"));
            let vaults = self.ask(Ask::Vaults { account }, b"")?;
            all.extend(vaults.as_array().into_iter().flatten().filter_map(|v| {
                let id = plain(v["id"].as_str()?)?.to_string();
                Some(Vault { account: account.into(), account_name: account_name.clone(), id, name: clean_text(v["name"].as_str().unwrap_or("Vault"), MAX_NAME) })
            }));
        }
        if all.is_empty() { Err(Failure::NoAccount.into()) } else { Ok(all) }
    }

    /// An item that an earlier try made of the same.
    pub(super) fn look_for(&self, vault: &Vault, entry: &Entry) -> Result<Option<Saved>, String> {
        let items = self.ask(Ask::OurItems { vault }, b"")?;
        for item in items.as_array().into_iter().flatten().filter(|item| item["title"] == entry.title.as_str()) {
            let Some(id) = item["id"].as_str().and_then(plain) else { continue };
            let saved = Saved { vault: vault.clone(), id: id.into() };
            if self.compare(&saved, entry)? == Record::Same {
                return Ok(Some(saved));
            }
        }
        Ok(None)
    }

    pub(super) fn create(&self, vault: &Vault, entry: &Entry) -> Result<Saved, String> {
        let made = self.ask(Ask::Create { vault }, item(entry).to_string().as_bytes())?;
        let id = made["id"].as_str().and_then(plain).ok_or("1Password didn't say what it saved. Look for the new item there, then try again.")?;
        Ok(Saved { vault: vault.clone(), id: id.into() })
    }

    /// Reads the item from 1Password and compares.
    pub(super) fn compare(&self, saved: &Saved, entry: &Entry) -> Result<Record, String> {
        let item = match self.ask(Ask::Item { vault: &saved.vault, id: &saved.id }, b"") {
            Err(Failure::Gone) => return Ok(Record::Gone),
            other => other?,
        };
        // An item in the archive is on its way out.
        if item["state"] == "ARCHIVED" {
            return Ok(Record::Gone);
        }
        let holds = |(kind, value): &(Kind, String)| item["fields"].as_array().into_iter().flatten().any(|f| f["type"] == form(*kind) && f["value"] == value.as_str());
        let same = entry.parts.iter().all(holds);
        Ok(if same { Record::Same } else { Record::Different })
    }
}

/// How 1Password shows a part.
fn form(kind: Kind) -> &'static str {
    if kind.is_secret() { "CONCEALED" } else { "STRING" }
}

fn item(entry: &Entry) -> Value {
    let note = "Mail Tidy found this in a contact and saved it here.";
    let mut fields = vec![json!({ "id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain", "value": note })];
    // A Login has one place for each of these, which 1Password fills in on websites.
    let first = |kind| entry.parts.iter().position(|(k, _)| *k == kind);
    let (username, password) = (first(Kind::Username), first(Kind::Password));
    for (i, (kind, value)) in entry.parts.iter().enumerate() {
        let label = if *kind == Kind::Pin { "PIN".to_string() } else { kind.name().to_lowercase() };
        fields.push(if Some(i) == username {
            json!({ "id": "username", "type": form(*kind), "purpose": "USERNAME", "label": label, "value": value })
        } else if Some(i) == password {
            json!({ "id": "password", "type": form(*kind), "purpose": "PASSWORD", "label": label, "value": value })
        } else {
            json!({ "id": format!("part{}", i + 1), "type": form(*kind), "label": label, "value": value })
        });
    }
    let category = if username.or(password).is_some() { "LOGIN" } else { "SECURE_NOTE" };
    json!({ "title": entry.title, "category": category, "tags": [TAG], "fields": fields })
}

/// Where `op` is. An app that wasn't started from a terminal doesn't get its
/// `PATH`, so the usual places come first.
fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "op.exe" } else { "op" };
    let mut folders: Vec<PathBuf> = if cfg!(windows) {
        let below = |variable: &str, rest: &str| std::env::var_os(variable).map(|folder| Path::new(&folder).join(rest));
        [below("ProgramFiles", "1Password CLI"), below("LOCALAPPDATA", "Microsoft/WinGet/Links")].into_iter().flatten().collect()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from).into()
    };
    folders.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    folders.into_iter().filter(|folder| folder.is_absolute()).map(|folder| folder.join(name)).find(|file| file.is_file())
}

struct Program(PathBuf);

impl Run for Program {
    fn run(&self, arguments: &[&str], input: &[u8]) -> Result<Vec<u8>, Failure> {
        run(&self.0, arguments, input, PATIENCE)
    }
}

fn run(program: &Path, arguments: &[&str], input: &[u8], patience: Duration) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command.spawn().map_err(|_| Failure::Missing)?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    // Each on its own thread, so that none can wait for another.
    let input = input.to_vec();
    std::thread::spawn(move || stdin.map(|mut pipe| pipe.write_all(&input)));
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
            bytes
        })
    };
    let answer = read(stdout.map(|p| Box::new(p) as _));
    let complaint = read(stderr.map(|p| Box::new(p) as _));
    let went_well = wait(&mut child, patience)?;
    if went_well {
        return answer.join().map_err(|_| Failure::Other);
    }
    Err(explain(&String::from_utf8_lossy(&complaint.join().unwrap_or_default())))
}

fn wait(child: &mut Child, patience: Duration) -> Result<bool, Failure> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if started.elapsed() < patience => std::thread::sleep(LOOK),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::TooSlow);
            }
        }
    }
}

/// Only the kind of trouble is kept, because the text can name items.
fn explain(complaint: &str) -> Failure {
    let text = complaint.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if says(&["isn't an item", "not found in vault", "no item found", "item not found"]) {
        Failure::Gone
    } else if says(&["dismissed", "declined", "denied", "cancel", "authorization timeout", "locked"]) {
        Failure::Declined
    } else if says(&["no accounts configured", "not currently signed in", "not signed in", "account is not signed in", "connecting to desktop app", "connect to the 1password"]) {
        Failure::NoAccount
    } else {
        Failure::Other
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A 1Password with one vault.
    #[derive(Default)]
    pub(crate) struct State {
        pub items: Vec<Value>,
        pub asked: Vec<String>,
        pub fail_reading: bool,
        /// Gives back something else than what was saved.
        pub spoil: bool,
    }
    impl State {
        pub(crate) fn shared() -> Arc<Mutex<State>> {
            Default::default()
        }
    }
    struct StandIn(Arc<Mutex<State>>);
    impl Run for StandIn {
        fn run(&self, arguments: &[&str], input: &[u8]) -> Result<Vec<u8>, Failure> {
            let mut state = self.0.lock().unwrap();
            state.asked.push(arguments.join(" "));
            let answer = match arguments[..2] {
                ["account", "list"] => json!([{ "url": "my.1password.com", "email": "pat@x.example", "user_uuid": "U1", "account_uuid": "A1" }]),
                ["vault", "list"] => json!([{ "id": "v1", "name": "Private" }, { "id": "../v2", "name": "Odd" }]),
                ["item", "list"] => json!(state.items.iter().map(|i| json!({ "id": i["id"], "title": i["title"] })).collect::<Vec<_>>()),
                ["item", "create"] => {
                    let mut item: Value = serde_json::from_slice(input).unwrap();
                    item["id"] = json!(format!("i{}", state.items.len()));
                    state.items.push(item.clone());
                    json!({ "id": item["id"] })
                }
                _ if state.fail_reading => return Err(Failure::Declined),
                _ => {
                    let mut item = state.items.iter().find(|i| i["id"] == arguments[2]).ok_or(Failure::Gone)?.clone();
                    if state.spoil {
                        item["fields"][1]["value"] = json!("[concealed]");
                    }
                    item
                }
            };
            Ok(answer.to_string().into_bytes())
        }
    }
    pub(crate) fn op(state: &Arc<Mutex<State>>) -> Op {
        Op(Box::new(StandIn(state.clone())))
    }
    pub(crate) fn vault() -> Vault {
        Vault { account: "U1".into(), account_name: "pat@x.example (my.1password.com)".into(), id: "v1".into(), name: "Private".into() }
    }

    #[test]
    fn every_command_is_as_expected_and_has_no_secret() {
        let state = State::shared();
        let op = op(&state);
        assert_eq!(op.vaults().unwrap(), [vault()]);
        let one = |title: &str, value: &str| Entry { title: title.into(), parts: vec![(Kind::Pin, value.into())] };
        let entry = one("PIN from Nora", "--vault \"x\"\ttab");
        assert!(op.look_for(&vault(), &entry).unwrap().is_none());
        let saved = op.create(&vault(), &entry).unwrap();
        assert_eq!(op.compare(&saved, &entry), Ok(Record::Same));
        assert_eq!(op.compare(&saved, &one("PIN from Nora", "other")), Ok(Record::Different));
        assert!(op.look_for(&vault(), &entry).unwrap().is_some());
        let get = "item get i0 --reveal --cache=false --vault v1 --account U1 --format json";
        let list = "item list --tags Mail Tidy --vault v1 --account U1 --format json";
        assert_eq!(state.lock().unwrap().asked, [
            "account list --format json", "vault list --account U1 --format json", list,
            "item create --vault v1 --account U1 --format json -", get, get, list, get,
        ]);
        assert_eq!(state.lock().unwrap().items[0], json!({
            "title": "PIN from Nora", "category": "SECURE_NOTE", "tags": ["Mail Tidy"],
            "fields": [
                { "id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain", "value": "Mail Tidy found this in a contact and saved it here." },
                { "id": "part1", "type": "CONCEALED", "label": "PIN", "value": "--vault \"x\"\ttab" }
            ],
            "id": "i0"
        }));
        state.lock().unwrap().items[0]["state"] = json!("ARCHIVED");
        assert_eq!(op.compare(&saved, &entry), Ok(Record::Gone));
        state.lock().unwrap().items.clear();
        assert_eq!(op.compare(&saved, &entry), Ok(Record::Gone));
    }

    #[test]
    fn a_username_and_a_password_become_a_login() {
        let state = State::shared();
        let op = op(&state);
        let parts = [(Kind::Password, "one"), (Kind::Username, "nora"), (Kind::Password, "two"), (Kind::Username, "pat"), (Kind::Other, "blue")];
        let entry = |parts: &[(Kind, &str)]| Entry { title: "Nora".into(), parts: parts.iter().map(|(k, v)| (*k, v.to_string())).collect() };
        let saved = op.create(&vault(), &entry(&parts)).unwrap();
        assert_eq!(op.compare(&saved, &entry(&parts)), Ok(Record::Same));
        // Each part counts, also what kind it is.
        assert_eq!(op.compare(&saved, &entry(&[(Kind::Username, "nora"), (Kind::Password, "three")])), Ok(Record::Different));
        assert_eq!(op.compare(&saved, &entry(&[(Kind::Password, "nora")])), Ok(Record::Different));
        let item = &state.lock().unwrap().items[0];
        assert_eq!(item["category"], "LOGIN");
        assert_eq!(item["fields"].as_array().unwrap()[1..], [
            json!({ "id": "password", "type": "CONCEALED", "purpose": "PASSWORD", "label": "password", "value": "one" }),
            json!({ "id": "username", "type": "STRING", "purpose": "USERNAME", "label": "username", "value": "nora" }),
            json!({ "id": "part3", "type": "CONCEALED", "label": "password", "value": "two" }),
            json!({ "id": "part4", "type": "STRING", "label": "username", "value": "pat" }),
            json!({ "id": "part5", "type": "CONCEALED", "label": "other text", "value": "blue" }),
        ]);
    }

    #[test]
    fn complaints_become_the_apps_own_words() {
        for (text, failure) in [
            ("[ERROR] \"abc\" isn't an item in the \"Private\" vault. Specify the item with its UUID", Failure::Gone),
            ("[ERROR] error initializing client: authorization prompt dismissed, please try again", Failure::Declined),
            ("[ERROR] No accounts configured for use with 1Password CLI.", Failure::NoAccount),
            ("[ERROR] You are not currently signed in.", Failure::NoAccount),
            ("My bank", Failure::Other),
        ] {
            assert_eq!(explain(text), failure);
            assert!(!String::from(failure).contains("bank"));
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_program_gets_its_input_and_is_stopped_when_it_hangs() {
        let sh = Path::new("/bin/sh");
        let long = "x".repeat(300_000);
        assert_eq!(run(sh, &["-c", "cat"], long.as_bytes(), PATIENCE).unwrap().len(), long.len());
        assert_eq!(run(sh, &["-c", "echo 'no accounts configured' >&2; exit 1"], b"", PATIENCE), Err(Failure::NoAccount));
        assert_eq!(run(sh, &["-c", "exec sleep 30"], b"", Duration::from_millis(100)), Err(Failure::TooSlow));
        assert_eq!(run(Path::new("/nowhere/op"), &[], b"", PATIENCE), Err(Failure::Missing));
    }
}
