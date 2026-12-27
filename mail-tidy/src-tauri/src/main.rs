#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod ai;
mod app_update;
mod contacts;
mod live;
mod setup;
mod window;

use accounts::{ICloudSignIn, SignIn};
use chrono::{DateTime, Local, Utc};
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::ai::engine;
use mail_tidy_core::custom_rules::CustomRule;
use mail_tidy_core::flags::Flag;
use mail_tidy_core::filing::{self, Filed, FolderChoice, Layout, Place, Put, Service};
use mail_tidy_core::moved::Followed;
use mail_tidy_core::overview::{self, Overview};
use mail_tidy_core::review::{Change, Choice};
use mail_tidy_core::update::Reach;
use mail_tidy_core::{gmail, google, icloud, jmap, marks::Mark, problem::Problem, urlscan, Provider};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use tauri::webview::PageLoadEvent;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use window::{main_window_is_shown, notify};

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
    /// For what the person asked for. Receiving new mail takes a moment, so that is waited for.
    fn start(&self) -> Result<MutexGuard<'_, ()>, String> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match self.0.try_lock() {
                Ok(guard) => return Ok(guard),
                // It guards no data that a panic could have left half changed.
                Err(TryLockError::Poisoned(e)) => return Ok(e.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
                Err(TryLockError::WouldBlock) => return Err("Mail is being checked. Wait until that finishes, then try again.".into()),
            }
        }
    }

    /// For what happens by itself, however long that takes.
    fn wait(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Connections that can change mail, by account id. Kept between changes, so that
/// clearing several messages doesn't sign in for each one.
#[derive(Default)]
struct Changers(Mutex<HashMap<String, Box<dyn Service>>>);

impl Changers {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Box<dyn Service>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does one thing in the mail service, if the person allowed changes there. A
    /// connection that failed isn't used again.
    fn with<T>(&self, store: &Store, account: &Account, work: impl FnOnce(&mut dyn Service) -> Result<T, Problem>) -> Result<T, String> {
        if !store.filing(account)?.allowed {
            return Err("The app isn't allowed to change this account's mail. Allow it in Settings.".into());
        }
        let kept = self.lock().remove(&account.id());
        let mut service = match kept {
            Some(service) => service,
            None => changer(account, accounts::load_changing(account)?).map_err(|e| match account.provider {
                Provider::ICloud => e,
                _ => format!("{e} If the second sign-in has ended, open File and mark mail in Settings, stop changes and allow them again."),
            })?,
        };
        let done = work(&mut Followed::new(service.as_mut(), store, account))?;
        self.lock().insert(account.id(), service);
        Ok(done)
    }
}

/// Fails unless the sign-in is for this account.
fn changer(account: &Account, sign_in: SignIn) -> Result<Box<dyn Service>, String> {
    Ok(match sign_in {
        SignIn::Fastmail(token) => Box::new(jmap::Changer::connect(&token, &account.address)?),
        SignIn::Google(credentials) => Box::new(gmail::Changer::connect(credentials, &account.address)?),
        SignIn::ICloud(s) => Box::new(icloud::Changer::connect(&s.address, &s.password)?),
    })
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
    can_say_real: bool,
    clears_sender: bool,
    scam_covers_sender: bool,
    flag_covers_sender: bool,
    scam_sites: Vec<String>,
    cleared: bool,
    can_say_not_spam: bool,
    can_set_aside: bool,
    can_file: bool,
    can_trash: bool,
    can_rescue: bool,
    received_at: DateTime<Utc>,
    /// Each site that may be checked, with the person's own scan of it, if any.
    sites: HashMap<String, Option<String>>,
}

impl Listed {
    /// Nothing panics while holding this, so a poisoned lock still holds good data.
    fn lock(&self) -> MutexGuard<'_, HashMap<MessageKey, ListedMessage>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn replace(&self, all: Option<&Overview>) {
        let items = all.into_iter().flat_map(|a| [&a.read_known, &a.read_urgent, &a.read_services, &a.read_check, &a.read_unverified, &a.read_suspicious, &a.spam_rescues, &a.set_aside, &a.likely_spam, &a.ads_by_rule, &a.new_list_mail]).flatten();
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
                    can_say_real: item.can_say_real,
                    clears_sender: item.clears_sender,
                    scam_covers_sender: item.scam_covers_sender,
                    flag_covers_sender: item.flag_covers_sender,
                    scam_sites: item.scam_sites.clone(),
                    cleared: item.cleared,
                    can_say_not_spam: item.can_say_not_spam,
                    can_set_aside: item.can_set_aside,
                    can_file: item.can_file,
                    can_trash: item.can_trash,
                    can_rescue: item.can_rescue,
                    received_at: item.received_at,
                    sites,
                };
                Some((key, message))
            })
            .collect();
    }
}

