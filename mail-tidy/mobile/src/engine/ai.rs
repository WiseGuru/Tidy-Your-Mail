//! Has an AI model at a remote service read mail, once the person turned that on.
//! What is asked, and what of an answer counts, is the core's, as on the desktop.
//!
//! New mail is read after a check, and other mail in the inbox when it is opened.
//! A model gets only what the rules have judged with its text, and never a possible
//! scam or likely spam.

use super::{locked, refused, Engine, PROBLEM};
use crate::views::*;
use mail_tidy_core::accounts::Account;
use mail_tidy_core::ai::client::{is_nearby, server_address};
use mail_tidy_core::ai::models::{offers, Mark, Offer};
use mail_tidy_core::ai::prices::Prices;
use mail_tidy_core::ai::run::{Model, Waiting, Watch};
use mail_tidy_core::ai::settings::{Choice, Service, Settings};
use mail_tidy_core::ai::usage::Total;
use mail_tidy_core::problem::{Kind, Problem};
use mail_tidy_core::source::{Source, Sources};
use mail_tidy_core::{DateTime, Utc};
use std::cell::Cell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

/// Whose progress and problems these are, where others have an account.
pub(super) const AI: &str = "ai";

/// One model reads at a time, because what it wrote is saved as a whole.
#[derive(Default)]
pub(super) struct Reader {
    busy: Mutex<()>,
    stop: AtomicBool,
    /// How many messages the person has opened that wait for the model.
    opened: AtomicUsize,
}

impl Reader {
    /// None if it is reading already.
    fn start(&self) -> Option<MutexGuard<'_, ()>> {
        match self.busy.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(guard)) => Some(guard.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Ends what the model is doing, and keeps it from starting until the guard is dropped.
    pub(super) fn interrupt(&self) -> MutexGuard<'_, ()> {
        self.stop.store(true, Ordering::SeqCst);
        let guard = locked(&self.busy);
        self.stop.store(false, Ordering::SeqCst);
        guard
    }

    /// Waits for its turn, before the mail that nobody has opened.
    fn go_first(&self) -> MutexGuard<'_, ()> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let guard = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        self.opened.fetch_sub(1, Ordering::SeqCst);
        guard
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    fn is_waited_for(&self) -> bool {
        self.opened.load(Ordering::SeqCst) > 0
    }
}

/// The name under which the phone keeps the key for a service.
fn key_name(place: &str) -> String {
    format!("ai-key {place}")
}

/// Reads the saved text, and asks the mail service for the headers.
struct Saved<'a> {
    engine: &'a Engine,
    account: &'a Account,
}
impl Sources for Saved<'_> {
    fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
        let Engine { db, store, .. } = self.engine;
        // Without its text, the rules may have missed that it is a scam. It waits for the next check.
        let Some(text) = db.text(&self.account.id(), id).map_err(|why| why.text)? else { return Ok(None) };
        let now = store.id_now(self.account, id)?;
        let headers = match self.engine.ask(self.account, |reader| reader.headers(&now)) {
            Ok(Some(headers)) => headers,
            Ok(None) => return Ok(None),
            Err(why) if why.kind == Kind::Gone => return Ok(None),
            Err(why) => return Err(why.text),
        };
        let headers = headers.iter().map(|h| (h.name.as_str(), h.value.as_str()));
        Ok(Some(Source::new(headers, &text.html, &text.plain).with_attachments(text.files.iter().map(|f| f.name.as_str()))))
    }
}

impl AiForm {
    fn choice(&self) -> Result<Choice, Failure> {
        let (service, address) = match self.service {
            AiService::Fireworks => (Service::Fireworks, String::new()),
            AiService::Claude => (Service::Claude, String::new()),
            AiService::Other => {
                let address = server_address(&self.address)?;
                // Android doesn't let the app reach the home network, so waiting for an answer would be in vain.
                if is_nearby(&address) && !cfg!(any(test, feature = "stand-in")) {
                    return Err(refused("The phone app can't reach a server on your home network. Type an address that works from anywhere and starts with https://."));
                }
                (Service::Other, address.into())
            }
        };
        Ok(Choice::Remote { service, address, model: self.model.trim().into() })
    }
}

impl From<Offer> for AiModel {
    fn from(o: Offer) -> Self {
        AiModel { recommended: o.mark == Some(Mark::Recommended), did_well: o.mark == Some(Mark::DidWell), id: o.id, name: o.name, dollars: o.dollars }
    }
}
impl From<Total> for AiTotal {
    fn from(t: Total) -> Self {
        AiTotal { messages: t.messages, requests: t.requests, dollars: t.dollars, unpriced: t.unpriced > 0 }
    }
}

