//! The window's side of AI reading: choosing a model, trying it out, and having it
//! read the listed mail. The window never gives a path, and it learns only
//! whether there is a key.

use crate::accounts::{self, SignIn};
use crate::{background, live, store, Listed, NOT_LISTED};
use chrono::{DateTime, Utc};
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::ai::client::server_address;
use mail_tidy_core::ai::engine;
use mail_tidy_core::ai::history::{FolderHistory, History, SenderHistory};
use mail_tidy_core::ai::models::{offers, readable_name, Offer};
use mail_tidy_core::ai::prices::Prices;
use mail_tidy_core::ai::rules::{Drafts, RuleQuestion};
use mail_tidy_core::ai::run::{Model, Waiting, Watch};
use mail_tidy_core::ai::settings::{is_gguf, Choice, Service, Settings};
use mail_tidy_core::ai::usage::Summary;
use mail_tidy_core::custom_rules::CustomRule;
use mail_tidy_core::overview::{rule_matches, RuleMatches};
use mail_tidy_core::setup::RemoteAi;
use mail_tidy_core::moved::FollowedSources;
use mail_tidy_core::source::{Header, Sources};
use mail_tidy_core::urlscan::{self, LookUp};
use mail_tidy_core::{gmail, icloud, jmap};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

/// Only one model is used at a time, because one can fill the computer's memory.
#[derive(Default)]
pub struct Reader {
    busy: Mutex<()>,
    stop: AtomicBool,
    /// The file the person picked, until they save it.
    picked: Mutex<Option<PathBuf>>,
}