impl Listed {
    /// What `get` finds in a listed message. None from it means that the window
    /// didn't offer what is being asked for.
    fn about<T>(&self, account: &str, id: &str, get: impl FnOnce(&ListedMessage) -> Option<T>) -> Result<T, String> {
        let listed = self.lock();
        Ok(listed.get(&(account.to_string(), id.to_string())).and_then(get).ok_or(NOT_LISTED)?)
    }

    /// The sender of a listed message, if the window offered what is being asked for.
    fn sender_if(&self, account: &str, id: &str, offered: impl Fn(&ListedMessage) -> bool) -> Result<String, String> {
        self.about(account, id, |m| offered(m).then(|| m.sender.clone()))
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
        SignIn::ICloud(s) => {
            let client = icloud::Client::connect(&s.address, &s.password)?;
            Ok((Account::new(Provider::ICloud, &client.address), None))
        }
    }
}

/// Saves a sign-in that works, in place of any older one for the same account.
fn connect(app: &AppHandle, sign_in: &SignIn) -> Result<Connected, String> {
    let store = &store(app)?;
    let (account, read_only) = whose(store, sign_in)?;
    accounts::save(&account, sign_in)?;
    if account.provider == Provider::Gmail {
        store.take_over_old_gmail_cache(&account)?;
    }
    store.add(&account)?;
    accounts::forget_old(account.provider)?;
    // It would go on with the older one.
    app.state::<live::Live>().stop(&account.id());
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
                connect(&app, &old)?;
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
        connect(&app, &SignIn::Fastmail(token.trim().to_string()))
    })
    .await
}

/// `password` is one that Apple made for a single app, not that of the Apple Account.
#[tauri::command]
async fn connect_icloud(app: AppHandle, address: String, password: String) -> Result<Connected, String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let connected = connect(&app, &SignIn::ICloud(ICloudSignIn { address, password: password.trim().to_string() }))?;
        // The one for changes still has the password from before.
        app.state::<Changers>().lock().remove(&connected.account);
        Ok(connected)
    })
    .await
}

/// The dashboard offers the link too, in case no browser opens.
fn show_sign_in(app: &AppHandle, url: &str) {
    let _ = app.emit("sign-in-link", url);
    let _ = open::that_detached(url);
}

/// Opens Google's sign-in in the browser and waits for the answer.
#[tauri::command]
async fn connect_gmail(app: AppHandle, client_file: String) -> Result<Connected, String> {
    CANCEL_SIGN_IN.store(false, Ordering::SeqCst);
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let credentials = google::sign_in(&client_file, |url| show_sign_in(&app, url), || CANCEL_SIGN_IN.load(Ordering::SeqCst))?;
        connect(&app, &SignIn::Google(credentials))
    })
    .await
}

#[tauri::command]
fn cancel_sign_in() {
    CANCEL_SIGN_IN.store(true, Ordering::SeqCst);
}

/// Opens a listed message in its mail service, in the browser. For iCloud that is
/// only the mailbox.
#[tauri::command]
fn open_message(listed: State<Listed>, account: String, id: String) -> Result<(), String> {
    let address = listed.lock().get(&(account, id)).map(|m| m.web_address.clone()).ok_or(NOT_LISTED)?;
    open_page(&address)
}