impl Engine {
    fn ai_key(&self, choice: &Choice, typed: &str) -> Option<String> {
        let typed = Some(typed.trim()).filter(|key| !key.is_empty());
        typed.map(str::to_string).or_else(|| self.sign_ins.get(key_name(choice.place()?)))
    }

    fn open_model(&self, choice: &Choice, typed_key: &str) -> Result<Model, String> {
        // The path is where a computer has the program for model files.
        Model::open(choice, self.ai_key(choice, typed_key).as_deref(), Path::new(""), &|| self.ai.stopped())
    }

    /// For when the last account goes, and the settings with it.
    pub(super) fn forget_ai_keys(&self) -> Result<(), Problem> {
        // Damaged settings can't say where there are keys, and mustn't keep an account connected.
        for place in self.store.ai_settings().unwrap_or_default().keys {
            self.sign_ins.remove(key_name(&place));
        }
        self.db.clear_state(AI, PROBLEM)
    }

    /// What the model hasn't read yet: new mail, or the one message that was opened.
    fn waiting(&self, account: &Account, choice: &Choice, opened: Option<&str>) -> Result<Option<Waiting>, Problem> {
        let Some(sorted) = self.sorted(account, &self.people()?, &self.store.saved_bad_sites())? else { return Ok(None) };
        let allowed = || sorted.iter().filter(|s| s.ai_may_read());
        let listed = allowed().map(|s| s.id.clone()).collect();
        let wanted = allowed().filter(|s| opened.map_or(s.is_new, |id| s.id == id));
        let items = wanted.map(|s| mail_tidy_core::ReadItem { id: Some(s.id.clone()), ..s.item.clone() }).collect();
        Ok(Some(Waiting::among(&self.store, account, choice, items, listed)).filter(|w| !w.is_empty()))
    }

    /// Reads the new mail of every account. False if it made way for a message that
    /// the person opened, and has to go on afterwards.
    fn read_new(&self, choice: &Choice, started: DateTime<Utc>) -> Result<bool, Problem> {
        let mut all = Vec::new();
        for account in self.store.list()? {
            if let Some(waiting) = self.waiting(&account, choice, None)? {
                all.push((account, waiting));
            }
        }
        if all.is_empty() {
            return Ok(true);
        }
        self.store.refresh_prices(choice, started);
        let model = self.open_model(choice, "")?;
        let sorted_at = Cell::new(Instant::now());
        let progress = |done: usize, of: usize| {
            self.watcher.progress(AI.into(), "AI reading".into(), done as u32, of as u32);
            if sorted_at.get().elapsed().as_secs() >= super::SORT_EVERY_SECONDS {
                // What fails here is tried again at the end.
                let _ = self.sort();
                sorted_at.set(Instant::now());
            }
        };
        let cancelled = || self.ai.stopped() || self.ai.is_waited_for();
        // One account's sign-in failing doesn't stop the others.
        let mut problems: Vec<String> = Vec::new();
        for (account, waiting) in all {
            let mut mail = Saved { engine: self, account: &account };
            let watch = Watch { progress: &progress, cancelled: &cancelled };
            if let Err(why) = waiting.read(&self.store, &model, &mut mail, None, started, &watch) {
                if !problems.contains(&why) {
                    problems.push(why);
                }
            }
        }
        self.sort()?;
        match problems.is_empty() {
            true => Ok(self.ai.stopped() || !self.ai.is_waited_for()),
            false => Err(problems.join(" ").into()),
        }
    }
}

#[uniffi::export]
impl Engine {
    pub fn ai(&self) -> Result<AiView, Failure> {
        let settings = self.store.ai_settings()?;
        let place = settings.choice.place().map(str::to_string);
        let keys = settings.keys.into_iter().collect();
        Ok(match settings.choice {
            Choice::Remote { service, address, model } => {
                let service = match service {
                    Service::Fireworks => AiService::Fireworks,
                    Service::Claude => AiService::Claude,
                    Service::Other => AiService::Other,
                };
                AiView { service: Some(service), address, model, place, keys }
            }
            _ => AiView { service: None, address: String::new(), model: String::new(), place: None, keys },
        })
    }

    /// The models that a service offers, with what they cost now if that is known.
    pub fn ai_models(&self, form: AiForm) -> Result<AiModels, Failure> {
        let choice = form.choice()?;
        let found = self.open_model(&choice, &form.key)?.models()?;
        let (prices, price_problem) = if Prices::cover(&choice) { self.store.fetch_prices(Utc::now()) } else { Default::default() };
        let models = offers(found, &choice, &prices, &self.store.ai_usage()).into_iter().map(AiModel::from).collect();
        Ok(AiModels { models, prices_from: prices.fetched_at.map(|t| t.timestamp()), price_problem })
    }