impl Reader {
    /// Reading what just arrived takes a moment, so that is waited for.
    fn start(&self) -> Result<MutexGuard<'_, ()>, String> {
        let until = Instant::now() + Duration::from_secs(20);
        let guard = loop {
            match self.busy.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
                Err(TryLockError::WouldBlock) => return Err("The AI is already reading.".into()),
            }
        };
        self.stop.store(false, Ordering::SeqCst);
        Ok(guard)
    }

    /// Ends what the AI is doing, and keeps it from starting again until the guard is dropped.
    pub fn interrupt(&self) -> MutexGuard<'_, ()> {
        self.stop.store(true, Ordering::SeqCst);
        let guard = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop.store(false, Ordering::SeqCst);
        guard
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn picked(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.picked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the person filled in. A file is only ever the one they picked.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum Draft {
    File,
    Server { address: String, model: String, key: String, agreed: bool },
    Remote { service: Service, address: String, model: String, key: String, agreed: bool },
}

struct Wanted {
    choice: Choice,
    /// One typed now, in place of any saved one.
    new_key: Option<String>,
    agreed: bool,
}

impl Draft {
    fn check(self, reader: &Reader, saved: &Settings) -> Result<Wanted, String> {
        let typed = |key: String| Some(key.trim().to_string()).filter(|k| !k.is_empty());
        Ok(match self {
            Draft::File => {
                let current = match &saved.choice {
                    Choice::File { path } => Some(path.clone()),
                    _ => None,
                };
                let path = reader.picked().clone().or(current).ok_or("Choose a model file first.")?;
                if !is_gguf(&path) {
                    return Err("That isn't a GGUF model file, or it isn't there any more.".into());
                }
                Wanted { choice: Choice::File { path }, new_key: None, agreed: true }
            }
            Draft::Server { address, model, key, agreed } => {
                Wanted { choice: Choice::Server { address: server_address(&address)?.into(), model: model.trim().into() }, new_key: typed(key), agreed }
            }
            Draft::Remote { service, address, model, key, agreed } => {
                let address = if service == Service::Other { server_address(&address)?.into() } else { String::new() };
                Wanted { choice: Choice::Remote { service, address, model: model.trim().into() }, new_key: typed(key), agreed }
            }
        })
    }
}

impl Wanted {
    fn key(&self) -> Result<Option<String>, String> {
        match (&self.new_key, self.choice.place()) {
            (Some(key), _) => Ok(Some(key.clone())),
            (None, Some(place)) => accounts::ai_key(place),
            (None, None) => Ok(None),
        }
    }
}

fn program(app: &AppHandle) -> Result<PathBuf, String> {
    let resources = app.path().resource_dir().map_err(|e| format!("Couldn't find the app's own files: {e}"))?;
    Ok(resources.join("engine").join(engine::PROGRAM))
}

#[derive(Serialize)]
pub struct AiState {
    choice: Choice,
    /// The chosen file's name. Its place on this computer is nobody's business.
    file: String,
    agreed: Vec<String>,
    keys: Vec<String>,
    /// The place of the choice, as in `agreed` and `keys`.
    place: Option<String>,
    /// The model may be told who writes and how often, as rules and folders need.
    may_send_history: bool,
    can_run_files: bool,
}

#[tauri::command]
pub async fn ai_state(app: AppHandle) -> Result<AiState, String> {
    background(move || {
        app.state::<Reader>().picked().take();
        let settings = store(&app)?.ai_settings()?;
        let file = if matches!(settings.choice, Choice::File { .. }) { settings.choice.label() } else { String::new() };
        let place = settings.choice.place().map(str::to_string);
        let may_send_history = settings.may_send_history();
        let choice = if file.is_empty() { settings.choice } else { Choice::File { path: PathBuf::new() } };
        Ok(AiState { choice, file, agreed: settings.agreed.into_iter().collect(), keys: settings.keys.into_iter().collect(), place, may_send_history, can_run_files: program(&app)?.is_file() })
    })
    .await
}

/// Lets the person pick a model file. Returns its name, or None if they didn't.
#[tauri::command]
pub async fn choose_ai_file(app: AppHandle) -> Result<Option<String>, String> {
    background(move || {
        let Some(file) = app.dialog().file().set_title("Choose a model file").add_filter("GGUF model", &["gguf"]).blocking_pick_file() else { return Ok(None) };
        let path = file.into_path().map_err(|e| format!("Couldn't use that file: {e}"))?;
        if !is_gguf(&path) {
            return Err("That isn't a GGUF model file.".into());
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        *app.state::<Reader>().picked() = Some(path);
        Ok(Some(name))
    })
    .await
}

#[derive(Serialize)]
pub struct Models {
    models: Vec<Offer>,
    /// When the prices were downloaded. None if there are none for this service.
    prices_from: Option<DateTime<Utc>>,
    /// Why there are no newer prices.
    price_problem: Option<String>,
}

/// The models that a server or service offers, with what they cost now if that is known.
#[tauri::command]
pub async fn ai_models(app: AppHandle, draft: Draft) -> Result<Models, String> {
    background(move || {
        let reader = app.state::<Reader>();
        let store = store(&app)?;
        let wanted = draft.check(&reader, &store.ai_settings().unwrap_or_default())?;
        if matches!(wanted.choice, Choice::File { .. }) {
            return Err("A model file has no list of models.".into());
        }
        let found = Model::open(&wanted.choice, wanted.key()?.as_deref(), &program(&app)?, &|| false)?.models()?;
        let (prices, price_problem) = if Prices::cover(&wanted.choice) { store.fetch_prices(Utc::now()) } else { Default::default() };
        Ok(Models { models: offers(found, &wanted.choice, &prices, &store.ai_usage()), prices_from: prices.fetched_at, price_problem })
    })
    .await
}

#[derive(Serialize)]
pub struct AiUsage {
    #[serde(flatten)]
    summary: Summary,
    /// Names of `summary.models`, in the same order.
    names: Vec<String>,
}

/// How much AI reading was used, or None if it never was.
#[tauri::command]
pub async fn ai_usage(app: AppHandle) -> Result<Option<AiUsage>, String> {
    background(move || {
        let store = store(&app)?;
        let prices = store.prices();
        Ok(store.ai_usage_summary(Utc::now()).map(|summary| {
            let names = summary.models.iter().map(|m| readable_name(&prices, m.place.as_deref(), &m.model)).collect();
            AiUsage { summary, names }
        }))
    })
    .await
}

#[derive(Serialize)]
pub struct Tried {
    summary: Option<String>,
    seconds: f64,
}

/// Has the model read one invented message, and saves the choice only if it could.
#[tauri::command]
pub async fn save_ai(app: AppHandle, draft: Draft) -> Result<Tried, String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.interrupt();
        let store = store(&app)?;
        // Damaged settings are replaced by the new ones.
        let mut settings = store.ai_settings().unwrap_or_default();
        let wanted = draft.check(&reader, &settings)?;
        if matches!(&wanted.choice, Choice::Server { model, .. } | Choice::Remote { model, .. } if model.is_empty()) {
            return Err("Choose a model first.".into());
        }
        // Mail that stays on the person's own network needs no yes.
        if !wanted.agreed && !wanted.choice.stays_home() {
            return Err("Tick the box first, so that it's clear where your mail goes.".into());
        }
        let model = Model::open(&wanted.choice, wanted.key()?.as_deref(), &program(&app)?, &|| reader.stopped())?;
        let now = Utc::now();
        store.refresh_prices(&wanted.choice, now);
        let tried = model.try_out(now);
        // An answer that couldn't be used is charged for too.
        model.save_usage(&store, None, now)?;
        let (reading, took) = tried.map_err(|why| format!("The model couldn't read a practice message. {why}"))?;
        if let Some(place) = wanted.choice.place().map(str::to_string) {
            if let Some(key) = &wanted.new_key {
                accounts::save_ai_key(&place, key)?;
                settings.keys.insert(place.clone());
            }
            if !wanted.choice.stays_home() {
                settings.agreed.insert(place);
            }
        }
        settings.choice = wanted.choice;
        store.save_ai_settings(&settings)?;
        Ok(Tried { summary: reading.summary, seconds: took.as_secs_f64() })
    })
    .await
}

