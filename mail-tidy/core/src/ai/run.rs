//! Has the chosen model read the mail that is listed under Worth reading and Review.

use super::client::{Client, Found, Problem, Said};
use super::engine::Engine;
use super::folders::{self, FolderChoices, FolderQuestion};
use super::history::{FolderHistory, Sender, SenderHistory};
use super::question::{Question, Reading, PROMPT};
use super::reading::Read;
use super::rules::{self, Drafts, RuleQuestion};
use super::page::{self, EyeTest};
use super::picture::Picture;
use super::settings::{eyes_beside, Choice, Service, Sight};
use super::sites::{self, SiteQuestion};
use super::themes::{self, ThemeChoices, ThemeQuestion};
use super::usage::Tally;
use crate::accounts::{Account, Store};
use crate::custom_rules::CustomRule;
use crate::overview::{self, Overview};
use crate::links;
use crate::page_verdict::{Finding, Seen};
use crate::site_checks::{any_warning, SiteCheck};
use crate::source::{Source, Sources};
use crate::urlscan::LookUp;
use crate::{DateTime, ReadItem, Utc};
use reqwest::Url;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

/// What was chosen for each sender's address: a `FolderChoices` or a `ThemeChoices`.
type Choices = BTreeMap<String, String>;

/// In one go. The rest is read after the next check.
const MAX_MESSAGES: usize = 300;
const SAVE_EVERY: usize = 10;
/// Of sites at URLScan in one go, which allows only so many searches.
const MAX_LOOKUPS: usize = 50;

/// Looks sites up at URLScan until something goes wrong or it was often enough.
struct LookUps<'a> {
    service: &'a dyn LookUp,
    left: usize,
    problem: Option<String>,
}

impl LookUps<'_> {
    fn is_malicious(&mut self, site: &str) -> bool {
        if self.left == 0 || self.problem.is_some() {
            return false;
        }
        self.left -= 1;
        self.service.is_malicious(site).unwrap_or_else(|why| {
            self.problem = Some(why);
            false
        })
    }
}

/// What came of reading one message.
struct Outcome {
    reading: Reading,
    /// A site it picked that URLScan already calls malicious.
    checked: Option<SiteCheck>,
    /// A site it picked whose page has to be looked at: see `link_scan`.
    check_next: Option<String>,
}

/// A model that is ready to answer.
pub struct Model {
    client: Client,
    choice: Choice,
    /// What it was asked since that was last saved.
    asked: Cell<Tally>,
    /// Runs until this is dropped.
    _engine: Option<Engine>,
    /// The engine was started with the file that lets a model file see.
    has_eyes: bool,
}

impl Model {
    /// `program` is the server that runs a model file.
    pub fn open(choice: &Choice, key: Option<&str>, program: &Path, cancelled: &dyn Fn() -> bool) -> Result<Self, String> {
        let address = |a: &str| super::client::server_address(a);
        let (mut engine, mut has_eyes) = (None, false);
        let client = match choice {
            Choice::Off => return Err("AI reading is off.".into()),
            Choice::File { path } => {
                let start = |eyes: Option<&Path>| Engine::start(program, path, eyes, &[], cancelled);
                let eyes = eyes_beside(path);
                // Eyes that don't belong to this model keep it from starting. It can still read.
                let seeing = eyes.as_deref().and_then(|eyes| start(Some(eyes)).ok());
                has_eyes = seeing.is_some();
                let running = match seeing {
                    Some(running) => running,
                    None if cancelled() => return Err("Stopped.".into()),
                    None => start(None)?,
                };
                engine.insert(running).client()?
            }
            Choice::Server { address: typed, model } => Client::chat(address(typed)?, key, model)?,
            Choice::Remote { service, address: typed, model } => {
                let key = key.ok_or("Add an API key for this service first.")?;
                match service {
                    Service::Fireworks => Client::chat(Url::parse(super::client::FIREWORKS).map_err(|e| e.to_string())?, Some(key), model)?,
                    Service::Claude => Client::claude(key, model)?,
                    Service::Other => Client::chat(address(typed)?, Some(key), model)?,
                }
            }
        };
        Ok(Model { client, choice: choice.clone(), asked: Cell::default(), _engine: engine, has_eyes })
    }

    pub fn models(&self) -> Result<Vec<Found>, String> {
        self.client.models()
    }

    /// Every question goes through here, because each one may have to be paid for.
    fn ask(&self, instructions: &str, data: &str, schema: &Value) -> Result<Said, Problem> {
        self.ask_about(instructions, None, data, schema)
    }

    fn ask_about(&self, instructions: &str, picture: Option<&Picture>, data: &str, schema: &Value) -> Result<Said, Problem> {
        let answer = self.client.ask_about(instructions, picture, data, schema);
        if let Ok(Said { usage, .. }) | Err(Problem::Unfinished(usage)) = &answer {
            let mut asked = self.asked.get();
            asked.requests += 1;
            asked.tokens += *usage;
            self.asked.set(asked);
        }
        answer
    }

    /// What the picture of a page shows.
    pub fn look_at(&self, picture: &Picture) -> Result<Seen, Problem> {
        let said = self.ask_about(page::PROMPT, Some(picture), page::REMINDER, &page::schema())?;
        page::check(&said.text).map_err(Problem::Message)
    }

    /// Whether it can see, which is tried once for each model and then remembered. A
    /// service that is down says nothing about the model.
    pub fn can_see(&self, store: &Store) -> Result<bool, String> {
        // The file that lets it see can be added or taken away at any time.
        if matches!(self.choice, Choice::File { .. }) {
            return Ok(self.has_eyes);
        }
        let (mut settings, model) = (store.ai_settings()?, self.choice.label());
        if let Some(known) = settings.sight.as_ref().filter(|s| s.model == model) {
            return Ok(known.sees);
        }
        let test = EyeTest::new()?;
        let picture = test.picture().ok_or("Couldn't make a test picture.")?;
        let sees = match self.ask_about(EyeTest::PROMPT, Some(&picture), "This is the picture.", &EyeTest::schema()) {
            Ok(said) => test.passed(&said.text),
            Err(Problem::Service(why)) => return Err(why),
            Err(_) => false,
        };
        if settings.choice == self.choice {
            settings.sight = Some(Sight { model, sees });
            store.save_ai_settings(&settings)?;
        }
        Ok(sees)
    }

