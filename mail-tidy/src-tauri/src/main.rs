#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;

use accounts::Account;
use chrono::Utc;
use mail_tidy_core::{analyze::analyze, gmail, google, jmap, known_senders, sample, urlscan, Report};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State};

static CANCEL_SIGN_IN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Serialize)]
struct Progress {
    label: String,
    done: usize,
    of: usize,
}

/// What the window may ask about, all of it from the last report. The window
/// only ever names a message or a site found here, so mail text that tricked it
/// still couldn't choose what gets opened or checked.
#[derive(Default)]
struct Listed(Mutex<HashMap<String, ListedMessage>>);

struct ListedMessage {
    web_address: String,
    /// The sender, if the person may mark them as known.
    can_mark: Option<String>,
    /// Each site that may be checked, with the person's own scan of it, if any.
    sites: HashMap<String, Option<String>>,
}

impl Listed {
    /// Nothing panics while holding this, so a poisoned lock still holds good data.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, ListedMessage>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn replace(&self, report: Option<&Report>) {
        let items = report.into_iter().flat_map(|r| [&r.read_known, &r.read_check, &r.read_suspicious, &r.spam_rescues, &r.likely_spam]).flatten();
        *self.lock() = items
            .filter_map(|item| {
                let sites = item.sites.iter().map(|s| (s.clone(), None)).collect();
                let can_mark = item.can_mark.then(|| item.from_email.clone());
                Some((item.id.clone()?, ListedMessage { web_address: item.web_address.clone()?, can_mark, sites }))
            })
            .collect();
    }
}

const NOT_LISTED: &str = "That message isn't in the list any more. Check mail again.";

/// Network and password store calls block, so they run off the window's thread.
async fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "Something went wrong inside the app. Try again.".to_string())?
}

/// Senders, subjects and previews already read from Gmail, and which senders were written to.
fn gmail_cache(app: &AppHandle) -> Result<PathBuf, String> {
    data_file(app, "gmail-cache.json")
}

/// Addresses the person marked as known.
fn known_senders_file(app: &AppHandle) -> Result<PathBuf, String> {
    data_file(app, "known-senders.json")
}

fn data_file(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| format!("Couldn't find a place for saved data: {e}"))?;
    Ok(dir.join(name))
}

#[tauri::command]
fn sample_report() -> Report {
    let now = Utc::now();
    analyze(&sample::mailbox(now), now, true)
}

/// Checks the token with Fastmail first, so a bad one is never saved. Returns
/// whether Fastmail calls the token read-only, if it says.
#[tauri::command]
async fn connect_fastmail(token: String) -> Result<Option<bool>, String> {
    background(move || {
        let client = jmap::Client::connect(&token)?;
        accounts::save(&Account::Fastmail(token.trim().to_string()))?;
        Ok(client.read_only)
    })
    .await
}

/// Opens Google's sign-in in the browser and waits for the answer.
#[tauri::command]
async fn connect_gmail(app: AppHandle, client_file: String) -> Result<(), String> {
    CANCEL_SIGN_IN.store(false, Ordering::SeqCst);
    background(move || {
        let show = |url: &str| {
            // The dashboard offers the link too, in case no browser opens.
            let _ = app.emit("sign-in-link", url);
            let _ = open::that_detached(url);
        };
        let credentials = google::sign_in(&client_file, show, || CANCEL_SIGN_IN.load(Ordering::SeqCst))?;
        gmail::Client::connect(credentials.clone(), &gmail_cache(&app)?)?;
        accounts::save(&Account::Google(credentials))
    })
    .await
}

#[tauri::command]
fn cancel_sign_in() {
    CANCEL_SIGN_IN.store(true, Ordering::SeqCst);
}

/// Opens a listed message in Fastmail or Gmail, in the browser.
#[tauri::command]
fn open_message(listed: State<Listed>, id: String) -> Result<(), String> {
    let address = listed.lock().get(&id).map(|m| m.web_address.clone()).ok_or(NOT_LISTED)?;
    open_page(&address)
}

/// Marks the sender of a listed message as known, from the next scan on.
#[tauri::command]
async fn mark_known(app: AppHandle, id: String) -> Result<(), String> {
    background(move || {
        let sender = app.state::<Listed>().lock().get(&id).and_then(|m| m.can_mark.clone()).ok_or(NOT_LISTED)?;
        known_senders::mark(&known_senders_file(&app)?, &sender)
    })
    .await
}

