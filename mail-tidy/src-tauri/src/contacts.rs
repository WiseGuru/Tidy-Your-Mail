//! The window's side of moving secrets out of contacts. The window names a contact
//! or a vault that it was given here. It gets a secret only from `reveal_contact`,
//! `contact_texts` and `review_edits`, when the person asks to see it. The rules
//! for changing a contact are in `mail_tidy_core::contacts`.

use crate::accounts::{self, SignIn};
use crate::{background, show_sign_in, store, Busy, CANCEL_SIGN_IN};
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::contacts::onepassword::{Failure, Op, Vault};
use mail_tidy_core::contacts::secrets::Kind;
use mail_tidy_core::contacts::{Cards, ContactChanger, Editable, Finds, Listed, Outcome, Review};
use mail_tidy_core::{gmail, google, icloud, jmap};
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager};

/// What the last check found, only in memory. It stays locked while 1Password asks
/// the person, so two requests can't work on the same contact.
#[derive(Default)]
pub struct Found(Mutex<State>);

#[derive(Default)]
pub struct State {
    finds: Finds,
    /// Those the window was told about.
    vaults: Vec<Vault>,
}

impl Found {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    pub fn forget(&mut self, account: &Account) {
        self.finds.forget(&account.id());
    }

    pub fn clear(&mut self) {
        self.finds.clear();
        self.vaults.clear();
    }
}

fn op() -> Result<Op, String> {
    Op::installed().ok_or_else(|| Failure::Missing.into())
}

#[derive(Serialize)]
pub struct Checked {
    finds: Vec<Listed>,
    /// How many contacts were looked through.
    contacts: usize,
    /// What couldn't be read, and why.
    problems: Vec<String>,
    /// 1Password's command-line tool is on this computer.
    has_op: bool,
}

fn read(store: &Store, account: &Account) -> Result<Cards, String> {
    Ok(match accounts::load(account)? {
        SignIn::Fastmail(token) => jmap::Client::connect(&token)?.contact_cards()?,
        SignIn::Google(c) => gmail::Client::connect(c, |_| store.gmail_cache(account))?.contact_cards()?,
        SignIn::ICloud(s) => icloud::contact_cards(&s.address, &s.password)?,
    })
}

/// Looks through the contacts of every account. Only when the person asks.
#[tauri::command]
pub async fn check_contacts(app: AppHandle) -> Result<Checked, String> {
    background(move || {
        let found = app.state::<Found>();
        let mut found = found.lock();
        let store = store(&app)?;
        let (mut contacts, mut problems) = (0, Vec::new());
        for account in store.list()? {
            match read(&store, &account) {
                Ok(read) => {
                    contacts += read.cards.len();
                    found.finds.replace(&account.id(), &read.cards);
                    if read.cut {
                        problems.push(format!("{}: There are more contacts than the app reads, so some weren't checked.", account.address));
                    }
                }
                Err(why) => problems.push(format!("{}: {why}", account.address)),
            }
        }
        Ok(Checked { finds: found.finds.list(), contacts, problems, has_op: Op::installed().is_some() })
    })
    .await
}

/// The vaults to choose from. 1Password asks the person first.
#[tauri::command]
pub async fn password_vaults(app: AppHandle) -> Result<Vec<Vault>, String> {
    background(move || {
        let vaults = op()?.vaults()?;
        app.state::<Found>().lock().vaults = vaults.clone();
        Ok(vaults)
    })
    .await
}

/// Does something with the finds that needs neither 1Password nor the internet.
async fn with_finds<T: Send + 'static>(app: AppHandle, act: impl FnOnce(&mut Finds) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    background(move || act(&mut app.state::<Found>().lock().finds)).await
}

#[tauri::command]
pub async fn contact_finds(app: AppHandle) -> Result<Vec<Listed>, String> {
    with_finds(app, |finds| Ok(finds.list())).await
}

/// The contact with its secrets. Only when the person presses Show.
#[tauri::command]
pub async fn reveal_contact(app: AppHandle, id: u32) -> Result<Listed, String> {
    with_finds(app, move |finds| finds.reveal(id)).await
}

/// The contact's text, to edit. Only when the person presses Edit.
#[tauri::command]
pub async fn contact_texts(app: AppHandle, id: u32) -> Result<Vec<Editable>, String> {
    with_finds(app, move |finds| finds.texts(id)).await
}

/// `start` and `end` are where the person's selection is in the field's text.
#[tauri::command]
pub async fn highlight_text(app: AppHandle, id: u32, field: usize, start: usize, end: usize) -> Result<(), String> {
    with_finds(app, move |finds| finds.highlight(id, field, start, end)).await
}

