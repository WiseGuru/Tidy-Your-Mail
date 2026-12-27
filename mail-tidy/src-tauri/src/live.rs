//! Receives mail as it arrives, with a thread for each account: it waits for word from the
//! mail service, has the core read what changed, and tells the window. It only holds
//! connections that read. Nothing here can change mail.

use crate::accounts::{self, SignIn};
use crate::{ai, background, main_window_is_shown, notify, store, Busy};
use chrono::Utc;
use mail_tidy_core::accounts::{Account, Store};
use mail_tidy_core::arrivals::{worth_telling, Key};
use mail_tidy_core::overview;
use mail_tidy_core::problem::{Kind, Problem};
use mail_tidy_core::update::{Checked, Connection, Reach};
use mail_tidy_core::waiting::Word;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Mail often comes with several signs of it, so they are gathered for a moment. That also
/// limits what a service that never stops calling can cause.
const GATHER: Duration = Duration::from_secs(2);
/// iCloud only says when the inbox changes.
const EVERYWHERE: Duration = Duration::from_secs(15 * 60);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LAST_RETRY: Duration = Duration::from_secs(5 * 60);
/// A connection that is cut now and then is nothing to bother anyone with.
const TRIES_BEFORE_SAYING: u32 = 4;

/// What the window shows about receiving mail.
#[derive(Clone, Default, Serialize)]
pub struct Status {
    receiving: bool,
    /// Why not, once that has gone on for a while.
    problem: Option<String>,
}

#[derive(Default)]
struct Watch {
    stop: AtomicBool,
    status: Mutex<Status>,
}

impl Watch {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// By account id.
#[derive(Default)]
pub struct Live {
    watches: Mutex<HashMap<String, Arc<Watch>>>,
    /// Messages that arrived and that no notification has named yet.
    new: Mutex<HashSet<Key>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing is left half changed by a panic while one of these is held.
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    /// For an account that is disconnected, or gets another sign-in. Its thread ends within
    /// a second or two, and saves nothing for an account that is gone.
    pub fn stop(&self, account: &str) {
        if let Some(watch) = lock(&self.watches).remove(account) {
            watch.stop.store(true, Ordering::SeqCst);
        }
        lock(&self.new).retain(|(of, _)| of != account);
    }
}

/// Starts receiving mail for every connected account that isn't doing so yet. Says how it
/// is going, by account id.
#[tauri::command]
pub async fn receive_mail(app: AppHandle) -> Result<HashMap<String, Status>, String> {
    background(move || {
        let live = app.state::<Live>();
        let mut watches = lock(&live.watches);
        for account in store(&app)?.list()? {
            watches.entry(account.id()).or_insert_with(|| {
                let watch = Arc::new(Watch::default());
                let (app, seen) = (app.clone(), watch.clone());
                std::thread::spawn(move || watch_account(&app, &account, &seen));
                watch
            });
        }
        Ok(watches.iter().map(|(id, watch)| (id.clone(), lock(&watch.status).clone())).collect())
    })
    .await
}

/// A connection that can only read.
pub fn connect(store: &Store, account: &Account) -> Result<Connection, Problem> {
    match accounts::load(account)? {
        SignIn::Fastmail(token) => Connection::fastmail(&token),
        SignIn::Google(credentials) => Connection::gmail(credentials, store, account),
        SignIn::ICloud(s) => Connection::icloud(&s.address, &s.password),
    }
}

#[derive(Serialize, Clone)]
struct About<'a> {
    account: &'a str,
    #[serde(flatten)]
    status: Status,
}

fn say(app: &AppHandle, account: &Account, watch: &Watch, status: Status) {
    if !watch.stopped() {
        *lock(&watch.status) = status.clone();
        let _ = app.emit("receiving", About { account: &account.id(), status });
    }
}

fn watch_account(app: &AppHandle, account: &Account, watch: &Watch) {
    let mut watcher = Watcher { app, account, watch, cursor: None, looked_everywhere: Instant::now(), tells: false, failed: 0 };
    let mut wait = FIRST_RETRY;
    while !watch.stopped() {
        let problem = match watcher.receive() {
            Ok(()) => continue,
            Err(problem) => problem,
        };
        if watcher.failed == 0 {
            wait = FIRST_RETRY;
        }
        watcher.failed += 1;
        // Trying a refused password again and again could lock the person out of the account.
        let ends = problem.kind == Kind::SignIn;
        let status = Status { receiving: false, problem: (ends || watcher.failed >= TRIES_BEFORE_SAYING).then_some(problem.text) };
        say(app, account, watch, status);
        if ends {
            // Until the person checks mail or signs in again, which starts a new thread.
            let live = app.state::<Live>();
            let mut watches = lock(&live.watches);
            if watches.get(&account.id()).is_some_and(|now| std::ptr::eq(now.as_ref(), watch)) {
                watches.remove(&account.id());
            }
            return;
        }
        let until = Instant::now() + wait;
        while Instant::now() < until && !watch.stopped() {
            std::thread::sleep(Duration::from_secs(1));
        }
        wait = (wait * 2).min(LAST_RETRY);
    }
}