/// Also deletes what the model wrote.
#[tauri::command]
pub async fn turn_off_ai(app: AppHandle) -> Result<(), String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.interrupt();
        let store = store(&app)?;
        let settings = store.ai_settings().unwrap_or_default();
        store.save_ai_settings(&Settings { choice: Choice::Off, ..settings })
    })
    .await
}

/// Forgets the key for a place, and that the person agreed to send mail there. If
/// that place is in use, AI reading is turned off.
#[tauri::command]
pub async fn remove_ai_key(app: AppHandle, place: String) -> Result<(), String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.interrupt();
        let store = store(&app)?;
        let mut settings = store.ai_settings()?;
        if !settings.keys.contains(&place) {
            return Err("There is no key for that.".into());
        }
        accounts::remove_ai_key(&place)?;
        settings.forget_place(&place);
        if settings.choice.place() == Some(&place) {
            settings.choice = Choice::Off;
        }
        store.save_ai_settings(&settings)
    })
    .await
}

/// The remote service in use and its key, for a setup file.
pub fn remote(store: &Store) -> Result<Option<RemoteAi>, String> {
    let choice = store.ai_settings()?.choice;
    let key = choice.place().filter(|_| matches!(choice, Choice::Remote { .. })).map(accounts::ai_key).transpose()?.flatten();
    Ok(key.map(|key| RemoteAi { choice, key }))
}

/// Uses the service from a setup file, once the person agreed to where mail goes.
/// An AI that is already chosen here stays.
pub fn use_remote(store: &Store, ai: &RemoteAi) -> Result<(), String> {
    let mut settings = store.ai_settings()?;
    let Some(place) = ai.place().filter(|_| settings.choice == Choice::Off).map(str::to_string) else { return Ok(()) };
    accounts::save_ai_key(&place, &ai.key)?;
    settings.keys.insert(place.clone());
    settings.agreed.insert(place);
    settings.choice = ai.choice.clone();
    store.save_ai_settings(&settings)
}