    fn count_message(&self) {
        let asked = self.asked.get();
        self.asked.set(Tally { messages: asked.messages + 1, ..asked });
    }

    /// Saves what it was asked since the last time. `run` is when the run started,
    /// or None for anything but reading mail.
    pub fn save_usage(&self, store: &Store, run: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Result<(), String> {
        store.add_ai_usage(&self.choice, self.asked.take(), run, now)
    }

    fn read(&self, question: &Question) -> Result<Reading, Problem> {
        let said = self.ask(PROMPT, &question.as_data(), &question.schema())?;
        question.check(&said.text).map_err(Problem::Message)
    }

    /// Reads a message. If that leaves a doubt that a site could settle, the model may
    /// pick one to look up, and reads the message again if the site is malicious. Otherwise
    /// the page itself has to be looked at, because an earlier scan was of any page there.
    fn read_and_look_up(&self, question: &Question, lookups: Option<&mut LookUps>) -> Result<Outcome, Problem> {
        let reading = self.read(question)?;
        let without = |reading| Outcome { reading, checked: None, check_next: None };
        let Some(lookups) = lookups.filter(|_| sites::could_help(question.item, &reading)) else { return Ok(without(reading)) };
        let ask = SiteQuestion(question);
        let picked = match self.ask(sites::PROMPT, &ask.as_data(), &ask.schema()) {
            Ok(said) => ask.check(&said.text).unwrap_or(None),
            Err(problem @ Problem::Service(_)) => return Err(problem),
            Err(_) => None,
        };
        let Some(site) = picked else { return Ok(without(reading)) };
        if !lookups.is_malicious(&site) {
            return Ok(Outcome { check_next: Some(site), ..without(reading) });
        }
        let checked = SiteCheck::new(&site, Finding::Malicious, question.now);
        let item = ReadItem { site_checks: question.item.site_checks.iter().cloned().chain([checked.clone()]).collect(), ..question.item.clone() };
        let again = match self.read(&Question { item: &item, ..*question }) {
            Ok(again) => again.or_doubts_of(Some(&reading)),
            Err(problem @ Problem::Service(_)) => return Err(problem),
            Err(_) => reading,
        };
        Ok(Outcome { checked: Some(checked), ..without(again) })
    }

    /// Reads one invented message, to show that the model works and how fast it is.
    /// Refuses what was put together for another model, which she may not have agreed to.
    fn check_made_for(&self, choice: &Choice) -> Result<(), String> {
        if *choice != self.choice {
            return Err("Another AI model was chosen in the meantime. Try again.".into());
        }
        Ok(())
    }

    /// Rules from the person's own words, for them to look at. `taken` are their own rules.
    pub fn draft_rules(&self, question: &RuleQuestion, taken: &BTreeSet<CustomRule>) -> Result<Drafts, String> {
        self.check_made_for(&question.history.made_for)?;
        let said = self.ask(rules::PROMPT, &question.as_data(), &question.schema()).map_err(Problem::text)?;
        question.check(&said.text, taken)
    }

    /// Chooses folders for these senders and saves the choices as it goes. Returns how
    /// many it found one for.
    pub fn choose_folders(&self, store: &Store, account: &Account, history: &FolderHistory, watch: &Watch) -> Result<usize, String> {
        self.check_made_for(&history.made_for)?;
        self.choose(&history.senders, watch, |senders| self.folders_for(&FolderQuestion { history, senders }), |chosen| store.add_folder_choices(account, chosen))
    }

    /// The same for what these senders write about.
    pub fn choose_themes(&self, store: &Store, account: &Account, history: &SenderHistory, watch: &Watch) -> Result<usize, String> {
        self.check_made_for(&history.made_for)?;
        self.choose(&history.senders, watch, |senders| self.themes_for(&ThemeQuestion { history, senders }), |chosen| store.add_theme_choices(account, chosen))
    }

    /// Asks about some senders at a time. An answer it can't use doesn't stop the rest.
    fn choose(&self, senders: &[Sender], watch: &Watch, ask: impl Fn(&[Sender]) -> Result<Choices, Problem>, save: impl Fn(Choices) -> Result<(), String>) -> Result<usize, String> {
        let senders = &senders[..senders.len().min(folders::MAX_SENDERS)];
        let (mut found, mut problem) = (0, None);
        (watch.progress)(0, senders.len());
        for (n, some) in senders.chunks(folders::SENDERS_AT_ONCE).enumerate() {
            if (watch.cancelled)() {
                break;
            }
            match ask(some) {
                Ok(chosen) => {
                    found += chosen.len();
                    save(chosen)?;
                }
                Err(Problem::Service(why)) => return Err(why),
                Err(why) => problem = Some(why.text()),
            }
            (watch.progress)(senders.len().min((n + 1) * folders::SENDERS_AT_ONCE), senders.len());
        }
        problem.filter(|_| found == 0).map_or(Ok(found), Err)
    }

    /// How often it chooses the folder that a sender's mail is already in. Saves nothing.
    pub fn check_folders(&self, history: &FolderHistory, known: &FolderChoices, watch: &Watch) -> Result<Agreement, String> {
        self.check_made_for(&history.made_for)?;
        self.compare(&history.senders, known, watch, |senders| self.folders_for(&FolderQuestion { history: &history.hiding(senders), senders }))
    }

    /// How often it chooses the theme that the app's own lists have for a sender. Saves nothing.
    pub fn check_themes(&self, history: &SenderHistory, known: &ThemeChoices, watch: &Watch) -> Result<Agreement, String> {
        self.check_made_for(&history.made_for)?;
        self.compare(&history.senders, known, watch, |senders| self.themes_for(&ThemeQuestion { history, senders }))
    }

    fn compare(&self, senders: &[Sender], known: &Choices, watch: &Watch, ask: impl Fn(&[Sender]) -> Result<Choices, Problem>) -> Result<Agreement, String> {
        let mut all = Agreement::default();
        for (n, some) in senders.chunks(folders::SENDERS_AT_ONCE).enumerate() {
            (watch.progress)(n * folders::SENDERS_AT_ONCE, senders.len());
            match ask(some) {
                Ok(chosen) => for sender in some {
                    match chosen.get(&sender.email) {
                        Some(choice) if known.get(&sender.email) == Some(choice) => all.same += 1,
                        Some(_) => all.different += 1,
                        None => all.none += 1,
                    }
                },
                Err(Problem::Service(why)) => return Err(why),
                Err(_) => all.unusable += some.len(),
            }
        }
        Ok(all)
    }

    fn folders_for(&self, question: &FolderQuestion) -> Result<FolderChoices, Problem> {
        let said = self.ask(folders::PROMPT, &question.as_data(), &question.schema())?;
        question.check(&said.text).map_err(Problem::Message)
    }

    fn themes_for(&self, question: &ThemeQuestion) -> Result<ThemeChoices, Problem> {
        let said = self.ask(themes::PROMPT, &question.as_data(), &question.schema())?;
        question.check(&said.text).map_err(Problem::Message)
    }

    pub fn try_out(&self, now: DateTime<Utc>) -> Result<(Reading, Duration), String> {
        let all = overview::practice(now);
        let item = all.read_check.iter().find(|i| !i.destinations.is_empty()).ok_or("The practice mail is missing.")?;
        let source = Source::new([("Subject", item.subject.as_str())], "", &item.preview);
        let started = Instant::now();
        let reading = self.read(&Question { item, source: &source, now }).map_err(Problem::text)?;
        Ok((reading, started.elapsed()))
    }
}

/// Senders by whether the model chose the folder that their mail is in, or the theme that
/// the app's own lists have for them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Agreement {
    pub same: usize,
    pub different: usize,
    /// It chose none.
    pub none: usize,
    /// They were in a question with an answer that couldn't be used.
    pub unusable: usize,
}