/// Takes an address from the window, since it can only remove a mark.
#[tauri::command]
async fn unmark_known(app: AppHandle, email: String) -> Result<(), String> {
    background(move || known_senders::unmark(&known_senders_file(&app)?, &email)).await
}

fn open_page(address: &str) -> Result<(), String> {
    open::that_detached(address).map_err(|_| "Couldn't open your browser.".to_string())
}

#[tauri::command]
async fn has_urlscan_key() -> Result<bool, String> {
    background(|| Ok(accounts::urlscan_key()?.is_some())).await
}

/// Checks the key with URLScan first, so a bad one is never saved.
#[tauri::command]
async fn save_urlscan_key(key: String) -> Result<(), String> {
    background(move || {
        urlscan::Client::new(&key)?.private_scans_left()?;
        accounts::save_urlscan_key(key.trim())
    })
    .await
}

#[derive(Serialize)]
struct SiteCheck {
    finding: Option<urlscan::Finding>,
    problem: Option<String>,
    /// The person has a scan at URLScan that they may want removed.
    own_scan: bool,
}

/// Asks URLScan about a site that a listed message links to. The window asks the
/// person first, every time.
#[tauri::command]
async fn check_site(app: AppHandle, id: String, site: String) -> Result<SiteCheck, String> {
    background(move || {
        let listed = app.state::<Listed>();
        if !listed.lock().get(&id).is_some_and(|m| m.sites.contains_key(&site)) {
            return Err(NOT_LISTED.into());
        }
        let key = accounts::urlscan_key()?.ok_or("Add a URLScan API key first.")?;
        let checked = urlscan::Client::new(&key)?.check(&site);
        let own_scan = checked.own_scan.is_some();
        if let Some(scan) = listed.lock().get_mut(&id).and_then(|m| m.sites.get_mut(&site)) {
            *scan = checked.own_scan;
        }
        let (finding, problem) = match checked.finding {
            Ok(finding) => (Some(finding), None),
            Err(why) => (None, Some(why)),
        };
        Ok(SiteCheck { finding, problem, own_scan })
    })
    .await
}

/// Opens the person's scan at URLScan, where they can ask for it to be removed.
#[tauri::command]
fn open_scan(listed: State<Listed>, id: String, site: String) -> Result<(), String> {
    let scan = listed.lock().get(&id).and_then(|m| m.sites.get(&site).cloned().flatten()).ok_or(NOT_LISTED)?;
    open_page(&urlscan::scan_page(&scan))
}

/// Removes the sign-ins and everything saved from the mailbox.
#[tauri::command]
async fn disconnect(app: AppHandle) -> Result<(), String> {
    background(move || {
        app.state::<Listed>().replace(None);
        for file in [gmail_cache(&app)?, known_senders_file(&app)?] {
            if file.exists() {
                std::fs::remove_file(&file).map_err(|e| format!("Couldn't delete the saved mail details: {e}"))?;
            }
        }
        accounts::forget()
    })
    .await
}

/// None means no account is connected yet.
#[tauri::command]
async fn scan(app: AppHandle, limit: usize) -> Result<Option<Report>, String> {
    background(move || {
        let Some(account) = accounts::load()? else { return Ok(None) };
        let limit = limit.clamp(100, 50_000);
        let progress = |label: &str, done, of| {
            let _ = app.emit("scan-progress", Progress { label: label.into(), done, of });
        };
        let mut mailbox = match account {
            Account::Fastmail(token) => jmap::Client::connect(&token)?.scan(limit, progress)?,
            Account::Google(c) => gmail::Client::connect(c, &gmail_cache(&app)?)?.scan(limit, progress)?,
        };
        match known_senders::load(&known_senders_file(&app)?) {
            Ok(marked) => mailbox.people.marked = marked,
            Err(why) => mailbox.notices.push(why),
        }
        let report = analyze(&mailbox, Utc::now(), false);
        app.state::<Listed>().replace(Some(&report));
        Ok(Some(report))
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .manage(Listed::default())
        .invoke_handler(tauri::generate_handler![
            sample_report,
            connect_fastmail,
            connect_gmail,
            cancel_sign_in,
            open_message,
            mark_known,
            unmark_known,
            has_urlscan_key,
            save_urlscan_key,
            check_site,
            open_scan,
            disconnect,
            scan
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mail Tidy");
}
