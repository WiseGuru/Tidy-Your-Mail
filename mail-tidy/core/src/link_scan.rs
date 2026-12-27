//! Looks at the page behind the main link of doubtful mail, without asking each time,
//! if the person turned that on. `links` leaves out what could name them, URLScan opens
//! the page, a model that can see says what it shows, and `page_verdict` decides.
//!
//! Which link: for mail a model reads, the one on the site it picked. For possible
//! scams, which no model reads, the first that asks for something. Mail that is
//! already obviously a scam has no `sites`, so it isn't here.

use crate::accounts::{Account, Store};
use crate::ai::picture::Picture;
use crate::flags::Flag;
use crate::links::{self, Address};
use crate::overview::{overview, Overview};
use crate::page_verdict::{judge, Finding, Page, Seen, Why};
use crate::phishing::{domain_of, registered, MAILING_SERVICES};
use crate::site_checks::SiteCheck;
use crate::source::Sources;
use crate::urlscan::{Refusal, Scanner};
use crate::{write_private, DateTime, ReadItem, Utc};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::time::Instant;

/// In one go. The rest is looked at after the next check of mail.
const MAX_SCANS: usize = 10;
/// Private scans left alone each day, so that the person can still start some.
pub const RESERVE: u64 = 10;
/// Fake pages rarely last longer, so an older one would only use up a scan.
const MAX_AGE_DAYS: i64 = 14;
const LOOK: std::time::Duration = std::time::Duration::from_millis(200);
pub(crate) const FILE: &str = "link-checks.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The person agreed to have links scanned without being asked each time.
    #[serde(default)]
    pub automatic: bool,
}

impl Store {
    pub fn link_settings(&self) -> Result<Settings, String> {
        match fs::read(self.file(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "The saved choice about checking links is damaged. Choose again in Settings.".into()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(format!("Couldn't read the choice about checking links: {e}")),
        }
    }

    pub fn save_link_settings(&self, settings: Settings) -> Result<(), String> {
        let bytes = serde_json::to_vec(&settings).map_err(|e| e.to_string())?;
        write_private(&self.file(FILE), &bytes).map_err(|e| format!("Couldn't save the choice about checking links: {e}"))
    }
}

/// One message's link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToScan {
    pub account: Account,
    pub message: String,
    /// The site as the message lists it.
    pub site: String,
    pub address: Address,
    /// The link leads to the confirmed site of whoever sent the message.
    pub senders_own: bool,
}

impl ToScan {
    /// `sender` is the address of whoever sent the message, if it is confirmed.
    pub fn new(account: &Account, sender: Option<&str>, message: &str, site: &str, address: Address) -> Self {
        let sender = sender.and_then(domain_of);
        ToScan { account: account.clone(), message: message.into(), site: site.into(), address, senders_own: sender.is_some() && registered(site) == sender }
    }
}

fn confirmed(item: &ReadItem) -> Option<&str> {
    item.confirmed.then_some(item.from_email.as_str())
}

pub struct Watch<'a> {
    /// How many are done, and of how many.
    pub progress: &'a dyn Fn(usize, usize),
    pub cancelled: &'a dyn Fn() -> bool,
}

/// What a model says a picture shows. None if there is no model that can see.
pub type Look<'a> = &'a dyn Fn(&Picture) -> Option<Seen>;

/// Opens an account's mail.
pub type OpenMail<'a> = &'a mut dyn FnMut(&Account) -> Result<Box<dyn Sources>, String>;