/// Marks the sender of a listed message as known.
#[tauri::command]
async fn mark_known(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let sender = app.state::<Listed>().sender_if(&account, &id, |m| m.can_mark)?;
        let store = store(&app)?;
        store.mark_sender(Mark::Known, &sender)?;
        store.forget_flags_on(&account, &id, Some(&sender))
    })
    .await
}

/// Says that a message is real, against what the app or an earlier flag says. For
/// one that looks like spam, its sender is never listed as spam again. For any
/// other, it is no longer doubted, nor is its sender where that is safe.
#[tauri::command]
async fn mark_real(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let (sender, from_spam, clears_sender) = app.state::<Listed>().about(&account, &id, |m| {
            (m.can_say_not_spam || m.can_say_real).then(|| (m.sender.clone(), m.can_say_not_spam, m.clears_sender))
        })?;
        let store = store(&app)?;
        let covered = (from_spam || clears_sender).then_some(sender.as_str());
        if from_spam {
            store.mark_sender(Mark::NotSpam, &sender)?;
        } else {
            store.mark_not_scam(&account, &id, covered)?;
        }
        store.forget_flags_on(&account, &id, covered)
    })
    .await
}

/// What a flag counts for besides its message.
#[derive(Serialize)]
struct Covered {
    /// Later mail from its sender.
    sender: bool,
    /// Other mail that leads to these.
    sites: Vec<String>,
}

/// Flags a listed message.
#[tauri::command]
async fn flag_message(app: AppHandle, account: String, id: String, flag: Flag) -> Result<Covered, String> {
    background(move || {
        let is_scam = flag == Flag::Scam;
        let (sender, sites) = app.state::<Listed>().about(&account, &id, |m| {
            let covered = if is_scam { m.scam_covers_sender } else { m.flag_covers_sender };
            Some((covered.then(|| m.sender.clone()), if is_scam { m.scam_sites.clone() } else { Vec::new() }))
        })?;
        let store = store(&app)?;
        if is_scam {
            store.flag_scam(&account, &id, sender.as_deref(), &sites)?;
        } else {
            store.flag(&account, &id, flag, sender.as_deref())?;
        }
        Ok(Covered { sender: sender.is_some(), sites })
    })
    .await
}

/// Takes a site from the window, since it can only remove one.
#[tauri::command]
async fn unflag_site(app: AppHandle, site: String) -> Result<(), String> {
    background(move || store(&app)?.unflag_site(&site)).await
}

/// Takes back the last thing said about a message: its flag, or else that it is real.
/// A flagged message may be in no list any more, and this can only remove a flag, so
/// for that it doesn't have to be listed.
#[tauri::command]
async fn remove_flag(app: AppHandle, account: String, id: String) -> Result<(), String> {
    background(move || {
        let store = store(&app)?;
        if store.unflag(&account, &id)? {
            return Ok(());
        }
        let sender = app.state::<Listed>().sender_if(&account, &id, |m| m.cleared)?;
        store.unmark_not_scam(&account, &id, &sender)
    })
    .await
}

/// Takes an address from the window, since it can only remove a flag.
#[tauri::command]
async fn unflag_sender(app: AppHandle, email: String) -> Result<(), String> {
    background(move || store(&app)?.unflag_sender(&email)).await
}

/// Says she is done with a listed message, wants it tomorrow, or wants it back.
/// The mail itself only changes when it is marked as read, or put back after
/// that or after filing. False if it had been moved since, and so was left there.
#[tauri::command]
async fn set_aside(app: AppHandle, account: String, id: String, choice: Choice) -> Result<bool, String> {
    background(move || {
        // An ad just put in Trash can go back before the lists are drawn again.
        app.state::<Listed>().sender_if(&account, &id, |m| m.can_set_aside || m.can_trash && choice == Choice::PutBack)?;
        let store = store(&app)?;
        let change = choice.change(store.state(&account, &id)?.as_ref())?;
        let changed = match change {
            Change::Nothing => true,
            Change::SetRead(read) => app.state::<Changers>().with(&store, &store.find(&account)?, |s| s.set_read(&id, read)).map(|()| true)?,
            Change::Unfile(change) => app.state::<Changers>().with(&store, &store.find(&account)?, |s| filing::unfile(s, &id, &change))?,
        };
        store.set_aside(&account, &id, choice.at(Local::now()))?;
        Ok(changed)
    })
    .await
}