#[tauri::command]
pub async fn label_part(app: AppHandle, id: u32, part: u32, kind: Kind) -> Result<(), String> {
    with_finds(app, move |finds| finds.label(id, part, kind)).await
}

#[tauri::command]
pub async fn drop_part(app: AppHandle, id: u32, part: u32) -> Result<(), String> {
    with_finds(app, move |finds| finds.drop_part(id, part)).await
}

#[tauri::command]
pub async fn hide_contact(app: AppHandle, id: u32) -> Result<(), String> {
    with_finds(app, move |finds| {
        finds.hide(id);
        Ok(())
    })
    .await
}

/// `account` and `vault` are ids from `password_vaults`.
#[tauri::command]
pub async fn save_parts(app: AppHandle, id: u32, account: String, vault: String) -> Result<(), String> {
    background(move || {
        let found = app.state::<Found>();
        let mut found = found.lock();
        let State { finds, vaults } = &mut *found;
        let vault = vaults.iter().find(|v| v.account == account && v.id == vault).ok_or("Choose a vault first.")?;
        finds.save(id, &op()?, vault)
    })
    .await
}

/// `confirmed` is the box that the person ticked for this item.
#[tauri::command]
pub async fn stage_removal(app: AppHandle, id: u32, item: u32, confirmed: bool) -> Result<(), String> {
    with_finds(app, move |finds| finds.stage_removal(id, item, confirmed)).await
}

/// `texts` has the number of each field that the person changed, and its new text.
#[tauri::command]
pub async fn stage_edit(app: AppHandle, id: u32, texts: Vec<(usize, String)>) -> Result<(), String> {
    with_finds(app, move |finds| finds.stage_edit(id, &texts)).await
}

/// Forgets the unsaved changes to one contact, or to all.
#[tauri::command]
pub async fn discard_edits(app: AppHandle, id: Option<u32>) -> Result<(), String> {
    with_finds(app, move |finds| {
        finds.discard(id);
        Ok(())
    })
    .await
}

/// What `save_edits` would do. `reveal` is for when the person presses Show.
#[tauri::command]
pub async fn review_edits(app: AppHandle, reveal: bool) -> Result<Review, String> {
    with_finds(app, move |finds| Ok(finds.review(reveal))).await
}

/// Saves the changes that `review_edits` gave this `token` for.
#[tauri::command]
pub async fn save_edits(app: AppHandle, token: u32) -> Result<Vec<Outcome>, String> {
    background(move || {
        let found = app.state::<Found>();
        let mut found = found.lock();
        let store = store(&app)?;
        let connect = |id: &str| {
            let account = store.find(id)?;
            changer(&account, accounts::load_changing_contacts(&account)?)
        };
        found.finds.apply(token, Op::installed().as_ref(), |id| allowed(&store, &store.find(id)?), connect)
    })
    .await
}

fn allowed(store: &Store, account: &Account) -> Result<(), String> {
    if store.filing(account)?.contacts_allowed {
        return Ok(());
    }
    Err("The app isn't allowed to change this account's contacts. Allow it in Settings.".into())
}

/// Fails unless the sign-in is for this account.
fn changer(account: &Account, sign_in: SignIn) -> Result<Box<dyn ContactChanger>, String> {
    Ok(match sign_in {
        SignIn::Fastmail(token) => Box::new(jmap::ContactEditor::connect(&token, &account.address)?),
        SignIn::Google(credentials) => Box::new(gmail::ContactEditor::connect(credentials, &account.address)?),
        SignIn::ICloud(s) => Box::new(icloud::ContactEditor::new(&s.address, &s.password)?),
    })
}

/// Saves a sign-in that can change the account's contacts. For Fastmail that is
/// `token`. For Gmail, Google's page opens in the browser. iCloud has only one.
#[tauri::command]
pub async fn allow_contact_changes(app: AppHandle, account: String, token: String) -> Result<(), String> {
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
                SignIn::Google(google::sign_in_to_change_contacts(&reading, |url| show_sign_in(&app, url), cancelled)?)
            }
            same @ SignIn::ICloud(_) => same,
        };
        changer(&account, sign_in.clone())?;
        accounts::save_changing_contacts(&account, &sign_in)?;
        store.allow_contact_changes(&account, true)
    })
    .await
}

#[tauri::command]
pub async fn stop_contact_changes(app: AppHandle, account: String) -> Result<(), String> {
    background(move || {
        let store = store(&app)?;
        let account = store.find(&account)?;
        store.allow_contact_changes(&account, false)?;
        accounts::forget_changing_contacts(&account)
    })
    .await
}
