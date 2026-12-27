//! New versions of the app itself, from its releases on GitHub. Bringing mail up to date is
//! in the core.
//!
//! The updater installs only what was signed with the key whose public half is in
//! `tauri.conf.json`. The window can ask to look and to install. It never says what or from
//! where.

use crate::{ai, background, open_page, store, Busy};
use chrono::{DateTime, Utc};
use mail_tidy_core::app_updates::AppUpdates;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;
use tauri::utils::config::BundleType;
use tauri::utils::platform::bundle_type;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const DOWNLOADS: &str = "https://github.com/WiseGuru/Tidy-Your-Mail/releases/latest";
/// Starting the app and its first look for mail go first.
const FIRST_LOOK: Duration = Duration::from_secs(30);
/// How often it sees whether a day has passed. Also how soon it tries again without internet.
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);
const ANSWER: Duration = Duration::from_secs(30);
const DOWNLOAD: Duration = Duration::from_secs(30 * 60);
const FAILED: &str = "Couldn't install the new version. This one still works. You can also get the new one from the download page.";

#[derive(Default)]
pub struct Updates {
    ready: Mutex<Option<Ready>>,
    /// Held while looking, downloading or installing.
    working: Mutex<()>,
}

/// Downloaded, and waiting on disk. Its signature is checked again when it is installed.
struct Ready {
    update: Update,
    file: PathBuf,
}

/// What the window shows.
#[derive(Clone, Serialize)]
pub struct State {
    version: String,
    /// Not for a copy that someone built without a package, or for testing.
    can_update: bool,
    automatic: bool,
    ready: Option<String>,
    /// Linux packages are installed by the system, which asks for a password.
    asks_password: bool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn can_update() -> bool {
    !cfg!(debug_assertions) && bundle_type().is_some()
}

fn is_system_package() -> bool {
    matches!(bundle_type(), Some(BundleType::Deb | BundleType::Rpm))
}

fn state(app: &AppHandle) -> Result<State, String> {
    Ok(State {
        version: app.package_info().version.to_string(),
        can_update: can_update(),
        automatic: store(app)?.app_updates()?.automatic,
        ready: lock(&app.state::<Updates>().ready).as_ref().map(|r| r.update.version.clone()),
        asks_password: is_system_package(),
    })
}

/// Looks for new versions for as long as the app runs, while the person wants that.
pub fn start(app: &AppHandle) {
    if !can_update() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_LOOK);
        let mut last: Option<DateTime<Utc>> = None;
        loop {
            // If the choice can't be read, it may have been no.
            if store(&app).and_then(|s| s.app_updates()).is_ok_and(|u| u.is_due(last, Utc::now())) && look(&app).is_ok() {
                last = Some(Utc::now());
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    });
}

/// Downloads a newer version if there is one, and tells the window.
fn look(app: &AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let _working = match updates.working.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return Err("The app is already getting a new version.".into()),
    };
    let unreachable = |_| "Couldn't look for a new version. Check your internet connection, then try again.".to_string();
    let updater = app.updater_builder().timeout(ANSWER).build().map_err(unreachable)?;
    let Some(mut update) = tauri::async_runtime::block_on(updater.check()).map_err(unreachable)? else { return Ok(()) };
    if lock(&updates.ready).as_ref().is_some_and(|r| r.update.version == update.version) {
        return Ok(());
    }
    update.timeout = Some(DOWNLOAD);
    // This checks the signature too.
    let bytes = tauri::async_runtime::block_on(update.download(|_, _| {}, || {})).map_err(|_| "Couldn't download the new version. Try again later.")?;
    let unsaved = |_| "Couldn't save the new version. Your disk may be full.".to_string();
    let folder = app.path().app_cache_dir().map_err(|_| "Couldn't find a place for the new version.")?;
    fs::create_dir_all(&folder).map_err(unsaved)?;
    let file = folder.join("new-version");
    fs::write(&file, bytes).map_err(unsaved)?;
    *lock(&updates.ready) = Some(Ready { update, file });
    let _ = app.emit("update-ready", state(app)?);
    Ok(())
}

impl Ready {
    fn install(&self) -> Result<(), String> {
        let bytes = fs::read(&self.file).map_err(|_| "The new version is gone from this computer. Check for updates again.")?;
        self.update.install(bytes).map_err(|_| FAILED)?;
        let _ = fs::remove_file(&self.file);
        Ok(())
    }
}

/// Installs a version that is waiting, for someone who quits. Never one that needs a
/// password: someone who quits shouldn't be asked anything.
pub fn on_quit(app: &AppHandle) {
    let updates = app.state::<Updates>();
    // Taken, so that it isn't installed twice. After the button, nothing is left here.
    let Some(ready) = lock(&updates.ready).take() else { return };
    let Ok(store) = store(app) else { return };
    let version = &ready.update.version;
    if is_system_package() || !can_replace(app) || !store.app_updates().is_ok_and(|u| u.may_install_on_quit(version)) {
        return;
    }
    // Before trying, in case it ends badly.
    if store.change_app_updates(|u| u.tried = Some(version.clone())).is_ok() {
        let _ = ready.install();
    }
}

/// Whether this person may replace the app where it is.
fn can_replace(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    let installed = { let _ = app; bundle_of(&std::env::current_exe().unwrap_or_default()) };
    #[cfg(target_os = "linux")]
    let installed = app.env().appimage.map(PathBuf::from);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let installed: Option<PathBuf> = { let _ = app; None };
    installed.is_some_and(|place| may_write(&place) && place.parent().is_some_and(may_write))
}

/// `Mail Tidy.app`, for the program in its `Contents/MacOS`.
#[cfg(target_os = "macos")]
fn bundle_of(program: &Path) -> Option<PathBuf> {
    program.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

#[cfg(unix)]
fn may_write(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: `path` ends with a zero byte and is only read.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn may_write(_: &Path) -> bool {
    false
}

#[tauri::command]
pub async fn update_state(app: AppHandle) -> Result<State, String> {
    background(move || state(&app)).await
}

#[tauri::command]
pub async fn save_update_choice(app: AppHandle, automatic: bool) -> Result<(), String> {
    background(move || store(&app)?.change_app_updates(|u: &mut AppUpdates| u.automatic = automatic)).await
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<State, String> {
    background(move || {
        if !can_update() {
            return Err("This copy of the app can't update itself.".into());
        }
        look(&app)?;
        state(&app)
    })
    .await
}

/// Installs the version that is waiting, and starts it.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    background(move || {
        // Nothing that changes mail or saved files may be cut off, and a model that is
        // running belongs to the version that goes.
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let reader = app.state::<ai::Reader>();
        let _reading = reader.interrupt();
        let updates = app.state::<Updates>();
        let _working = lock(&updates.working);
        let ready = lock(&updates.ready).take().ok_or("No new version is waiting. Check for updates again.")?;
        if let Err(why) = ready.install() {
            // It can be tried again if it is still there.
            if ready.file.exists() {
                *lock(&updates.ready) = Some(ready);
            }
            return Err(why);
        }
        app.restart()
    })
    .await
}

#[tauri::command]
pub fn open_downloads() -> Result<(), String> {
    open_page(DOWNLOADS)
}