#[derive(Serialize)]
struct FiledIn {
    path: String,
    made_folder: bool,
}

/// Moves a listed message in the mail service and notes where it came from, so that it
/// can go back. `offered`: the window showed the button for it.
fn move_listed(app: &AppHandle, store: &Store, account: &Account, id: &str, offered: impl Fn(&ListedMessage) -> bool, work: impl FnOnce(&mut dyn Service) -> Result<Filed, Problem>) -> Result<FiledIn, String> {
    app.state::<Listed>().sender_if(&account.id(), id, offered)?;
    // Refused if it was already changed: moving it again would lose where it came from.
    Choice::Done.change(store.state(&account.id(), id)?.as_ref())?;
    let filed = app.state::<Changers>().with(store, account, work)?;
    if let Err(why) = store.set_aside(&account.id(), id, Some(filed.state())) {
        // Without a note of it, she couldn't undo it later.
        let back = app.state::<Changers>().with(store, account, |s| filing::unfile(s, id, filed.change()));
        return Err(match back {
            Ok(true) => format!("The message was put back, because the app couldn't make a note of the change. {why}"),
            _ => format!("The message is in {} now, but the app couldn't make a note of that. {why}", filed.path),
        });
    }
    Ok(FiledIn { path: filed.path, made_folder: filed.made_folder })
}

/// Moves a listed message to one of the person's folders in the mail service. The
/// window names the message and a topic or folder. The rest is worked out here.
#[tauri::command]
async fn file_message(app: AppHandle, account: String, id: String, place: Place) -> Result<FiledIn, String> {
    background(move || {
        let (sender, received_at) = app.state::<Listed>().about(&account, &id, |m| Some((m.sender.clone(), m.received_at)))?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        let setup = store.filing(&account)?;
        let filed = move_listed(&app, &store, &account, &id, |m| m.can_file, |s| filing::file(s, &setup, &id, received_at, &place))?;
        if let Place::Topic(topic) = &place {
            // Only saves a click next time, so failing isn't worth an error.
            let _ = store.remember_topic(&account, &sender, topic);
        }
        Ok(filed)
    })
    .await
}

/// Moves a listed message to Trash, or from Spam to the inbox, in the mail service.
#[tauri::command]
async fn put_message(app: AppHandle, account: String, id: String, to: Put) -> Result<FiledIn, String> {
    background(move || {
        let store = store(&app)?;
        let account = store.find(&account)?;
        let offered = |m: &ListedMessage| match to {
            Put::Trash => m.can_trash,
            Put::Inbox => m.can_rescue,
        };
        move_listed(&app, &store, &account, &id, offered, |s| filing::put(s, &id, to))
    })
    .await
}

/// Saves a second sign-in, which can change the account's mail. For Fastmail that
/// is `token`. For Gmail, Google's page opens in the browser. iCloud needs none, so
/// there it is only the person's yes.
#[tauri::command]
async fn allow_changes(app: AppHandle, account: String, token: String) -> Result<(), String> {
    CANCEL_SIGN_IN.store(false, Ordering::SeqCst);
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        let sign_in = match accounts::load(&account)? {
            SignIn::Fastmail(_) => SignIn::Fastmail(token.trim().to_string()),
            SignIn::Google(reading) => {
                let cancelled = || CANCEL_SIGN_IN.load(Ordering::SeqCst);
                SignIn::Google(google::sign_in_to_change(&reading, |url| show_sign_in(&app, url), cancelled)?)
            }
            same @ SignIn::ICloud(_) => same,
        };
        start_changes(&app, &store, &account, &sign_in)
    })
    .await
}