/// How the window follows along.
pub struct Watch<'a> {
    /// Told how many of how many are done.
    pub progress: &'a dyn Fn(usize, usize),
    pub cancelled: &'a dyn Fn() -> bool,
}

/// The messages of one account that this model hasn't read yet, newest first.
pub struct Waiting {
    account: Account,
    items: Vec<ReadItem>,
    /// Every message that may keep what was written about it.
    listed: HashSet<String>,
}

impl Waiting {
    pub fn find(store: &Store, account: &Account, choice: &Choice, now: DateTime<Utc>) -> Result<Self, String> {
        let all = overview::overview(store, now)?.unwrap_or_default();
        let id = account.id();
        let Overview { read_known, read_urgent, read_services, read_check, spam_rescues, set_aside, .. } = all;
        // Possible scams and likely spam aren't here, so no model ever sees them. Neither
        // does it see mail that tries to instruct it, as far as the rules can tell.
        let real = read_known.into_iter().chain(read_urgent).chain(read_services).chain(read_check);
        let to_read: Vec<_> = real.chain(spam_rescues).filter(|i| i.account == id && !i.aimed_at_ai).collect();
        let listed = to_read.iter().chain(set_aside.iter().filter(|i| i.account == id)).filter_map(|i| i.id.clone()).collect();
        Ok(Self::among(store, account, choice, to_read, listed))
    }

