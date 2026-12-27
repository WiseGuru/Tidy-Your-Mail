//! The window's side of checking links: by itself for doubtful mail, if the person
//! turned that on, and one link at a time when they ask. The window names a message
//! and a site, never an address.

use crate::ai::{self, Reader};
use crate::{accounts, background, open_page, store, Listed, NOT_LISTED};
use chrono::Utc;
use mail_tidy_core::ai::picture::Picture;
use mail_tidy_core::ai::run::Model;
use mail_tidy_core::ai::settings::Choice;
use mail_tidy_core::accounts::Store;
use mail_tidy_core::link_scan::{self, Settings, ToScan, Watch, RESERVE};
use mail_tidy_core::links::{self, Address};
use mail_tidy_core::page_verdict::Seen;
use mail_tidy_core::source::Sources;
use mail_tidy_core::urlscan;
use serde::Serialize;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Manager, State};

const NO_KEY: &str = "Add a URLScan API key first.";

/// The link the person was last shown, which is the only one `check_link` sends.
#[derive(Default)]
pub struct Shown(Mutex<Option<ToScan>>);

#[derive(Serialize)]
pub struct LinkState {
    automatic: bool,
    has_key: bool,
    /// Whether the chosen AI model can look at pages. None if none is chosen, or it
    /// wasn't tried yet.
    ai_sees: Option<bool>,
}

#[tauri::command]
pub async fn link_state(app: AppHandle) -> Result<LinkState, String> {
    background(move || {
        let store = store(&app)?;
        let Settings { automatic } = store.link_settings()?;
        let ai_sees = store.ai_settings().ok().and_then(|s| s.sees());
        Ok(LinkState { automatic, has_key: accounts::urlscan_key()?.is_some(), ai_sees })
    })
    .await
}

/// The person's yes or no to having links checked without being asked each time.
#[tauri::command]
pub async fn set_link_checks(app: AppHandle, automatic: bool) -> Result<(), String> {
    background(move || {
        if automatic && accounts::urlscan_key()?.is_none() {
            return Err(NO_KEY.into());
        }
        store(&app)?.save_link_settings(Settings { automatic })
    })
    .await
}

/// The chosen model, if there is one that can look at pictures.
fn with_eyes(app: &AppHandle, store: &Store, reader: &Reader) -> Result<Option<Model>, String> {
    let settings = store.ai_settings()?;
    if settings.choice == Choice::Off {
        return Ok(None);
    }
    let Some(model) = ai::open(app, store, &settings, reader, Utc::now())? else { return Ok(None) };
    Ok(model.can_see(store)?.then_some(model))
}

fn look(model: Option<&Model>, picture: &Picture) -> Option<Seen> {
    model?.look_at(picture).ok()
}

/// Looks at the links of doubtful mail, in every account. Does nothing unless the
/// person turned it on. Returns whether any of them is a warning.
#[tauri::command]
pub async fn scan_links(app: AppHandle) -> Result<bool, String> {
    background(move || {
        let store = store(&app)?;
        if !store.link_settings()?.automatic {
            return Ok(false);
        }
        let Some(key) = accounts::urlscan_key()? else { return Ok(false) };
        let reader = app.state::<Reader>();
        let _guard = reader.start()?;
        let now = Utc::now();
        let waiting = link_scan::waiting(&store, &mut |account| Ok(Box::new(ai::mail(&store, account)?)), now)?;
        if waiting.is_empty() {
            return Ok(false);
        }
        let progress = |done, of| {
            let _ = app.emit("link-progress", ai::Progress { done, of });
        };
        progress(0, 0);
        let model = with_eyes(&app, &store, &reader)?;
        if reader.stopped() {
            return Ok(false);
        }
        let watch = Watch { progress: &progress, cancelled: &|| reader.stopped() };
        let warned = link_scan::run(&store, waiting, &urlscan::Client::new(&key)?, &|p| look(model.as_ref(), p), RESERVE, now, &watch);
        // Also after a failure, because what was answered until then is charged for.
        model.map_or(Ok(()), |m| m.save_usage(&store, None, now))?;
        warned
    })
    .await
}

/// The address that a check of this site would send, for the person to agree to.
/// `whole` is with its personal part.
#[tauri::command]
pub async fn link_to_check(app: AppHandle, account: String, id: String, site: String, whole: bool) -> Result<Address, String> {
    background(move || {
        let sender = app.state::<Listed>().about(&account, &id, |m| m.sites.contains_key(&site).then(|| m.confirmed.then(|| m.sender.clone())))?;
        let store = store(&app)?;
        let account = store.find(&account)?;
        let source = ai::mail(&store, &account)?.source(&id)?.ok_or("That message isn't in your mail any more.")?;
        let address = if whole {
            links::main_link(&source, &site).and_then(|link| link.whole()).ok_or("This message has no longer link to that site.")?
        } else {
            links::to_scan(&source, &site, &account.address).unwrap_or_else(|| Address::front_page(&site))
        };
        let link = ToScan::new(&account, sender.as_deref(), &id, &site, address.clone());
        *app.state::<Shown>().0.lock().unwrap_or_else(PoisonError::into_inner) = Some(link);
        Ok(address)
    })
    .await
}

/// Checks the link that `link_to_check` last returned, if it is still the one the
/// person said yes to. What it finds is in the next overview.
#[tauri::command]
pub async fn check_link(app: AppHandle, account: String, id: String, site: String, address: String) -> Result<(), String> {
    background(move || {
        let shown = app.state::<Shown>().0.lock().unwrap_or_else(PoisonError::into_inner).take();
        let agreed = |l: &ToScan| l.account.id() == account && l.message == id && l.site == site && l.address.url == address;
        let link = shown.filter(agreed).ok_or("Something else was opened in the meantime. Try again.")?;
        let store = store(&app)?;
        let key = accounts::urlscan_key()?.ok_or(NO_KEY)?;
        let now = Utc::now();
        // The AI may be reading, or not work just now. URLScan's answer is of use without it.
        let reader = app.state::<Reader>();
        let guard = reader.start().ok();
        let model = guard.as_ref().and_then(|_| with_eyes(&app, &store, &reader).ok().flatten());
        let watch = Watch { progress: &|_, _| {}, cancelled: &|| guard.is_some() && reader.stopped() };
        let checked = link_scan::run(&store, vec![link], &urlscan::Client::new(&key)?, &|p| look(model.as_ref(), p), 0, now, &watch);
        model.map_or(Ok(()), |m| m.save_usage(&store, None, now))?;
        checked.map(|_| ())
    })
    .await
}

/// Opens the scan at URLScan. If it is the person's own, they can ask there for it
/// to be removed.
#[tauri::command]
pub fn open_scan(listed: State<Listed>, account: String, id: String, site: String) -> Result<(), String> {
    let scan = listed.about(&account, &id, |m| m.sites.get(&site).cloned().flatten())?;
    open_page(&urlscan::scan_page(&scan).ok_or(NOT_LISTED)?)
}