/// Fails unless the sign-in works, is for this account and can change its mail.
fn start_changes(app: &AppHandle, store: &Store, account: &Account, sign_in: &SignIn) -> Result<(), String> {
    let service = changer(account, sign_in.clone())?;
    accounts::save_changing(account, sign_in)?;
    store.allow_changes(account, true)?;
    app.state::<Changers>().lock().insert(account.id(), service);
    Ok(())
}

#[tauri::command]
async fn stop_changes(app: AppHandle, account: String) -> Result<(), String> {
    background(move || {
        let store = store(&app)?;
        let account = store.find(&account)?;
        store.allow_changes(&account, false)?;
        app.state::<Changers>().lock().remove(&account.id());
        accounts::forget_changing(&account)
    })
    .await
}

#[tauri::command]
async fn filing_folders(app: AppHandle, account: String) -> Result<Vec<FolderChoice>, String> {
    background(move || {
        let store = store(&app)?;
        let account = store.find(&account)?;
        Ok(app.state::<Changers>().with(&store, &account, |s| s.folders())?.choices())
    })
    .await
}

#[tauri::command]
async fn save_topic(app: AppHandle, account: String, folder: String, layout: Layout) -> Result<(), String> {
    background(move || {
        let store = store(&app)?;
        let account = store.find(&account)?;
        let folders = app.state::<Changers>().with(&store, &account, |s| s.folders())?;
        store.save_topic(&account, &folders, &folder, layout)
    })
    .await
}

#[tauri::command]
async fn remove_topic(app: AppHandle, account: String, folder: String) -> Result<(), String> {
    background(move || {
        let store = store(&app)?;
        store.remove_topic(&store.find(&account)?, &folder)
    })
    .await
}

/// Takes an address from the window, since it can only remove a mark.
#[tauri::command]
async fn unmark_sender(app: AppHandle, mark: Mark, email: String) -> Result<(), String> {
    background(move || store(&app)?.unmark_sender(mark, &email)).await
}

/// Saves a rule, in place of the one called `was` if the person changed that one.
#[tauri::command]
async fn save_rule(app: AppHandle, rule: CustomRule, was: Option<String>) -> Result<(), String> {
    background(move || store(&app)?.save_rule(rule, was.as_deref())).await
}

#[tauri::command]
async fn remove_rule(app: AppHandle, name: String) -> Result<(), String> {
    background(move || store(&app)?.remove_rule(&name)).await
}

/// What a sender writes about, in every account. `auto` lets the app decide again, and
/// otherwise no `topic` means that it has none.
#[tauri::command]
async fn set_sender_topic(app: AppHandle, email: String, auto: bool, topic: Option<String>) -> Result<(), String> {
    background(move || store(&app)?.set_theme(&email, (!auto).then_some(topic))).await
}

/// Returns the name as it was saved.
#[tauri::command]
async fn add_sender_topic(app: AppHandle, name: String) -> Result<String, String> {
    background(move || store(&app)?.add_theme(&name)).await
}

#[tauri::command]
async fn remove_sender_topic(app: AppHandle, name: String) -> Result<(), String> {
    background(move || store(&app)?.remove_theme(&name)).await
}

fn open_page(address: &str) -> Result<(), String> {
    open::that_detached(address).map_err(|_| "Couldn't open your browser.".to_string())
}

#[tauri::command]
async fn has_urlscan_key() -> Result<bool, String> {
    background(|| Ok(accounts::urlscan_key()?.is_some())).await
}

/// Checks the key with URLScan first, so a bad one is never saved.
fn try_urlscan_key(key: &str) -> Result<(), String> {
    urlscan::Client::new(key)?.private_scans_left()?;
    accounts::save_urlscan_key(key.trim())
}