/// The links to look at now, newest mail first. `mail` opens an account, which only
/// possible scams need.
pub fn waiting(store: &Store, mail: OpenMail, now: DateTime<Utc>) -> Result<Vec<ToScan>, String> {
    let Some(all) = overview(store, now)? else { return Ok(Vec::new()) };
    let Overview { read_known, read_urgent, read_services, read_check, spam_rescues, read_suspicious, .. } = &all;
    let is_new = |i: &&ReadItem| i.site_checks.is_empty() && !i.aimed_at_ai && now - i.received_at < Duration::days(MAX_AGE_DAYS);
    let unsettled = |i: &&ReadItem| !i.flag.as_ref().is_some_and(Flag::is_unwanted);
    let read = [read_known, read_urgent, read_services, read_check, spam_rescues].into_iter().flatten().filter(|i| i.check_next.is_some());
    let mut items: Vec<&ReadItem> = read.chain(read_suspicious.iter().filter(|i| !i.sites.is_empty())).filter(is_new).filter(unsettled).collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.received_at));

    let mut found = Vec::new();
    let mut problem = None;
    for account in store.list()? {
        let id = account.id();
        let mine = || items.iter().filter(|i| i.account == id).filter_map(|i| Some((*i, i.id.as_deref()?)));
        let readings = store.readings(&account);
        for (item, message) in mine() {
            let Some(site) = &item.check_next else { continue };
            if let Some(address) = readings.get(message).and_then(|r| r.next_link.clone()) {
                found.push((item.received_at, ToScan::new(&account, confirmed(item), message, site, address)));
            }
        }
        // Their text isn't kept, so it is fetched again for the link.
        let mut suspicious = mine().filter(|(item, _)| item.check_next.is_none()).take(MAX_SCANS).peekable();
        if suspicious.peek().is_none() {
            continue;
        }
        // One account's sign-in failing doesn't stop the others.
        let mut open = match mail(&account) {
            Ok(open) => open,
            Err(why) => { problem = Some(why); continue }
        };
        for (item, message) in suspicious {
            let source = match open.source(message) {
                Ok(Some(source)) => source,
                Ok(None) => continue,
                Err(why) => { problem = Some(why); break }
            };
            let asking = item.sites.iter().find(|site| links::main_link(&source, site).is_some_and(|l| l.asks));
            let Some(site) = asking.or(item.sites.first()) else { continue };
            if let Some(address) = links::to_scan(&source, site, &account.address) {
                found.push((item.received_at, ToScan::new(&account, confirmed(item), message, site, address)));
            }
        }
    }
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    match problem {
        Some(why) if found.is_empty() => Err(why),
        _ => Ok(found.into_iter().map(|(_, link)| link).collect()),
    }
}

/// A scan that was started, with the messages that lead to its page.
struct Running {
    links: Vec<ToScan>,
    scan: String,
    own: bool,
}

struct Run<'a> {
    store: &'a Store,
    scanner: &'a dyn Scanner,
    look: Look<'a>,
    now: DateTime<Utc>,
}

/// Looks at these links and saves what it finds as it goes. Returns whether any is a
/// warning. An error means that it had to stop; what was found until then is kept.
/// `reserve` is how many private scans it leaves for today.
pub fn run(store: &Store, links: Vec<ToScan>, scanner: &dyn Scanner, look: Look, reserve: u64, now: DateTime<Utc>, watch: &Watch) -> Result<bool, String> {
    // The same scam often comes to more than one address.
    let mut pages: Vec<Vec<ToScan>> = Vec::new();
    for link in links {
        match pages.iter_mut().find(|page| page[0].address == link.address) {
            Some(page) => page.push(link),
            None => pages.push(vec![link]),
        }
    }
    let of = pages.len().min(MAX_SCANS);
    pages.truncate(of);
    if pages.is_empty() {
        return Ok(false);
    }
    let run = Run { store, scanner, look, now };
    (watch.progress)(0, of);
    let (mut warned, mut running, problem) = run.start(pages, reserve, watch)?;
    let mut done = of - running.len();

    let (waits, started) = (scanner.waits(), Instant::now());
    let mut wait = waits.first;
    // A model on this computer can take longer to look than URLScan to finish.
    let mut looking = std::time::Duration::ZERO;
    while !running.is_empty() && !(watch.cancelled)() && started.elapsed().saturating_sub(looking) <= waits.at_most {
        (watch.progress)(done, of);
        if !sleep(wait, watch) {
            break;
        }
        wait = waits.between;
        let mut left = Vec::new();
        for scan in running {
            if (watch.cancelled)() {
                break;
            }
            match scanner.result(&scan.scan) {
                Ok(Some(page)) => {
                    let since = Instant::now();
                    warned |= run.finish(&scan, &page)?;
                    looking += since.elapsed();
                    done += 1;
                    (watch.progress)(done, of);
                }
                Ok(None) => left.push(scan),
                // It stays saved as unfinished.
                Err(_) => done += 1,
            }
        }
        running = left;
    }
    problem.map_or(Ok(warned), Err)
}