    /// Has the model read one invented message, and saves the choice only if it could.
    /// Returns what it wrote.
    pub fn save_ai(&self, form: AiForm) -> Result<Option<String>, Failure> {
        let _guard = self.ai.interrupt();
        // Damaged settings are replaced by the new ones.
        let mut settings = self.store.ai_settings().unwrap_or_default();
        let choice = form.choice()?;
        if choice.model().is_empty() {
            return Err(refused("Choose a model first."));
        }
        if !form.agreed {
            return Err(refused("Tick the box first, so that it's clear where your mail goes."));
        }
        let model = self.open_model(&choice, &form.key)?;
        let now = Utc::now();
        self.store.refresh_prices(&choice, now);
        let tried = model.try_out(now);
        // An answer that couldn't be used is charged for too.
        model.save_usage(&self.store, None, now)?;
        let (reading, _) = tried.map_err(|why| refused(&format!("The model couldn't read a practice message. {why}")))?;
        let place = choice.place().map(str::to_string).ok_or_else(|| refused("Choose a service first."))?;
        if !form.key.trim().is_empty() {
            self.sign_ins.put(key_name(&place), form.key.trim().into());
            settings.keys.insert(place.clone());
        }
        settings.agreed.insert(place);
        settings.choice = choice;
        self.store.save_ai_settings(&settings)?;
        self.db.clear_state(AI, PROBLEM)?;
        self.sort()?;
        self.watcher.changed();
        Ok(reading.summary)
    }

    /// Also deletes what the model wrote.
    pub fn turn_off_ai(&self) -> Result<(), Failure> {
        let _guard = self.ai.interrupt();
        let settings = self.store.ai_settings().unwrap_or_default();
        self.keep_ai(&Settings { choice: Choice::Off, ..settings })
    }

    /// Forgets the key for a service, and that the person agreed to send mail there. If
    /// that service is in use, AI reading is turned off.
    pub fn remove_ai_key(&self, place: String) -> Result<(), Failure> {
        let _guard = self.ai.interrupt();
        let mut settings = self.store.ai_settings()?;
        if !settings.keys.contains(&place) {
            return Err(refused("There is no key for that."));
        }
        self.sign_ins.remove(key_name(&place));
        settings.forget_place(&place);
        if settings.choice.place() == Some(&place) {
            settings.choice = Choice::Off;
        }
        self.keep_ai(&settings)
    }

    /// None if no model was ever used.
    pub fn ai_usage(&self) -> Option<AiUsage> {
        self.store.ai_usage_summary(Utc::now()).map(|s| AiUsage { today: s.today.into(), month: s.month.into() })
    }

    /// Has the model read the new mail, if there is a model and it isn't reading already.
    pub fn read_with_ai(&self) -> Result<(), Failure> {
        let started = Utc::now();
        loop {
            let Some(guard) = self.ai.start() else { return Ok(()) };
            let choice = self.store.ai_settings()?.choice;
            if choice == Choice::Off {
                return Ok(());
            }
            let done = self.read_new(&choice, started);
            match &done {
                Ok(_) => self.db.clear_state(AI, PROBLEM)?,
                Err(why) => self.db.set_state(AI, PROBLEM, &why.text)?,
            }
            self.watcher.changed();
            if done? {
                return Ok(());
            }
            drop(guard);
            while self.ai.is_waited_for() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    pub fn stop_ai(&self) {
        drop(self.ai.interrupt());
    }

    /// What the model wrote about a message that the person has open. It is asked now if
    /// it hasn't read the message. None if it may not, or AI reading is off.
    pub fn read_opened_with_ai(&self, account: String, id: String) -> Result<Option<AiNote>, Failure> {
        let choice = self.store.ai_settings()?.choice;
        if choice == Choice::Off {
            return Ok(None);
        }
        let found = self.account(&account)?;
        let _guard = self.ai.go_first();
        if let Some(waiting) = self.waiting(&found, &choice, Some(&id))? {
            let now = Utc::now();
            let model = self.open_model(&choice, "")?;
            let stopped = || self.ai.stopped();
            waiting.read(&self.store, &model, &mut Saved { engine: self, account: &found }, None, now, &Watch { progress: &|_, _| (), cancelled: &stopped })?;
            self.sort()?;
        }
        let shown = self.listed(&account, &id)?.shown;
        Ok(Some(AiNote { summary: shown.summary, cautions: shown.cautions }).filter(|n| n.summary.is_some() || !n.cautions.is_empty()))
    }
}

impl Engine {
    fn keep_ai(&self, settings: &Settings) -> Result<(), Failure> {
        self.store.save_ai_settings(settings)?;
        self.db.clear_state(AI, PROBLEM)?;
        self.sort()?;
        self.watcher.changed();
        Ok(())
    }
}
