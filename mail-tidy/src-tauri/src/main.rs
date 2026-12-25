#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;

use accounts::SignIn;
use chrono::{Local, Utc};
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::overview::{self, Overview};
use mail_tidy_core::{gmail, google, jmap, marks::Mark, review::Choice, urlscan, Provider};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, State};

static CANCEL_SIGN_IN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Serialize)]
struct Progress {
    label: String,
    done: usize,
    of: usize,
}

/// Checking, connecting and disconnecting change the same files, so only one
/// may happen at a time.
#[derive(Default)]
struct Busy(Mutex<()>);

impl Busy {
    fn start(&self) -> Result<MutexGuard<'_, ()>, String> {
        match self.0.try_lock() {
            Ok(guard) => Ok(guard),
            // It guards no data that a panic could have left half changed.
            Err(TryLockError::Poisoned(e)) => Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => Err("Mail is being checked. Wait until that finishes, then try again.".into()),
        }
    }
}

/// What the window may ask about, all of it from the last overview. The window
/// only ever names a message or a site found here, so mail text that tricked it
/// still couldn't choose what gets opened or checked.
#[derive(Default)]
struct Listed(Mutex<HashMap<MessageKey, ListedMessage>>);

/// The account's id, then the message's. Two accounts can use the same message id.
type MessageKey = (String, String);

struct ListedMessage {
    web_address: String,
    sender: String,
    /// What the person may say about it.
    can_mark: bool,
    can_clear: bool,
    clears_sender: bool,
    cleared: bool,
    can_say_not_spam: bool,
    can_set_aside: bool,
    /// Each site that may be checked, with the person's own scan of it, if any.
    sites: HashMap<String, Option<String>>,
}

impl Listed {
    /// Nothing panics while holding this, so a poisoned lock still holds good data.
    fn lock(&self) -> MutexGuard<'_, HashMap<MessageKey, ListedMessage>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn replace(&self, all: Option<&Overview>) {
        let items = all.into_iter().flat_map(|a| [&a.read_known, &a.read_check, &a.read_suspicious, &a.spam_rescues, &a.set_aside, &a.likely_spam]).flatten();
        let mut listed = self.lock();
        let before = std::mem::take(&mut *listed);
        *listed = items
            .filter_map(|item| {
                let key = (item.account.clone(), item.id.clone()?);
                // Kept, so the person can still ask for their scan to be removed.
                let scan = |site: &String| before.get(&key).and_then(|m| m.sites.get(site).cloned().flatten());
                let sites = item.sites.iter().map(|s| (s.clone(), scan(s))).collect();
                let message = ListedMessage {
                    web_address: item.web_address.clone()?,
                    sender: item.from_email.clone(),
                    can_mark: item.can_mark,
                    can_clear: item.can_clear,
                    clears_sender: item.clears_sender,
                    cleared: item.cleared,
                    can_say_not_spam: item.can_say_not_spam,
                    can_set_aside: item.can_set_aside,
                    sites,
                };
                Some((key, message))
            })
            .collect();
    }
}

impl Listed {
    /// The sender of a listed message, and whether clearing it covers them too, if
    /// the window offered what is being asked for.
    fn sender_if(&self, account: &str, id: &str, offered: impl Fn(&ListedMessage) -> bool) -> Result<(String, bool), String> {
        let listed = self.lock();
        let message = listed.get(&(account.to_string(), id.to_string())).filter(|m| offered(m)).ok_or(NOT_LISTED)?;
        Ok((message.sender.clone(), message.clears_sender))
    }
}

const NOT_LISTED: &str = "That message isn't in the list any more. Check mail again.";

/// Network and password store calls block, so they run off the window's thread.
async fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "Something went wrong inside the app. Try again.".to_string())?
}

fn store(app: &AppHandle) -> Result<Store, String> {
    app.path().app_local_data_dir().map(Store::new).map_err(|e| format!("Couldn't find a place for saved data: {e}"))
}

#[tauri::command]
fn practice() -> Overview {
    overview::practice(Utc::now())
}

