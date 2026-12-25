//! The window's side of the setup file: saving one, and opening one from another
//! computer. The window never gives a path, and learns what is in a file only as
//! counts and addresses. Sign-ins and keys stay here.

use crate::accounts::{self, SignIn};
use crate::{ai, background, start_changes, store, try_urlscan_key, whose, Busy};
use chrono::Utc;
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::setup::{self, Secrets, Setup, Summary, WindowSettings};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

const ENDING: &str = "mailtidy";

/// The file being opened, until the person uses it or closes the dialog.
#[derive(Default)]
pub struct Opened(Mutex<Stage>);

#[derive(Default)]
enum Stage {
    #[default]
    Nothing,
    Picked(Vec<u8>),
    Read(Box<Setup>),
}

impl Opened {
    fn lock(&self) -> MutexGuard<'_, Stage> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn collect_secrets(store: &Store) -> Result<Secrets, String> {
    let mut secrets = Secrets { urlscan: accounts::urlscan_key()?, ai: ai::remote(store)?, ..Default::default() };
    for account in store.list()? {
        let (reading, changing) = accounts::secrets(&account)?;
        secrets.reading.extend(reading.map(|s| (account.id(), s)));
        secrets.changing.extend(changing.map(|s| (account.id(), s)));
    }
    Ok(secrets)
}

/// Asks where to save the setup, and saves it there. Returns the file's name, or
/// None if the person didn't choose a place.
#[tauri::command]
pub async fn save_setup(app: AppHandle, password: String, with_sign_ins: bool, window: WindowSettings) -> Result<Option<String>, String> {
    background(move || {
        setup::check_password(&password)?;
        let store = store(&app)?;
        let secrets = with_sign_ins.then(|| collect_secrets(&store)).transpose()?;
        let setup = store.collect_setup(window, secrets, Utc::now())?;
        let picked = app.dialog().file().set_title("Save your setup").set_file_name(format!("Mail Tidy setup.{ENDING}")).add_filter("Mail Tidy setup", &[ENDING]).blocking_save_file();
        let Some(file) = picked else { return Ok(None) };
        let path = with_ending(file.into_path().map_err(|e| format!("Couldn't use that place: {e}"))?)?;
        setup.save(&path, &password)?;
        Ok(Some(path.file_name().unwrap_or_default().to_string_lossy().into_owned()))
    })
    .await
}

/// Some systems leave the ending off. The person wasn't asked about replacing the
/// file with the longer name, so that one is never replaced.
fn with_ending(path: PathBuf) -> Result<PathBuf, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ENDING)) {
        return Ok(path);
    }
    let mut longer = path.into_os_string();
    longer.push(format!(".{ENDING}"));
    let longer = PathBuf::from(longer);
    if longer.exists() {
        return Err("There is already a file with that name. Choose another name.".into());
    }
    Ok(longer)
}

/// Lets the person pick a setup file. Returns its name, or None if they didn't.
#[tauri::command]
pub async fn choose_setup_file(app: AppHandle) -> Result<Option<String>, String> {
    background(move || {
        let Some(file) = app.dialog().file().set_title("Open a setup file").add_filter("Mail Tidy setup", &[ENDING]).blocking_pick_file() else { return Ok(None) };
        let path = file.into_path().map_err(|e| format!("Couldn't use that file: {e}"))?;
        *app.state::<Opened>().lock() = Stage::Picked(setup::read_file(&path)?);
        Ok(Some(path.file_name().unwrap_or_default().to_string_lossy().into_owned()))
    })
    .await
}

/// Says what the picked file holds. Nothing is used yet.
#[tauri::command]
pub async fn read_setup(app: AppHandle, password: String) -> Result<Summary, String> {
    background(move || {
        let opened = app.state::<Opened>();
        let mut stage = opened.lock();
        let Stage::Picked(file) = &*stage else { return Err("Choose a setup file first.".into()) };
        let setup = Setup::open(file, &password)?;
        let summary = setup.summary();
        *stage = Stage::Read(Box::new(setup));
        Ok(summary)
    })
    .await
}

/// Off the window's thread, because reading a file holds the lock for a moment.
#[tauri::command]
pub async fn forget_setup(app: AppHandle) -> Result<(), String> {
    background(move || {
        *app.state::<Opened>().lock() = Stage::Nothing;
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct Used {
    window: WindowSettings,
    /// What couldn't be used, and why.
    problems: Vec<String>,
}

/// Adds the setup to this computer. A sign-in or key that is already here stays,
/// and one from the file is saved only if it works. `agreed_to_ai` is the person's
/// yes to sending mail to the service that `read_setup` named.
#[tauri::command]
pub async fn use_setup(app: AppHandle, agreed_to_ai: bool) -> Result<Used, String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let reader = app.state::<ai::Reader>();
        let _reading = reader.interrupt();
        let opened = app.state::<Opened>();
        let mut stage = opened.lock();
        let Stage::Read(setup) = &*stage else { return Err("Open a setup file first.".into()) };
        let store = store(&app)?;
        store.add_setup(setup)?;

        let mut problems = Vec::new();
        let mut note = |what: &str, done: Result<(), String>| {
            if let Err(why) = done {
                problems.push(format!("{what}: {why}"));
            }
        };
        if let Some(secrets) = &setup.secrets {
            for account in &setup.accounts {
                note(&account.address, add_sign_ins(&app, &store, account, secrets));
            }
            if let Some(key) = &secrets.urlscan {
                note("URLScan key", add_urlscan_key(key));
            }
            if let Some(ai) = secrets.ai.as_ref().filter(|_| agreed_to_ai) {
                note("AI reading", ai::use_remote(&store, ai));
            }
        }
        let window = setup.window.clone();
        *stage = Stage::Nothing;
        Ok(Used { window, problems })
    })
    .await
}

fn add_sign_ins(app: &AppHandle, store: &Store, account: &Account, secrets: &Secrets) -> Result<(), String> {
    let (reading, _) = accounts::secrets(account)?;
    if let Some(secret) = secrets.reading.get(&account.id()).filter(|_| reading.is_none()) {
        let sign_in = SignIn::read(account.provider, secret.clone())?;
        let (owner, _) = whose(store, &sign_in)?;
        if owner != *account {
            return Err("The sign-in in the file is for another account, so it wasn't used.".into());
        }
        accounts::save(account, &sign_in)?;
    }
    if let Some(secret) = secrets.changing.get(&account.id()).filter(|_| !store.filing(account).is_ok_and(|f| f.allowed)) {
        start_changes(app, store, account, &SignIn::read(account.provider, secret.clone())?)?;
    }
    Ok(())
}

fn add_urlscan_key(key: &str) -> Result<(), String> {
    if accounts::urlscan_key()?.is_some() { Ok(()) } else { try_urlscan_key(key) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_ending_is_added_without_replacing_a_file() {
        let folder = std::env::temp_dir().join(format!("mail-tidy-ending-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let named = |name: &str| with_ending(folder.join(name)).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(named("a.mailtidy").unwrap(), "a.mailtidy");
        assert_eq!(named("My setup 1.2").unwrap(), "My setup 1.2.mailtidy");
        std::fs::write(folder.join("b.mailtidy"), "").unwrap();
        assert!(named("b").is_err() && named("b.mailtidy").is_ok());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