#[tauri::command]
async fn save_urlscan_key(key: String) -> Result<(), String> {
    background(move || try_urlscan_key(&key)).await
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
            Ok(finding) => {
                let store = store(&app)?;
                store.save_site_check(&store.find(&key.0)?, &key.1, &site, finding, Utc::now())?;
                (Some(finding), None)
            }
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
/// go the URLScan and AI keys, the AI settings and the senders marked as known.
#[tauri::command]
async fn disconnect(app: AppHandle, account: String) -> Result<(), String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let reader = app.state::<ai::Reader>();
        let _reading = reader.interrupt();
        let store = store(&app)?;
        let account = store.find(&account)?;
        // Held to the end, so that no check of contacts can add to it meanwhile.
        let found = app.state::<contacts::Found>();
        let mut found = found.lock();
        found.forget(&account);
        accounts::forget(&account)?;
        app.state::<Changers>().lock().remove(&account.id());
        app.state::<live::Live>().stop(&account.id());
        if store.list()?.len() == 1 {
            accounts::remove_urlscan_key()?;
            ai::remove_every_key(&store)?;
        }
        store.remove(&account)
    })
    .await
}

/// Checks the account's mail and saves what was found, for `overview`. Reads only what
/// changed since the last check if it can.
#[tauri::command]
async fn check_account(app: AppHandle, account: String, limit: usize) -> Result<(), String> {
    background(move || {
        let busy = app.state::<Busy>();
        let _guard = busy.start()?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        let limit = limit.clamp(100, 50_000);
        let progress = |label: &str, done, of| {
            let _ = app.emit("scan-progress", Progress { label: label.into(), done, of });
        };
        live::connect(&store, &account)?.check(&store, &account, Some(limit), Reach::Everywhere, &progress)?;
        Ok(())
    })
    .await
}

fn main() {
    engine::guard_if_asked();
    let app = tauri::Builder::default();
    // On a Mac, the system itself shows the app that is open already.
    #[cfg(not(target_os = "macos"))]
    let app = app.plugin(tauri_plugin_single_instance::init(|app, _, _| window::show(app)));
    app.plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_update::Updates::default())
        .manage(live::Live::default())
        .setup(|app| {
            app_update::start(app.handle());
            Ok(window::add_icon(app.handle())?)
        })
        .on_window_event(window::on_event)
        .manage(Listed::default())
        .manage(Busy::default())
        .manage(Changers::default())
        .manage(contacts::Found::default())
        .manage(ai::Reader::default())
        .manage(setup::Opened::default())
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
            connect_icloud,
            cancel_sign_in,
            open_message,
            mark_known,
            mark_real,
            flag_message,
            remove_flag,
            unflag_sender,
            unflag_site,
            unmark_sender,
            save_rule,
            remove_rule,
            set_sender_topic,
            add_sender_topic,
            remove_sender_topic,
            set_aside,
            file_message,
            put_message,
            allow_changes,
            stop_changes,
            filing_folders,
            save_topic,
            remove_topic,
            has_urlscan_key,
            save_urlscan_key,
            remove_urlscan_key,
            check_site,
            open_scan,
            disconnect,
            check_account,
            live::receive_mail,
            window::background_choices,
            window::save_background_choices,
            app_update::update_state,
            app_update::save_update_choice,
            app_update::check_for_update,
            app_update::install_update,
            app_update::open_downloads,
            contacts::check_contacts,
            contacts::contact_finds,
            contacts::password_vaults,
            contacts::reveal_contact,
            contacts::contact_texts,
            contacts::highlight_text,
            contacts::label_part,
            contacts::drop_part,
            contacts::hide_contact,
            contacts::save_parts,
            contacts::stage_removal,
            contacts::stage_edit,
            contacts::discard_edits,
            contacts::review_edits,
            contacts::save_edits,
            contacts::allow_contact_changes,
            contacts::stop_contact_changes,
            ai::ai_state,
            ai::choose_ai_file,
            ai::ai_models,
            ai::ai_usage,
            ai::save_ai,
            ai::turn_off_ai,
            ai::remove_ai_key,
            ai::read_with_ai, ai::agree_to_history, ai::draft_rules, ai::try_rule, ai::suggest_folders, ai::sort_senders,
            ai::stop_ai,
            ai::message_headers,
            setup::save_setup,
            setup::choose_setup_file,
            setup::read_setup,
            setup::use_setup,
            setup::forget_setup
        ])
        .build(tauri::generate_context!())
        .expect("error while running Mail Tidy")
        .run(window::on_run);
}