/// What the last checks found, without contacting any mail service. None means
/// no account is connected yet.
#[tauri::command]
async fn overview(app: AppHandle) -> Result<Option<Overview>, String> {
    background(move || {
        let all = overview::overview(&store(&app)?, Utc::now())?;
        app.state::<Listed>().replace(all.as_ref());
        Ok(all)
    })
    .await
}

/// Asks the mail service whose sign-in this is, which also proves that it works.
fn whose(store: &Store, sign_in: &SignIn) -> Result<(Account, Option<bool>), String> {
    match sign_in {
        SignIn::Fastmail(token) => {
            let client = jmap::Client::connect(token)?;
            Ok((Account::new(Provider::Fastmail, &client.username), client.read_only))
        }
        SignIn::Google(credentials) => {
            let account = |address: &str| Account::new(Provider::Gmail, address);
            let client = gmail::Client::connect(credentials.clone(), |address| store.gmail_cache(&account(address)))?;
            Ok((account(&client.address), None))
        }
    }
}

/// Saves a sign-in that works, in place of any older one for the same account.
fn connect(store: &Store, sign_in: &SignIn) -> Result<Connected, String> {
    let (account, read_only) = whose(store, sign_in)?;
    accounts::save(&account, sign_in)?;
    if account.provider == Provider::Gmail {
        store.take_over_old_gmail_cache(&account)?;
    }
    store.add(&account)?;
    accounts::forget_old(account.provider)?;
    Ok(Connected { account: account.id(), read_only })
}

#[derive(Serialize)]
struct Connected {
    account: String,
    /// Whether the mail service calls the sign-in read-only, if it says.
    read_only: Option<bool>,
}

/// Adds the sign-in saved by a version that could only keep one.
#[tauri::command]
async fn carry_over(app: AppHandle) -> Result<(), String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        for provider in [Provider::Gmail, Provider::Fastmail] {
            if let Some(old) = accounts::load_old(provider)? {
                connect(&store(&app)?, &old)?;
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn connect_fastmail(app: AppHandle, token: String) -> Result<Connected, String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        connect(&store(&app)?, &SignIn::Fastmail(token.trim().to_string()))
    })
    .await
}

/// Opens Google's sign-in in the browser and waits for the answer.
#[tauri::command]
async fn connect_gmail(app: AppHandle, client_file: String) -> Result<Connected, String> {
    CANCEL_SIGN_IN.store(false, Ordering::SeqCst);
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let show = |url: &str| {
            // The dashboard offers the link too, in case no browser opens.
            let _ = app.emit("sign-in-link", url);
            let _ = open::that_detached(url);
        };
        let credentials = google::sign_in(&client_file, show, || CANCEL_SIGN_IN.load(Ordering::SeqCst))?;
        connect(&store(&app)?, &SignIn::Google(credentials))
    })
    .await
}

#[tauri::command]
fn cancel_sign_in() {
    CANCEL_SIGN_IN.store(true, Ordering::SeqCst);
}

/// Opens a listed message in Fastmail or Gmail, in the browser.
#[tauri::command]
fn open_message(listed: State<Listed>, account: String, id: String) -> Result<(), String> {
    let address = listed.lock().get(&(account, id)).map(|m| m.web_address.clone()).ok_or(NOT_LISTED)?;
    open_page(&address)
}

/// Marks the sender of a listed message as known.
#[tauri::command]
async fn mark_known(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let (sender, _) = app.state::<Listed>().sender_if(&account, &id, |m| m.can_mark)?;
        store(&app)?.mark_sender(Mark::Known, &sender)
    })
    .await
}

/// Never lists this sender as spam again.
#[tauri::command]
async fn mark_not_spam(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let (sender, _) = app.state::<Listed>().sender_if(&account, &id, |m| m.can_say_not_spam)?;
        store(&app)?.mark_sender(Mark::NotSpam, &sender)
    })
    .await
}

/// Takes a message off the possible scams, and its sender too where that is safe.
#[tauri::command]
async fn mark_not_scam(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let (sender, clears_sender) = app.state::<Listed>().sender_if(&account, &id, |m| m.can_clear)?;
        store(&app)?.mark_not_scam(&account, &id, clears_sender.then_some(sender.as_str()))
    })
    .await
}