/// For when the last account is disconnected, which deletes the settings too.
pub fn remove_every_key(store: &Store) -> Result<(), String> {
    // Damaged settings can't say where there are keys, and mustn't keep an account connected.
    let places = store.ai_settings().unwrap_or_default().keys;
    places.iter().try_for_each(|place| accounts::remove_ai_key(place))
}

fn mail(store: &Store, account: &Account) -> Result<FollowedSources, String> {
    let mail: Box<dyn Sources> = match accounts::load(account)? {
        SignIn::Fastmail(token) => Box::new(jmap::Client::connect(&token)?),
        SignIn::Google(c) => Box::new(gmail::Client::connect(c, |_| store.gmail_cache(account))?),
        SignIn::ICloud(s) => Box::new(icloud::Client::connect(&s.address, &s.password)?),
    };
    FollowedSources::new(mail, store, account)
}

#[derive(Clone, Serialize)]
struct Progress {
    done: usize,
    of: usize,
}

/// The chosen model, ready to answer. None if the person pressed Stop in the meantime.
fn open(app: &AppHandle, store: &Store, settings: &Settings, reader: &Reader, now: DateTime<Utc>) -> Result<Option<Model>, String> {
    store.refresh_prices(&settings.choice, now);
    let key = settings.choice.place().map(accounts::ai_key).transpose()?.flatten();
    match Model::open(&settings.choice, key.as_deref(), &program(app)?, &|| reader.stopped()) {
        Err(_) if reader.stopped() => Ok(None),
        model => model.map(Some),
    }
}

/// The person's yes to telling this service who writes to them and how often.
#[tauri::command]
pub async fn agree_to_history(app: AppHandle, place: String) -> Result<(), String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.start()?;
        let store = store(&app)?;
        let mut settings = store.ai_settings()?;
        settings.agree_to_history(&place)?;
        store.save_ai_settings(&settings)
    })
    .await
}

/// Has the model write rules from a description. None if the person pressed Stop.
#[tauri::command]
pub async fn draft_rules(app: AppHandle, description: String) -> Result<Option<Drafts>, String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.start()?;
        let (store, now) = (store(&app)?, Utc::now());
        let settings = store.ai_settings()?;
        // Fails without the person's yes, so before anything is opened.
        let history = History::gather(&store, &description, now)?;
        let question = RuleQuestion::new(&description, &history)?;
        let Some(model) = open(&app, &store, &settings, &reader, now)? else { return Ok(None) };
        let drafts = model.draft_rules(&question, &store.custom_rules()?);
        // An answer that couldn't be used is charged for too.
        model.save_usage(&store, None, now)?;
        if reader.stopped() { Ok(None) } else { drafts.map(Some) }
    })
    .await
}

/// Which earlier messages a rule would have listed. The app finds out, not the model.
#[tauri::command]
pub async fn try_rule(app: AppHandle, rule: CustomRule) -> Result<RuleMatches, String> {
    background(move || rule_matches(&store(&app)?, rule, None, Utc::now())).await
}

/// Has the model choose folders for these senders of one account. Returns how many it
/// found one for.
#[tauri::command]
pub async fn suggest_folders(app: AppHandle, account: String, senders: Vec<String>) -> Result<usize, String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.start()?;
        let (store, now) = (store(&app)?, Utc::now());
        let settings = store.ai_settings()?;
        let account = store.find(&account)?;
        let history = FolderHistory::gather(&store, &account, &senders, now)?;
        if history.is_empty() {
            return Ok(0);
        }
        let progress = |done, of| {
            let _ = app.emit("folder-progress", Progress { done, of });
        };
        progress(0, 0);
        let Some(model) = open(&app, &store, &settings, &reader, now)? else { return Ok(0) };
        let found = model.choose_folders(&store, &account, &history, &Watch { progress: &progress, cancelled: &|| reader.stopped() });
        model.save_usage(&store, None, now)?;
        found
    })
    .await
}