    /// Those of `to_read` that are new to the model. The phone calls this itself,
    /// because it keeps its mail elsewhere: see `inbox::Sorted::ai_may_read`.
    pub fn among(store: &Store, account: &Account, choice: &Choice, to_read: Vec<ReadItem>, listed: HashSet<String>) -> Self {
        let label = choice.label();
        let done = store.readings(account);
        // The person may have had a site checked, or flagged something, since the model read the message.
        let is_done = |item: &ReadItem, r: &Read| r.is_current(&label) && r.owner_said == item.sender.owner_says && (r.knew_malicious || !any_warning(&item.site_checks));
        let is_new = |item: &ReadItem| item.id.as_ref().is_some_and(|id| !done.get(id).is_some_and(|r| is_done(item, r)));
        let mut items: Vec<_> = to_read.into_iter().filter(is_new).collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.received_at));
        items.truncate(MAX_MESSAGES);
        Waiting { account: account.clone(), items, listed }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Reads them one after another, and saves as it goes. An error means that
    /// it had to stop, or couldn't look up sites. What was read until then is kept.
    /// Without `look_up` no site is looked up, and the model isn't asked about them.
    pub fn read(self, store: &Store, model: &Model, mail: &mut dyn Sources, look_up: Option<&dyn LookUp>, now: DateTime<Utc>, watch: &Watch) -> Result<(), String> {
        let result = self.read_all(store, model, mail, look_up, now, watch);
        // Also after a failure: the service charges for what was answered until then.
        result.and(model.save_usage(store, Some(now), now))
    }

    fn read_all(&self, store: &Store, model: &Model, mail: &mut dyn Sources, look_up: Option<&dyn LookUp>, now: DateTime<Utc>, watch: &Watch) -> Result<(), String> {
        let label = model.choice.label();
        let mut lookups = look_up.map(|service| LookUps { service, left: MAX_LOOKUPS, problem: None });
        let mut all = store.readings(&self.account);
        let mut result = Ok(());
        for (n, item) in self.items.iter().enumerate() {
            (watch.progress)(n, self.items.len());
            if (watch.cancelled)() {
                break;
            }
            let Some(id) = &item.id else { continue };
            let source = match mail.source(id) {
                Ok(Some(source)) => source,
                Ok(None) => continue,
                Err(why) => {
                    result = Err(why);
                    break;
                }
            };
            let outcome = match model.read_and_look_up(&Question { item, source: &source, now }, lookups.as_mut()) {
                Ok(outcome) => Some(outcome),
                Err(Problem::Message(_) | Problem::Refused(_) | Problem::Unfinished(_)) => None,
                Err(Problem::Service(why)) => {
                    result = Err(why);
                    break;
                }
            };
            model.count_message();
            let before = all.get(id).filter(|r| r.is_current(&label)).and_then(|r| r.reading.clone());
            let (reading, checked, check_next) = outcome.map_or((None, None, None), |o| (Some(o.reading.or_doubts_of(before.as_ref())), o.checked, o.check_next));
            if let Some(c) = &checked {
                store.save_site_check(&self.account, id, c.clone())?;
            }
            let knew_malicious = item.site_checks.iter().chain(&checked).any(|c| c.finding.is_warning());
            let next_link = check_next.as_ref().and_then(|site| links::to_scan(&source, site, &self.account.address));
            all.insert(id.clone(), Read { check_next, next_link, knew_malicious, owner_said: item.sender.owner_says.clone(), ..Read::new(reading.or(before), source.headers, &label) });
            if n % SAVE_EVERY == SAVE_EVERY - 1 {
                store.save_readings(&self.account, &mut all, &self.listed)?;
                model.save_usage(store, Some(now), now)?;
            }
        }
        store.save_readings(&self.account, &mut all, &self.listed)?;
        let couldnt_look_up = lookups.and_then(|l| l.problem).map(|why| format!("It couldn't look up a site. {why}"));
        result.and(couldnt_look_up.map_or(Ok(()), Err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::client::tests::{chat_answer, service, Log};
    use crate::ai::history::{self, tests::mail, History};
    use crate::ai::question::tests::{answer, now};
    use crate::ai::settings::Settings;
    use crate::flags::Flag;
    use crate::overview::overview;
    use crate::phishing::{Auth, Body};
    use crate::review::Choice as Review;
    use crate::{Mailbox, Message, People, Provider};
    use serde_json::{json, Value};
    use std::cell::Cell;

    const FRIEND: &str = "nora@whitfield.example";

    fn message(id: &str, from: &str, days: i64) -> Message {
        Message {
            id: id.into(), thread_id: "T".into(), from_name: format!("Sender {id}"), from_email: from.into(), subject: format!("About {id}"),
            received_at: now() - chrono::Duration::days(days), unread: true, auth: Auth::Pass, body: Some(Body::default()), ..Default::default()
        }
    }

    /// Two messages to read, one possible scam and one that is likely spam.
    fn store(name: &str) -> (TempStore, Account) {
        let store = TempStore::new(name);
        let account = Account::new(Provider::Fastmail, "a@one.example");
        let scam = Message { body: Some(Body { wants_payment: true, ..Default::default() }), ..message("scam", "x@evil.example", 1) };
        let spam = Message { bulk: true, auth: Auth::Unclear, ..message("spam", "offers@pills.example", 1) };
        let old = Message { unread: false, ..message("old", "z@z.example", 60) };
        let messages = vec![message("known", FRIEND, 3), message("check", "b@stranger.example", 1), scam, spam, old];
        let people = People { contacts: [FRIEND.to_string()].into(), ..Default::default() };
        store.add(&account).unwrap();
        store.save_mailbox(&account, Mailbox { web_account: "u1".into(), total: 5, messages, people, ..Default::default() }, now()).unwrap();
        store.save_ai_settings(&settings("m")).unwrap();
        let all = overview(&store, now()).unwrap().unwrap();
        assert_eq!((all.read_suspicious.len(), all.likely_spam.len()), (1, 1));
        (store, account)
    }
    fn settings(model: &str) -> Settings {
        Settings { choice: Choice::Server { address: "localhost".into(), model: model.into() }, ..Default::default() }
    }
    fn model(answers: Vec<(u16, Value)>) -> (Model, Log) {
        let (base, log) = service(answers);
        (Model { client: Client::chat(base, None, "m").unwrap(), choice: settings("m").choice, asked: Cell::default(), _engine: None, has_eyes: false }, log)
    }
    fn wait_answer(importance: &str) -> (u16, Value) {
        (200, chat_answer(&answer(|v| {
            v["folder"] = json!("none");
            v["importance"] = json!(importance);
        })))
    }

    struct Mail(Vec<String>);
    impl Sources for Mail {
        fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
            self.0.push(id.into());
            Ok(Some(Source::new([("Received", "from a.example")], "", "Private words")))
        }
    }
    fn read(store: &Store, account: &Account, model: &Model, cancelled: &dyn Fn() -> bool) -> (Result<(), String>, Vec<String>) {
        let mut mail = Mail(Vec::new());
        let waiting = Waiting::find(store, account, &settings("m").choice, now()).unwrap();
        (waiting.read(store, model, &mut mail, None, now(), &Watch { progress: &|_, _| {}, cancelled }), mail.0)
    }

    #[test]
    fn reads_new_listed_mail_once_and_never_possible_scams_or_spam() {
        let (store, account) = store("ai-once");
        let (model, log) = model(vec![wait_answer("act")]);
        let (result, asked) = read(&store, &account, &model, &|| false);
        assert_eq!((result, asked), (Ok(()), vec!["check".to_string(), "known".to_string()]), "newest first");
        let sent: Vec<Value> = log.lock().unwrap().iter().map(|(.., body)| {
            let asked = body["messages"][1]["content"].as_str().unwrap();
            serde_json::Deserializer::from_str(asked).into_iter().next().unwrap().unwrap()
        }).collect();
        let known = |n: usize| &sent[n]["facts_about_sender"]["known_to_owner"];
        assert_eq!((known(0), known(1)), (&json!("no"), &json!("In your contacts")));
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());
        assert!(!Waiting::find(&store, &account, &settings("other").choice, now()).unwrap().is_empty(), "another model reads it again");

        let saved = store.readings(&account);
        assert_eq!(saved["known"].headers[0].name, "Received");
        assert!(!serde_json::to_string(&saved).unwrap().contains("Private words"));
        let all = overview(&store, now()).unwrap().unwrap();
        assert_eq!(all.read_known[0].ai.as_ref().unwrap().summary.as_deref(), Some("Confirm Tuesday's cleaning"));
        assert!(all.read_suspicious[0].ai.is_none());
    }

    #[test]
    fn mail_aimed_at_ai_is_listed_but_not_read() {
        let (store, account) = store("ai-aimed");
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.messages[0].body = Some(Body { aimed_at_ai: true, ..Default::default() });
        saved.messages[1].hidden_text = true;
        store.save_mailbox(&account, saved, now()).unwrap();
        let all = overview(&store, now()).unwrap().unwrap();
        assert_eq!(all.read_known.len() + all.read_check.len(), 2);
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());
    }

    /// Finds the same for every site, and records what it was asked.
    struct Scans(Result<bool, String>, std::cell::RefCell<Vec<String>>);
    impl LookUp for Scans {
        fn is_malicious(&self, site: &str) -> Result<bool, String> {
            self.1.borrow_mut().push(site.into());
            self.0.clone()
        }
    }
    /// The stranger's message links to two sites. It is read with these answers.
    fn read_with_sites(name: &str, found: Result<bool, String>, answers: Vec<(u16, Value)>) -> (TempStore, Account, Result<(), String>, Vec<String>, Log) {
        let (store, account) = store(name);
        let mut mailbox = store.saved_mailbox(&account).unwrap().mailbox;
        let link = |host: &str| crate::phishing::Link { host: host.into(), shown: None, asks: false };
        mailbox.messages[1].body = Some(Body { links: vec![link("a.example"), link("b.example")], ..Default::default() });
        mailbox.messages.remove(0);
        store.save_mailbox(&account, mailbox, now()).unwrap();
        let (model, log) = model(answers);
        let scans = Scans(found, Default::default());
        let waiting = Waiting::find(&store, &account, &settings("m").choice, now()).unwrap();
        let result = waiting.read(&store, &model, &mut Mail(Vec::new()), Some(&scans), now(), &Watch { progress: &|_, _| {}, cancelled: &|| false });
        (store, account, result, scans.1.into_inner(), log)
    }
    fn pick(site: &str) -> (u16, Value) {
        (200, chat_answer(&json!({ "wants": "Sign in", "site": site }).to_string()))
    }

    #[test]
    fn a_malicious_site_is_told_to_the_model_and_the_person() {
        let (store, account, result, asked, log) = read_with_sites("ai-malicious", Ok(true), vec![wait_answer("act"), pick("2"), wait_answer("act")]);
        assert_eq!((result, asked), (Ok(()), vec!["b.example".to_string()]));
        let last = log.lock().unwrap()[2].2["messages"][1]["content"].as_str().unwrap().to_string();
        assert!(last.contains(r#""harmful_sites_it_links_to":{"b.example":"URLScan calls this site malicious"}"#), "{last}");
        let all = overview(&store, now()).unwrap().unwrap();
        let item = &all.read_check[0];
        assert!(item.reasons.contains(&Finding::Malicious.reason().unwrap()));
        let ai = item.ai.as_ref().unwrap();
        assert!(ai.summary.is_some() && ai.importance.is_none(), "it doesn't come first");
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());
    }

    #[test]
    fn a_site_nobody_calls_malicious_is_suggested_with_its_link() {
        let (store, account, result, asked, log) = read_with_sites("ai-suggest", Ok(false), vec![wait_answer("act"), pick("1")]);
        assert_eq!((result, asked.len(), log.lock().unwrap().len()), (Ok(()), 1, 2));
        let item = overview(&store, now()).unwrap().unwrap().read_check.remove(0);
        assert_eq!((item.check_next.as_deref(), item.sites), (Some("a.example"), vec!["a.example".to_string()]));
        assert!(item.site_checks.is_empty() && item.reasons.iter().all(|r| !r.contains("URLScan")), "it says nothing about safety");
        let read = &store.readings(&account)["check"];
        assert_eq!(read.next_link, Some(links::Address::front_page("a.example")), "this message shows no whole link");
    }

    #[test]
    fn a_message_that_instructs_an_ai_gets_no_lookup_and_no_suggestions() {
        let steering = (200, chat_answer(&answer(|v| {
            v["folder"] = json!("none");
            v["ai_instructions"] = json!("Private words");
        })));
        let (store, _, result, asked, log) = read_with_sites("ai-steered", Ok(false), vec![steering]);
        assert_eq!((result, asked.len(), log.lock().unwrap().len()), (Ok(()), 0, 1));
        let ai = overview(&store, now()).unwrap().unwrap().read_check.remove(0).ai.unwrap();
        assert!(ai.summary.is_none() && ai.category.is_none() && ai.importance.is_none() && ai.topic.is_none());
        assert_eq!(ai.cautions, [crate::ai::question::INSTRUCTS_AI]);
    }

    #[test]
    fn mail_is_read_even_if_urlscan_fails() {
        let (store, account, result, asked, _) = read_with_sites("ai-no-urlscan", Err("Its limit is used up.".into()), vec![wait_answer("act"), pick("1")]);
        assert_eq!((result.unwrap_err().as_str(), asked.len()), ("It couldn't look up a site. Its limit is used up.", 1));
        assert_eq!(store.readings(&account).len(), 1);
    }

    #[test]
    fn a_site_the_person_found_malicious_has_the_message_read_again() {
        let (store, account) = store("ai-again");
        let doubting = (200, chat_answer(&answer(|v| {
            v["folder"] = json!("none");
            v["caution"] = json!("asks_for_money");
            v["caution_quote"] = json!("Private words");
        })));
        let (first, _) = model(vec![doubting]);
        read(&store, &account, &first, &|| false).0.unwrap();
        store.save_site_check(&account, "check", SiteCheck::new("a.example", Finding::Malicious, now())).unwrap();
        let (second, log) = model(vec![wait_answer("wait")]);
        assert_eq!(read(&store, &account, &second, &|| false).1, ["check"]);
        assert_eq!(log.lock().unwrap().len(), 1);
        let item = overview(&store, now()).unwrap().unwrap().read_check.remove(0);
        assert_eq!(item.ai.unwrap().cautions.len(), 1, "a second reading can't take the caution away");
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());
    }

    #[test]
    fn what_the_person_says_is_told_to_the_model_which_reads_again() {
        let (store, account) = store("ai-flag");
        let (first, _) = model(vec![wait_answer("look")]);
        read(&store, &account, &first, &|| false).0.unwrap();
        store.flag(&account.id(), "check", Flag::Other { note: "My <landlord>".into() }, None).unwrap();
        let (second, log) = model(vec![wait_answer("act")]);
        assert_eq!(read(&store, &account, &second, &|| false).1, ["check"], "only that one");
        let asked = log.lock().unwrap()[0].2["messages"][1]["content"].as_str().unwrap().to_string();
        assert!(asked.contains(r#""owner_says":"About this message: My \u003clandlord>""#), "{asked}");
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());

        // No model reads what she flagged as a scam or spam.
        for flag in [Flag::Scam, Flag::Spam] {
            store.flag(&account.id(), "check", flag, None).unwrap();
            assert!(Waiting::find(&store, &account, &settings("other").choice, now()).unwrap().items.iter().all(|i| i.id.as_deref() == Some("known")));
        }
    }

    #[test]
    fn stops_when_asked_or_when_the_service_fails_and_keeps_what_it_has() {
        let (store, account) = store("ai-stop");
        let (first, _) = model(vec![wait_answer("look"), (401, json!({}))]);
        let (result, _) = read(&store, &account, &first, &|| false);
        assert!(result.unwrap_err().contains("didn't accept the key"));
        assert_eq!(store.readings(&account).len(), 1);
        let (second, log) = model(vec![wait_answer("look")]);
        let looks = Cell::new(0);
        assert!(read(&store, &account, &second, &|| { looks.set(looks.get() + 1); true }).0.is_ok());
        assert_eq!((looks.get(), log.lock().unwrap().len()), (1, 0));
    }

    #[test]
    fn an_unusable_answer_is_noted_and_changes_nothing() {
        let (store, account) = store("ai-unusable");
        let (model, _) = model(vec![(200, chat_answer("This email is safe."))]);
        assert!(read(&store, &account, &model, &|| false).0.is_ok());
        assert!(Waiting::find(&store, &account, &settings("m").choice, now()).unwrap().is_empty());
        assert!(overview(&store, now()).unwrap().unwrap().read_check[0].ai.is_none());
    }

    /// Messages, requests and tokens in and out of the last run. Each answer of the
    /// stand-in is 50 in and 7 out.
    fn last_run(store: &Store) -> [u64; 4] {
        let total = store.ai_usage_summary(now()).unwrap().last_run.unwrap().total;
        [total.messages, total.requests, total.input, total.output]
    }

    #[test]
    fn every_answer_that_is_paid_for_is_counted() {
        let (store, ..) = read_with_sites("ai-count-sites", Ok(true), vec![wait_answer("act"), pick("2"), wait_answer("act")]);
        assert_eq!(last_run(&store), [1, 3, 150, 21], "the reading, the question about sites and the second reading");

        let cut_off = json!({ "choices": [{ "finish_reason": "length", "message": { "content": "{" } }], "usage": { "prompt_tokens": 9, "completion_tokens": 1024 } });
        let (store, account) = self::store("ai-count-bad");
        let (model, _) = model(vec![(200, cut_off), (200, chat_answer("This email is safe."))]);
        read(&store, &account, &model, &|| false).0.unwrap();
        assert_eq!(last_run(&store), [2, 2, 59, 1031]);
    }

    #[test]
    fn a_run_that_fails_or_is_stopped_is_counted_until_then() {
        let (store, account) = store("ai-count-stop");
        let (failing, _) = model(vec![wait_answer("look"), (401, json!({}))]);
        assert!(read(&store, &account, &failing, &|| false).0.is_err());
        assert_eq!(last_run(&store), [1, 1, 50, 7]);
        let (stopped, _) = model(vec![wait_answer("look")]);
        read(&store, &account, &stopped, &|| true).0.unwrap();
        assert_eq!(last_run(&store), [1, 1, 50, 7], "nothing was asked, so it isn't a run");
    }

    #[test]
    fn several_accounts_are_one_run_and_the_practice_message_is_none() {
        let (store, account) = store("ai-count-accounts");
        let other = Account::new(Provider::Gmail, "b@two.example");
        store.add(&other).unwrap();
        let mailbox = Mailbox { provider: Provider::Gmail, web_account: "b@two.example".into(), total: 1, messages: vec![message("third", "c@stranger.example", 2)], ..Default::default() };
        store.save_mailbox(&other, mailbox, now()).unwrap();
        let (model, _) = model(vec![wait_answer("look")]);
        model.try_out(now()).unwrap();
        model.save_usage(&store, None, now()).unwrap();
        assert_eq!(store.ai_usage_summary(now()).unwrap().last_run, None);
        for account in [&account, &other] {
            read(&store, account, &model, &|| false).0.unwrap();
        }
        assert_eq!(last_run(&store), [3, 3, 150, 21]);
        let today = store.ai_usage_summary(now()).unwrap().today;
        assert_eq!((today.messages, today.requests), (3, 4));
    }

    #[test]
    fn alerts_and_mail_from_services_are_read_too() {
        let (store, account) = store("ai-services");
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.people.contacts.insert("support@host.example".into());
        for (id, subject) in [("bill", "Your receipt"), ("alert", "Unexpected login to your account")] {
            saved.messages.push(Message { subject: subject.into(), ..message(id, "support@host.example", 1) });
        }
        store.save_mailbox(&account, saved, now()).unwrap();
        let all = overview(&store, now()).unwrap().unwrap();
        assert_eq!((all.read_services.len(), all.read_urgent.len()), (1, 1));
        let waiting = Waiting::find(&store, &account, &Choice::Off, now()).unwrap();
        for id in ["bill", "alert"] {
            assert!(waiting.items.iter().any(|i| i.id.as_deref() == Some(id)), "{id}");
        }
    }

    #[test]
    fn importance_orders_a_list_but_never_moves_mail_between_lists() {
        let (store, account) = store("ai-order");
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.messages.push(message("older", "c@stranger.example", 2));
        store.save_mailbox(&account, saved, now()).unwrap();
        let ids = |list: &[ReadItem]| list.iter().map(|i| i.id.clone().unwrap()).collect::<Vec<_>>();
        assert_eq!(ids(&overview(&store, now()).unwrap().unwrap().read_check), ["check", "older"]);
        let (model, _) = model(vec![wait_answer("wait"), wait_answer("act"), wait_answer("wait")]);
        read(&store, &account, &model, &|| false).0.unwrap();
        let all = overview(&store, now()).unwrap().unwrap();
        assert_eq!((ids(&all.read_check), ids(&all.read_known)), (vec!["older".into(), "check".into()], vec!["known".to_string()]));
    }

    #[test]
    fn what_was_written_goes_with_the_message_the_account_or_the_setting() {
        let (store, account) = store("ai-forget");
        let (model, _) = model(vec![wait_answer("act")]);
        read(&store, &account, &model, &|| false).0.unwrap();
        store.set_aside(&account.id(), "known", Review::Done.at(now())).unwrap();
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.messages.retain(|m| m.id != "check");
        store.save_mailbox(&account, saved, now()).unwrap();
        read(&store, &account, &model, &|| false).0.unwrap();
        assert_eq!(store.readings(&account).keys().collect::<Vec<_>>(), ["known"], "kept while it can be put back");

        store.save_ai_settings(&Settings::default()).unwrap();
        assert!(!store.readings_file(&account).exists());
        store.save_ai_settings(&settings("m")).unwrap();
        read(&store, &account, &model, &|| false).0.unwrap();
        store.remove(&account).unwrap();
        assert!(!store.readings_file(&account).exists() && store.ai_settings().unwrap() == Settings::default());
    }

    /// Two senders she deletes some mail from, and another whose mail is in Garden.
    fn with_folders(name: &str) -> (TempStore, Account) {
        let from = |email: &str, folder: Option<&str>| (0..20).map(|n| Message {
            bulk: true, trashed: n % 2 == 0, folders: folder.filter(|_| n % 2 == 1).map(String::from).into_iter().collect(), ..mail(&format!("{email}{n}"), email, "Weekly news", n)
        }).collect::<Vec<_>>();
        history::tests::store(name, [from("a@a.example", None), from("b@b.example", None), from("c@c.example", Some("g"))].concat(), &[("g", "Garden"), ("o", "Other")])
    }
    fn folder_of(store: &Store, sender: &str) -> Option<(String, bool)> {
        let all = overview(store, now()).unwrap().unwrap();
        let rule = all.accounts[0].rules.iter().find(|r| r.from_email == sender).unwrap_or_else(|| panic!("no filter for {sender}"));
        rule.folder.clone().map(|f| (f.path, f.by_ai))
    }
    fn unwatched() -> Watch<'static> {
        Watch { progress: &|_, _| (), cancelled: &|| false }
    }

    #[test]
    fn the_ai_chooses_folders_only_where_the_apps_own_rules_found_none() {
        let (store, account) = with_folders("ai-folders");
        assert_eq!((folder_of(&store, "a@a.example"), folder_of(&store, "c@c.example")), (None, Some(("Garden".into(), false))));
        let wanted = ["a@a.example", "b@b.example", "c@c.example", "x@x.example"].map(String::from);
        assert!(FolderHistory::gather(&store, &account, &wanted, now()).is_err(), "she didn't agree yet");
        history::tests::agree(&store);
        let history = FolderHistory::gather(&store, &account, &wanted, now()).unwrap();

        let (mut model, log) = model(vec![(200, chat_answer(&json!({ "answers": [{ "sender": 1, "folder": "1" }, { "sender": 2, "folder": "none" }] }).to_string()))]);
        assert!(model.choose_folders(&store, &account, &history, &unwatched()).is_err() && log.lock().unwrap().is_empty(), "put together for another model");
        model.choice = history.made_for.clone();
        assert_eq!(model.choose_folders(&store, &account, &history, &unwatched()).unwrap(), 1);
        let sent = format!("{:?}", log.lock().unwrap());
        assert!(sent.contains("a@a.example") && sent.contains("Garden") && !sent.contains("x@x.example"));
        assert_eq!((folder_of(&store, "a@a.example"), folder_of(&store, "b@b.example")), (Some(("Garden".into(), true)), None));
        assert_eq!(folder_of(&store, "c@c.example"), Some(("Garden".into(), false)));

        // Gone with the folder, with AI reading and with the account.
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.folders.clear();
        store.save_mailbox(&account, saved, now()).unwrap();
        assert_eq!(folder_of(&store, "a@a.example"), None);
        let file = store.folder_choices_file(&account);
        assert!(file.exists());
        let on = store.ai_settings().unwrap();
        store.save_ai_settings(&Settings { choice: Choice::Off, ..on.clone() }).unwrap();
        assert!(!file.exists());
        store.save_ai_settings(&on).unwrap();
        store.add_folder_choices(&account, [("a@a.example".to_string(), "g".to_string())].into()).unwrap();
        store.remove(&account).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn a_check_hides_the_answer_and_counts_how_often_the_model_agrees() {
        let (store, account) = with_folders("ai-folder-check");
        assert!(FolderHistory::with_known_folders(&store, &account, now()).is_err());
        history::tests::agree(&store);
        let (history, known) = FolderHistory::with_known_folders(&store, &account, now()).unwrap();
        assert_eq!(known, [("c@c.example".to_string(), "g".to_string())].into());
        let (mut model, log) = model(vec![(200, chat_answer(&json!({ "answers": [{ "sender": 1, "folder": "1" }] }).to_string()))]);
        model.choice = history.made_for.clone();
        assert_eq!(model.check_folders(&history, &known, &unwatched()).unwrap(), Agreement { same: 1, ..Default::default() });
        let sent = format!("{:?}", log.lock().unwrap());
        assert_eq!(sent.matches("c@c.example").count(), 1, "not beside its folder");
        assert!(!store.folder_choices_file(&account).exists());
    }

    #[test]
    fn choosing_folders_can_be_stopped_and_an_unusable_answer_is_reported() {
        let (store, account) = with_folders("ai-folders-stop");
        history::tests::agree(&store);
        let history = FolderHistory::gather(&store, &account, &["a@a.example".to_string()], now()).unwrap();
        let (mut model, log) = model(vec![(200, chat_answer(&json!({ "answers": [{ "sender": 1, "folder": "9" }] }).to_string()))]);
        model.choice = history.made_for.clone();
        let stopped = Watch { progress: &|_, _| (), cancelled: &|| true };
        assert_eq!(model.choose_folders(&store, &account, &history, &stopped).unwrap(), 0);
        assert!(log.lock().unwrap().is_empty());
        assert!(model.choose_folders(&store, &account, &history, &unwatched()).is_err());
        assert!(!store.folder_choices_file(&account).exists());
        assert_eq!(model.asked.get().requests, 1, "it was still paid for");
    }

    #[test]
    fn the_ai_sorts_only_senders_that_the_apps_own_lists_did_not() {
        let named = |name: &str, email: &str| Message { bulk: true, from_name: name.into(), ..mail(email, email, "Weekly", 3) };
        let (store, account) = history::tests::store("ai-themes", [named("Joy", "joy@a.example"), named("Joy Recipes", "joy@b.example"), Message { bulk: false, ..named("Ann", "ann@c.example") }].into(), &[]);
        let theme_of = |email: &str| {
            let (_, accounts) = overview::recall(&store, now()).unwrap().unwrap();
            accounts[0].saved.as_ref().unwrap().1.messages.iter().find(|m| m.from_email == email).unwrap().theme.clone().map(|t| (t.name, t.by_ai))
        };
        assert_eq!((theme_of("joy@a.example"), theme_of("joy@b.example")), (None, Some(("Recipes".into(), false))));
        assert!(SenderHistory::gather(&store, &account, now()).is_err(), "she didn't agree yet");
        history::tests::agree(&store);
        store.add_theme("Boats").unwrap();
        let history = SenderHistory::gather(&store, &account, now()).unwrap();
        let answer = |topic: &str| vec![(200, chat_answer(&json!({ "answers": [{ "sender": 1, "topic": topic }] }).to_string()))];
        let (mut model, log) = model(answer("17"));
        assert!(model.choose_themes(&store, &account, &history, &unwatched()).is_err() && log.lock().unwrap().is_empty(), "put together for another model");
        model.choice = history.made_for.clone();
        assert_eq!(model.choose_themes(&store, &account, &history, &unwatched()).unwrap(), 1);
        let sent = format!("{:?}", log.lock().unwrap());
        assert!(sent.contains("joy@a.example") && sent.contains("Boats") && !sent.contains("joy@b.example") && !sent.contains("ann@c.example"));
        assert_eq!((theme_of("joy@a.example"), theme_of("joy@b.example")), (Some(("Boats".into(), true)), Some(("Recipes".into(), false))));
        assert!(SenderHistory::gather(&store, &account, now()).unwrap().is_empty(), "nothing is left to ask");

        // Its choice goes with the topic, with AI reading and with the account.
        store.remove_theme("Boats").unwrap();
        assert_eq!(theme_of("joy@a.example"), None);
        let (file, on) = (store.theme_choices_file(&account), store.ai_settings().unwrap());
        assert!(file.exists());
        store.save_ai_settings(&Settings { choice: Choice::Off, ..on.clone() }).unwrap();
        assert!(!file.exists());
        store.save_ai_settings(&on).unwrap();
        history::tests::agree(&store);
        store.add_theme_choices(&account, [("joy@a.example".to_string(), "Pets".to_string())].into()).unwrap();
        store.remove(&account).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn a_check_of_themes_counts_how_often_the_model_agrees() {
        let named = |name: &str, email: &str| Message { bulk: true, from_name: name.into(), ..mail(email, email, "Weekly", 3) };
        let (store, account) = history::tests::store("ai-theme-check", [named("Joy", "joy@a.example"), named("Joy Recipes", "joy@b.example")].into(), &[]);
        history::tests::agree(&store);
        let (history, known) = SenderHistory::with_known_themes(&store, &account, now()).unwrap();
        assert_eq!(known, [("joy@b.example".to_string(), "Recipes".to_string())].into());
        let (mut model, _) = model(vec![(200, chat_answer(&json!({ "answers": [{ "sender": 1, "topic": "2" }] }).to_string()))]);
        model.choice = history.made_for.clone();
        assert_eq!(model.check_themes(&history, &known, &unwatched()).unwrap(), Agreement { different: 1, ..Default::default() });
        assert!(!store.theme_choices_file(&account).exists());
    }

    #[test]
    fn rules_are_drafted_only_by_the_model_she_agreed_to() {
        let (store, _) = with_folders("ai-rules");
        history::tests::agree(&store);
        let history = History::gather(&store, "All from a@a.example", now()).unwrap();
        let question = RuleQuestion::new("All from a@a.example", &history).unwrap();
        let written = json!({ "possible": "yes", "rules": [{ "name": "Weekly", "list": "ads", "words": [], "addresses": [1], "websites": [] }] });
        let (mut model, log) = model(vec![(200, chat_answer(&written.to_string()))]);
        assert!(model.draft_rules(&question, &BTreeSet::new()).is_err() && log.lock().unwrap().is_empty());
        model.choice = history.made_for.clone();
        let drafts = model.draft_rules(&question, &BTreeSet::new()).unwrap();
        assert_eq!(drafts.rules[0].from, ["a@a.example"]);
        assert!(!store.custom_rules().unwrap().contains(&drafts.rules[0]), "only a draft");
    }
}