#[tauri::command]
async fn unmark_not_scam(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let (sender, _) = app.state::<Listed>().sender_if(&account, &id, |m| m.cleared)?;
        store(&app)?.unmark_not_scam(&account, &id, &sender)
    })
    .await
}

/// Says she is done with a listed message, wants it tomorrow, or wants it back.
/// This changes only what the app lists, never the mail.
#[tauri::command]
async fn set_aside(app: AppHandle, account: String, id: String, choice: Choice) -> Result<(), String> {
    background(move || {
        app.state::<Listed>().sender_if(&account, &id, |m| m.can_set_aside)?;
        store(&app)?.set_aside(&account, &id, choice.at(Local::now()))
    })
    .await
}

/// Takes an address from the window, since it can only remove a mark.
#[tauri::command]
async fn unmark_sender(app: AppHandle, mark: Mark, email: String) -> Result<(), String> {
    background(move || store(&app)?.unmark_sender(mark, &email)).await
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

#[tauri::command]
async fn remove_urlscan_key() -> Result<(), String> {
    background(accounts::remove_urlscan_key).await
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
async fn check_site(app: AppHandle, account: String, id: String, site: String) -> Result<SiteCheck, String> {
    background(move || {
        let key = (account, id);
        let listed = app.state::<Listed>();
        if !listed.lock().get(&key).is_some_and(|m| m.sites.contains_key(&site)) {
            return Err(NOT_LISTED.into());
        }
        let api_key = accounts::urlscan_key()?.ok_or("Add a URLScan API key first.")?;
        let checked = urlscan::Client::new(&api_key)?.check(&site);
        let own_scan = checked.own_scan.is_some();
        if let Some(scan) = listed.lock().get_mut(&key).and_then(|m| m.sites.get_mut(&site)) {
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
fn open_scan(listed: State<Listed>, account: String, id: String, site: String) -> Result<(), String> {
    let scan = listed.lock().get(&(account, id)).and_then(|m| m.sites.get(&site).cloned().flatten()).ok_or(NOT_LISTED)?;
    open_page(&urlscan::scan_page(&scan))
}

/// Removes an account's sign-in and everything saved from it. With the last one
/// go the URLScan key and the senders marked as known.
#[tauri::command]
async fn disconnect(app: AppHandle, account: String) -> Result<(), String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        accounts::forget(&account)?;
        if store.list()?.len() == 1 {
            accounts::remove_urlscan_key()?;
        }
        store.remove(&account)
    })
    .await
}

/// Reads the account's mail and saves what was found, for `overview`.
#[tauri::command]
async fn check_account(app: AppHandle, account: String, limit: usize) -> Result<(), String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        let others = store.people_elsewhere(&account)?;
        let limit = limit.clamp(100, 50_000);
        let progress = |label: &str, done, of| {
            let _ = app.emit("scan-progress", Progress { label: label.into(), done, of });
        };
        let mailbox = match accounts::load(&account)? {
            SignIn::Fastmail(token) => jmap::Client::connect(&token)?.scan(limit, &others, progress)?,
            SignIn::Google(c) => gmail::Client::connect(c, |_| store.gmail_cache(&account))?.scan(limit, &others, progress)?,
        };
        store.save_mailbox(&account, mailbox, Utc::now())
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .manage(Listed::default())
        .manage(Busy::default())
        // An empty window is white, which would flash before a dark page.
        .on_page_load(|webview, page| {
            if page.event() == PageLoadEvent::Finished {
                let _ = webview.window().show();
            }
        })
        .invoke_handler(tauri::generate_handler![
            practice,
            overview,
            carry_over,
            connect_fastmail,
            connect_gmail,
            cancel_sign_in,
            open_message,
            mark_known,
            mark_not_spam,
            mark_not_scam,
            unmark_not_scam,
            unmark_sender,
            set_aside,
            has_urlscan_key,
            save_urlscan_key,
            remove_urlscan_key,
            check_site,
            open_scan,
            disconnect,
            check_account
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mail Tidy");
}