struct Watcher<'a> {
    app: &'a AppHandle,
    account: &'a Account,
    watch: &'a Watch,
    /// Where the last look ended.
    cursor: Option<String>,
    looked_everywhere: Instant,
    /// Not before the first look: that finds what came while the app was closed.
    tells: bool,
    /// How often in a row receiving mail failed.
    failed: u32,
}

impl Watcher<'_> {
    /// Until the person ends it, or the computer was asleep and everything has to be
    /// connected again.
    fn receive(&mut self) -> Result<(), Problem> {
        let store = store(self.app)?;
        let mut connection = connect(&store, self.account)?;
        // Before the first look, so that nothing can arrive unnoticed in between.
        let mut listener = connection.listener()?;
        self.look(&store, &mut connection)?;
        self.failed = 0;
        say(self.app, self.account, self.watch, Status { receiving: true, problem: None });
        let stopped = || self.watch.stopped();
        loop {
            match listener.wait(&stopped)? {
                Word::Stopped | Word::Woke => return Ok(()),
                Word::Quiet if self.looked_everywhere.elapsed() < EVERYWHERE => {}
                Word::Quiet => self.look(&store, &mut connection)?,
                Word::Look => {
                    if listener.is_told() {
                        std::thread::sleep(GATHER);
                    }
                    self.look(&store, &mut connection)?;
                }
            }
        }
    }

    fn look(&mut self, store: &Store, connection: &mut Connection) -> Result<(), Problem> {
        if !connection.has_news(self.cursor.as_deref())? {
            self.tells = true;
            return Ok(());
        }
        let everywhere = self.cursor.is_none() || self.looked_everywhere.elapsed() >= EVERYWHERE;
        let checked = {
            let busy = self.app.state::<Busy>();
            let _guard = busy.wait();
            // Disconnecting holds the same guard, so from here on the account stays.
            if self.watch.stopped() || store.find(&self.account.id()).is_err() {
                return Ok(());
            }
            connection.check(store, self.account, None, if everywhere { Reach::Everywhere } else { Reach::Near }, &|_, _, _| {})?
        };
        if everywhere {
            self.looked_everywhere = Instant::now();
        }
        let Checked { new, cursor, .. } = checked;
        self.cursor = cursor;
        if self.tells {
            let id = self.account.id();
            lock(&self.app.state::<Live>().new).extend(new.into_iter().map(|message| (id.clone(), message)));
        }
        self.tells = true;
        let shown = main_window_is_shown(self.app);
        // An open window has the AI read, and shows how far it is.
        let _ = self.app.emit("mail-changed", shown);
        tell(self.app);
        if !shown {
            // Alerts gives the reason once the window reads with it.
            let _ = ai::read_unseen(self.app);
        }
        Ok(())
    }
}

/// Notifies the person of what arrived and is worth it. The rest waits for the AI, which may
/// find it important, and is forgotten once it is old.
pub fn tell(app: &AppHandle) {
    let live = app.state::<Live>();
    let mut new = lock(&live.new);
    if new.is_empty() {
        return;
    }
    let Ok(store) = store(app) else { return };
    // Someone who looks at the window sees it there.
    let is_seen = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    if is_seen || !store.background().is_ok_and(|b| b.notifies) {
        new.clear();
        return;
    }
    let Ok(Some(all)) = overview::overview(&store, Utc::now()) else { return };
    let found = worth_telling(&all, &new, Utc::now());
    match &found[..] {
        [] => {}
        // The core has cleaned both of characters that hide or reorder text.
        [(_, one)] => notify(app, if one.from_name.is_empty() { &one.from_email } else { &one.from_name }, &one.subject),
        several => notify(app, "Mail Tidy", &format!("{} new messages that may need you", several.len())),
    }
    for (key, _) in &found {
        new.remove(key);
    }
    // Enough for the AI to get to it, without growing for as long as the app runs.
    const MOST: usize = 500;
    if new.len() > MOST {
        new.clear();
    }
}