/// Has the model choose topics for one account's senders that have none. Returns how many
/// it found one for.
#[tauri::command]
pub async fn sort_senders(app: AppHandle, account: String) -> Result<usize, String> {
    background(move || {
        let reader = app.state::<Reader>();
        let _guard = reader.start()?;
        let (store, now) = (store(&app)?, Utc::now());
        let settings = store.ai_settings()?;
        let account = store.find(&account)?;
        let history = SenderHistory::gather(&store, &account, now)?;
        if history.is_empty() {
            return Ok(0);
        }
        let progress = |done, of| {
            let _ = app.emit("topic-progress", Progress { done, of });
        };
        progress(0, 0);
        let Some(model) = open(&app, &store, &settings, &reader, now)? else { return Ok(0) };
        let found = model.choose_themes(&store, &account, &history, &Watch { progress: &progress, cancelled: &|| reader.stopped() });
        model.save_usage(&store, None, now)?;
        found
    })
    .await
}

/// Has the chosen model read the listed messages it hasn't read yet, in every
/// account. Does nothing if AI reading is off or nothing is new.
#[tauri::command]
pub async fn read_with_ai(app: AppHandle) -> Result<(), String> {
    background(move || {
        let done = read_new(&app);
        // It may have found something important in what just arrived.
        live::tell(&app);
        done
    })
    .await
}

/// The same while no window is open, for a model that isn't a file on this computer. Opening
/// one of those for each message would keep the computer busy, so they wait for the window.
pub fn read_unseen(app: &AppHandle) -> Result<(), String> {
    if matches!(store(app)?.ai_settings()?.choice, Choice::Off | Choice::File { .. }) {
        return Ok(());
    }
    let done = read_new(app);
    live::tell(app);
    done
}

fn read_new(app: &AppHandle) -> Result<(), String> {
    let reader = app.state::<Reader>();
    let _guard = reader.start()?;
    let store = store(app)?;
    let settings = store.ai_settings()?;
    if settings.choice == Choice::Off {
        return Ok(());
    }
    let now = Utc::now();
    let mut waiting = Vec::new();
    for account in store.list()? {
        let new = Waiting::find(&store, &account, &settings.choice, now)?;
        if !new.is_empty() {
            waiting.push((account, new));
        }
    }
    if waiting.is_empty() {
        return Ok(());
    }
    let progress = |done, of| {
        let _ = app.emit("ai-progress", Progress { done, of });
    };
    progress(0, 0);
    let Some(model) = open(app, &store, &settings, &reader, now)? else { return Ok(()) };
    let stopped = || reader.stopped();
    // Only earlier scans are looked up. A new one needs the person's yes, in `check_site`.
    let scans = accounts::urlscan_key()?.map(|key| urlscan::Client::new(&key)).transpose()?;
    let look_up = scans.as_ref().map(|s| s as &dyn LookUp);
    let watch = Watch { progress: &progress, cancelled: &stopped };
    // One account's sign-in failing doesn't stop the others.
    let mut problems: Vec<String> = Vec::new();
    for (account, new) in waiting {
        let result = mail(&store, &account).and_then(|mut mail| new.read(&store, &model, &mut mail, look_up, now, &watch));
        if let Err(why) = result {
            if !problems.contains(&why) {
                problems.push(why);
            }
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join(" ")) }
}

#[tauri::command]
pub fn stop_ai(reader: State<Reader>) {
    reader.stop.store(true, Ordering::SeqCst);
}

/// Every header of a listed message: saved ones if a model read it, otherwise
/// fetched now.
#[tauri::command]
pub async fn message_headers(app: AppHandle, account: String, id: String) -> Result<Vec<Header>, String> {
    background(move || {
        if !app.state::<Listed>().lock().contains_key(&(account.clone(), id.clone())) {
            return Err(NOT_LISTED.into());
        }
        let store = store(&app)?;
        let account = store.find(&account)?;
        if let Some(read) = store.readings(&account).remove(&id) {
            return Ok(read.headers);
        }
        let source = mail(&store, &account)?.source(&id)?;
        Ok(source.ok_or("That message isn't in your mail any more.")?.headers)
    })
    .await
}