/// False if it was cut short.
fn sleep(time: std::time::Duration, watch: &Watch) -> bool {
    let until = Instant::now() + time;
    while Instant::now() < until {
        if (watch.cancelled)() {
            return false;
        }
        std::thread::sleep(LOOK.min(until.saturating_duration_since(Instant::now())));
    }
    true
}

impl Run<'_> {
    /// Settles what needs no visit and starts the other scans. Returns whether any is a
    /// warning, what is running, and why it had to stop.
    fn start(&self, pages: Vec<Vec<ToScan>>, reserve: u64, watch: &Watch) -> Result<(bool, Vec<Running>, Option<String>), String> {
        let (mut warned, mut running) = (false, Vec::new());
        // Asked once, when the first scan is due.
        let mut left: Option<u64> = None;
        for links in pages {
            if (watch.cancelled)() {
                break;
            }
            let address = links[0].address.clone();
            // A click counter leads nowhere without its code.
            if address.cut && address.site().as_deref().and_then(registered).is_some_and(|d| MAILING_SERVICES.contains(&d)) {
                self.save(&links, Finding::Unknown(Why::Personal), None)?;
                continue;
            }
            let earlier = match self.scanner.earlier(&address) {
                Ok(earlier) => earlier,
                Err(why) => return Ok((warned, running, Some(why))),
            };
            if earlier.malicious {
                self.save(&links, Finding::Malicious, None)?;
                warned = true;
                continue;
            }
            if let Some((scan, own)) = earlier.same_page {
                running.push(Running { links, scan, own });
                continue;
            }
            let remaining = match left.map_or_else(|| self.scanner.scans_left(), Ok) {
                Ok(remaining) => remaining,
                Err(why) => return Ok((warned, running, Some(why))),
            };
            if remaining <= reserve {
                let why = "No private scans are left today, so the link wasn't scanned. Try again tomorrow.";
                return Ok((warned, running, (reserve == 0).then(|| why.into())));
            }
            left = Some(remaining - 1);
            match self.scanner.start(&address) {
                Ok(started) => {
                    // Saved right away, so that closing the app doesn't open the page twice.
                    self.save(&links, Finding::Unknown(Why::Unfinished), Some((&started.id, true)))?;
                    if !started.private {
                        self.store.save_link_settings(Settings { automatic: false })?;
                        let why = "URLScan didn't confirm that a scan is private, so the app stopped and won't start any by itself. Others may be able to see that this link was checked.";
                        return Ok((warned, running, Some(why.into())));
                    }
                    running.push(Running { links, scan: started.id, own: true });
                }
                Err(Refusal::Address) => self.save(&links, Finding::Unknown(Why::Gone), None)?,
                Err(Refusal::Service(why)) => return Ok((warned, running, Some(why))),
            }
        }
        Ok((warned, running, None))
    }

    /// Whether it is a warning.
    fn finish(&self, scan: &Running, page: &Page) -> Result<bool, String> {
        // Nothing it shows could take that back.
        let picture = if page.malicious { None } else { self.scanner.picture(&scan.scan).ok().and_then(|bytes| Picture::new(&bytes)) };
        let seen = picture.and_then(|picture| (self.look)(&picture));
        let mut warned = false;
        for link in &scan.links {
            let asked = link.address.site().unwrap_or_else(|| link.site.clone());
            let finding = judge(&asked, page, seen.as_ref(), link.senders_own);
            warned |= finding.is_warning();
            self.save(std::slice::from_ref(link), finding, Some((&scan.scan, scan.own)))?;
        }
        Ok(warned)
    }

    fn save(&self, links: &[ToScan], finding: Finding, scan: Option<(&str, bool)>) -> Result<(), String> {
        for link in links {
            let check = SiteCheck {
                cut: link.address.cut,
                stand_in: link.address.stand_in,
                scan: scan.map(|(id, _)| id.to_string()),
                own: scan.is_some_and(|(_, own)| own),
                ..SiteCheck::new(&link.site, finding.clone(), self.now)
            };
            self.store.save_site_check(&link.account, &link.message, check)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::ai::question::tests::now;
    use crate::ai::reading::Read;
    use crate::ai::settings::{Choice, Settings as AiSettings};
    use crate::page_verdict::{Level, Shows, Wants};
    use crate::phishing::{Auth, Body, Link};
    use crate::urlscan::{Earlier, Started, Waits};
    use crate::{Mailbox, Message, Provider};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    /// Stands in for URLScan. Finds the same page for every link.
    struct Fake {
        left: Cell<u64>,
        page: Page,
        earlier: Earlier,
        private: bool,
        refuses: Option<Refusal>,
        /// How often it says that a scan isn't finished.
        looks: Cell<usize>,
        at_most: std::time::Duration,
        log: RefCell<Vec<String>>,
    }
    impl Default for Fake {
        fn default() -> Self {
            let page = Page { site: Some("acc.example".into()), status: Some(200), password_box: true, ..Default::default() };
            Fake { left: Cell::new(50), page, earlier: Earlier::default(), private: true, refuses: None, looks: Cell::new(1), at_most: std::time::Duration::from_secs(5), log: RefCell::default() }
        }
    }
    impl Fake {
        fn log(&self, what: &str) {
            self.log.borrow_mut().push(what.into());
        }
        fn started(&self) -> Vec<String> {
            self.log.borrow().iter().filter_map(|l| l.strip_prefix("start ").map(String::from)).collect()
        }
    }
    impl Scanner for Fake {
        fn waits(&self) -> Waits {
            Waits { first: std::time::Duration::ZERO, between: std::time::Duration::ZERO, at_most: self.at_most }
        }
        fn scans_left(&self) -> Result<u64, String> {
            self.log("left");
            Ok(self.left.get())
        }
        fn earlier(&self, _: &Address) -> Result<Earlier, String> {
            Ok(self.earlier.clone())
        }
        fn start(&self, address: &Address) -> Result<Started, Refusal> {
            self.log(&format!("start {}", address.url));
            self.refuses.clone().map_or(Ok(Started { id: format!("s{}", self.log.borrow().len()), private: self.private }), Err)
        }
        fn result(&self, _: &str) -> Result<Option<Page>, String> {
            if self.looks.get() > 0 {
                self.looks.set(self.looks.get() - 1);
                return Ok(None);
            }
            Ok(Some(self.page.clone()))
        }
        fn picture(&self, id: &str) -> Result<Vec<u8>, String> {
            self.log(&format!("picture {id}"));
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
            Ok(png.into_inner())
        }
    }

    struct Mail(HashMap<&'static str, &'static str>);
    impl Sources for Mail {
        fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
            Ok(self.0.get(id).map(|html| Source::new([], html, "")))
        }
    }
    use crate::source::Source;

    const LINKS: &str = r#"<a href="https://news.example/">News</a> <a href="https://acc.example/secure/login?u=me&t=1">Verify your account</a>"#;

    fn message(id: &str, from: &str, days: i64, body: Body) -> Message {
        let link = |host: &str, asks| Link { host: host.into(), shown: None, asks };
        Message {
            id: id.into(), thread_id: "T".into(), from_email: from.into(), subject: id.into(), received_at: now() - Duration::days(days), unread: true, auth: Auth::Pass,
            body: Some(Body { links: vec![link("acc.example", true), link("news.example", false)], ..body }), ..Default::default()
        }
    }

    /// A message a model read and picked a site in, two possible scams, one that is
    /// obvious, one aimed at AI, and one that is old.
    fn store(name: &str) -> (TempStore, Account) {
        let store = TempStore::new(name);
        let account = Account::new(Provider::Fastmail, "a@one.example");
        let scam = || Body { wants_payment: true, ..Default::default() };
        let messages = vec![
            message("read", "b@stranger.example", 1, Body::default()),
            message("scam", "x@evil.example", 2, scam()),
            message("again", "y@evil2.example", 3, scam()),
            message("obvious", "z@evil.example", 1, Body { password_box: true, program_attached: true, ..scam() }),
            message("aimed", "z@evil.example", 1, Body { aimed_at_ai: true, ..scam() }),
            message("old", "z@evil3.example", 20, scam()),
        ];
        store.add(&account).unwrap();
        store.save_mailbox(&account, Mailbox { web_account: "u1".into(), total: 6, messages, ..Default::default() }, now()).unwrap();
        let choice = Choice::Server { address: "localhost".into(), model: "m".into() };
        store.save_ai_settings(&AiSettings { choice, ..Default::default() }).unwrap();
        let address = Address { url: "https://acc.example/other".into(), cut: false, stand_in: false };
        let reading = serde_json::from_value(serde_json::json!({ "summary": null, "category": "other", "importance": "wait", "topic": null, "caution": null })).unwrap();
        let mut read = Read::new(Some(reading), Vec::new(), "m at localhost");
        (read.check_next, read.next_link) = (Some("acc.example".into()), Some(address));
        store.save_readings(&account, &mut [("read".to_string(), read)].into(), &["read".to_string()].into()).unwrap();
        (store, account)
    }
    fn find(store: &Store) -> Vec<ToScan> {
        let mut mail = |_: &Account| Ok(Box::new(Mail([("scam", LINKS), ("again", LINKS), ("obvious", LINKS), ("aimed", LINKS), ("old", LINKS)].into())) as Box<dyn Sources>);
        waiting(store, &mut mail, now()).unwrap()
    }
    fn go(store: &Store, scanner: &Fake, look: Look, reserve: u64) -> Result<bool, String> {
        run(store, find(store), scanner, look, reserve, now(), &Watch { progress: &|_, _| {}, cancelled: &|| false })
    }
    fn google(_: &Picture) -> Option<Seen> {
        Some(Seen { company: "Google".into(), wants: Wants::Password, shows: Shows::Page })
    }

    #[test]
    fn doubtful_mail_is_checked_once_and_nothing_personal_is_sent() {
        let (store, account) = store("links-once");
        assert_eq!(find(&store).iter().map(|l| l.message.as_str()).collect::<Vec<_>>(), ["read", "scam", "again"]);
        let scanner = Fake::default();
        assert_eq!(go(&store, &scanner, &google, RESERVE), Ok(true));
        assert_eq!(scanner.started(), ["https://acc.example/other", "https://acc.example/secure/login"], "one visit for two messages with the same link");
        let checks = store.site_checks(&account);
        assert_eq!(checks.len(), 3);
        let theft = Finding::LoginTheft { company: "Google".into(), site: "acc.example".into() };
        assert!(checks.values().all(|c| c.len() == 1 && c[0].finding == theft && c[0].own && c[0].scan.is_some()));
        assert!(checks["scam"][0].cut && !checks["read"][0].cut);
        assert!(!fs::read_to_string(store.site_checks_file(&account)).unwrap().contains("secure/login"));
        assert!(find(&store).is_empty());

        let all = overview(&store, now()).unwrap().unwrap();
        let item = &all.read_check[0];
        assert_eq!((item.id.as_deref(), item.checks[0].level), (Some("read"), Level::Warning));
        assert!(item.reasons.iter().any(|r| r.contains("likely login theft")) && item.ai.as_ref().unwrap().importance.is_none());
        assert!(all.read_suspicious.iter().find(|i| i.id.as_deref() == Some("scam")).unwrap().checks[0].text.starts_with("Likely login theft"));
    }

    #[test]
    fn mail_the_person_judged_and_an_ai_that_is_off_are_respected() {
        let (store, account) = store("links-judged");
        store.flag(&account.id(), "scam", Flag::Scam, None).unwrap();
        store.save_ai_settings(&AiSettings::default()).unwrap();
        assert_eq!(find(&store).iter().map(|l| l.message.as_str()).collect::<Vec<_>>(), ["again"]);
        let boxed = Fake::default();
        assert_eq!(go(&store, &boxed, &|_| None, RESERVE), Ok(false));
        assert!(matches!(store.site_checks(&account)["again"][0].finding, Finding::AsksForSecret { .. }), "URLScan's facts are enough for a caution");
    }

    #[test]
    fn a_slow_model_doesnt_use_up_the_time_for_scans() {
        let (store, account) = store("links-slow");
        let slow = std::time::Duration::from_millis(400);
        // The first scan isn't finished until the model has looked at the second.
        let scanner = Fake { at_most: slow / 2, ..Default::default() };
        let look = |picture: &Picture| { std::thread::sleep(slow); google(picture) };
        assert_eq!(go(&store, &scanner, &look, RESERVE), Ok(true));
        assert!(store.site_checks(&account).values().all(|c| c[0].finding.is_warning()));
    }

    #[test]
    fn some_private_scans_are_left_for_the_person() {
        let (store, account) = store("links-reserve");
        let scanner = Fake { left: Cell::new(RESERVE + 1), ..Default::default() };
        assert_eq!(go(&store, &scanner, &google, RESERVE), Ok(true));
        assert_eq!((scanner.started().len(), store.site_checks(&account).len()), (1, 1));
        assert_eq!(find(&store).len(), 2, "the rest waits");
        let none = Fake { left: Cell::new(0), ..Default::default() };
        assert!(go(&store, &none, &google, 0).unwrap_err().contains("No private scans"));
        assert!(none.started().is_empty());
    }

    #[test]
    fn a_scan_that_isnt_private_turns_this_off() {
        let (store, account) = store("links-public");
        store.save_link_settings(Settings { automatic: true }).unwrap();
        let scanner = Fake { private: false, ..Default::default() };
        assert!(go(&store, &scanner, &google, RESERVE).unwrap_err().contains("didn't confirm"));
        assert_eq!(scanner.started().len(), 1);
        assert!(!store.link_settings().unwrap().automatic);
        assert!(store.site_checks(&account)["read"][0].own, "its removal can be asked for");
    }

    #[test]
    fn earlier_scans_spare_a_visit() {
        let (store, account) = store("links-earlier");
        let scanner = Fake { earlier: Earlier { malicious: true, same_page: None }, ..Default::default() };
        assert_eq!(go(&store, &scanner, &google, RESERVE), Ok(true));
        assert!(scanner.log.borrow().is_empty() && store.site_checks(&account)["scam"][0].finding == Finding::Malicious);

        let (store, account) = self::store("links-same");
        let scanner = Fake { earlier: Earlier { malicious: false, same_page: Some(("theirs".into(), false)) }, ..Default::default() };
        assert_eq!(go(&store, &scanner, &google, RESERVE), Ok(true));
        assert!(scanner.started().is_empty() && !store.site_checks(&account)["scam"][0].own);
    }

    #[test]
    fn stopping_and_failures_keep_what_was_started() {
        let (store, account) = store("links-stop");
        let scanner = Fake { looks: Cell::new(usize::MAX), ..Default::default() };
        let asked = Cell::new(0);
        let watch = Watch { progress: &|_, _| {}, cancelled: &|| { asked.set(asked.get() + 1); asked.get() > 4 } };
        assert_eq!(run(&store, find(&store), &scanner, &google, RESERVE, now(), &watch), Ok(false));
        let saved = &store.site_checks(&account)["read"][0];
        assert_eq!((&saved.finding, saved.own), (&Finding::Unknown(Why::Unfinished), true));
        assert!(find(&store).iter().all(|l| l.message != "read"), "the page isn't opened twice");

        let (store, account) = self::store("links-refused");
        let gone = Fake { refuses: Some(Refusal::Address), ..Default::default() };
        assert_eq!(go(&store, &gone, &google, RESERVE), Ok(false));
        assert_eq!(store.site_checks(&account).len(), 3, "it goes on with the others");
        let (store, account) = self::store("links-down");
        let down = Fake { refuses: Some(Refusal::Service("Its limit is used up.".into())), ..Default::default() };
        assert_eq!(go(&store, &down, &google, RESERVE), Err("Its limit is used up.".into()));
        assert!(down.started().len() == 1 && store.site_checks(&account).is_empty());
    }

    #[test]
    fn a_click_counter_without_its_code_isnt_opened() {
        let (store, account) = store("links-counter");
        let address = Address { url: "https://u1.ct.sendgrid.net/ls/".into(), cut: true, stand_in: false };
        let link = ToScan { account: account.clone(), message: "read".into(), site: "u1.ct.sendgrid.net".into(), address, senders_own: false };
        let scanner = Fake::default();
        let watch = Watch { progress: &|_, _| {}, cancelled: &|| false };
        assert_eq!(run(&store, vec![link], &scanner, &google, RESERVE, now(), &watch), Ok(false));
        let shown = store.site_checks(&account)["read"][0].shown();
        assert!(scanner.log.borrow().is_empty() && shown.can_scan_whole && !shown.has_report);

        // All of it was understood, so it can lead somewhere.
        let address = Address { url: "https://u1.ct.sendgrid.net/go?to=johndoe@example.com".into(), cut: false, stand_in: true };
        let link = ToScan { account: account.clone(), message: "scam".into(), site: "u1.ct.sendgrid.net".into(), address: address.clone(), senders_own: false };
        run(&store, vec![link], &scanner, &google, RESERVE, now(), &watch).unwrap();
        assert_eq!(scanner.started(), [address.url]);
        assert!(store.site_checks(&account)["scam"][0].stand_in);
    }
}
