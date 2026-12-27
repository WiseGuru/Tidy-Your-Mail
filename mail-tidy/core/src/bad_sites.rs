//! Compares mail with public lists of scam sites. Each whole list is downloaded
//! and searched on this computer, so whoever keeps it learns nothing about the mail.
//!
//! The lists are other people's work and name some innocent sites. So `comparable`
//! leaves out sites that anyone can have a page on and those of known companies.

use crate::accounts::Store;
use crate::companies::{is_short_link, is_theirs};
use crate::phishing::{is_link_checker, is_public_name, registered, ListedSite, PAGE_HOSTS, PERSONAL_PROVIDERS, SHORTENERS};
use crate::{write_private, Body, Mailbox, Message};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// After a failure. The hosts refuse an address that asks too often, and asking
/// again at every check could keep it refused.
const WAIT: Duration = Duration::from_secs(12 * 60 * 60);
/// By then new scam sites are missing, and the person should know.
const OLD: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Both lists have over 100,000. Far fewer means an error page or half a file.
const FEWEST: usize = 10_000;

struct Source {
    name: &'static str,
    address: &'static str,
    file: &'static str,
    says: ListedSite,
}

const SOURCES: [Source; 2] = [
    // Poland's national security team. Free for any use: https://cert.pl/en/warning-list/
    Source { name: "CERT Polska's list", address: "https://hole.cert.pl/domains/v2/domains.txt", file: "bad-sites-cert-polska.txt", says: ListedSite::Confirmed },
    // Kept by volunteers. MIT license: https://github.com/Phishing-Database/Phishing.Database
    Source {
        name: "Phishing.Database",
        address: "https://phish.co.za/latest/phishing-domains-ACTIVE.txt",
        file: "bad-sites-phishing-database.txt",
        says: ListedSite::Suspected,
    },
];

impl Source {
    /// An empty file, as old as the last failed download.
    fn failed_file(&self) -> String {
        format!("{}.failed", self.file)
    }
}

pub(crate) fn files() -> impl Iterator<Item = String> {
    SOURCES.iter().flat_map(|s| [s.file.to_string(), s.failed_file()])
}

struct List {
    says: ListedSite,
    /// One site in each line.
    sites: String,
}

#[derive(Default)]
pub struct Lists {
    all: Vec<List>,
    /// What the person should know about lists that are missing or old.
    notices: Vec<String>,
}

impl Lists {
    /// Fresh from the internet, and kept only in memory.
    pub fn download() -> Self {
        let mut lists = Lists::default();
        for source in &SOURCES {
            match download(source.address) {
                Ok(sites) => lists.all.push(List { says: source.says, sites }),
                Err(why) => lists.notices.push(missing(source, &why)),
            }
        }
        lists
    }

    /// Notes on each message whether its sender or a site it leads to is listed.
    pub fn compare(&self, mailbox: &mut Mailbox) {
        let wanted: HashSet<String> = mailbox.messages.iter().flat_map(names).collect();
        let found: Vec<(ListedSite, HashSet<&str>)> =
            self.all.iter().map(|list| (list.says, list.sites.lines().filter(|site| wanted.contains(*site)).collect())).collect();
        for m in &mut mailbox.messages {
            let names = names(m);
            m.listed_site = found.iter().filter(|(_, sites)| names.iter().any(|n| sites.contains(n.as_str()))).map(|(says, _)| *says).max();
        }
        mailbox.text_notices.extend(self.notices.iter().cloned());
    }

    #[cfg(feature = "phone")]
    pub fn notices(&self) -> &[String] {
        &self.notices
    }
}

fn missing(source: &Source, why: &str) -> String {
    format!("Links weren't compared with {}, a public list of scam sites. {why}", source.name)
}

/// The names under which a list could have the message's sender or sites.
fn names(m: &Message) -> Vec<String> {
    let sender = m.from_email.rsplit_once('@').map(|(_, host)| host);
    sender.into_iter().chain(m.body.iter().flat_map(Body::sites)).flat_map(comparable).collect()
}

/// The host and each name above it that somebody registered: a listed site's
/// subdomains are just as bad. Nothing for a site that a list can't fairly name whole.
fn comparable(host: &str) -> Vec<String> {
    let Some(domain) = registered(host).filter(|_| is_public_name(host) && !is_shared_or_known(host)) else { return Vec::new() };
    let mut names = vec![host.to_string()];
    let mut rest = host;
    while rest != domain {
        let Some((_, above)) = rest.split_once('.') else { break };
        names.push(above.to_string());
        rest = above;
    }
    names
}

/// Whether many people have pages, addresses or links there, or a known company has it.
pub(crate) fn is_shared_or_known(host: &str) -> bool {
    let shared = |domain| [PAGE_HOSTS, PERSONAL_PROVIDERS, SHORTENERS].iter().any(|all| all.contains(&domain));
    registered(host).is_some_and(shared) || is_link_checker(host) || is_short_link(host) || is_theirs(host)
}

fn download(address: &str) -> Result<String, String> {
    let bytes = crate::download::download(address)?;
    let sites = only_sites(&String::from_utf8_lossy(&bytes));
    if sites.lines().count() < FEWEST {
        return Err("The list isn't complete.".into());
    }
    Ok(sites)
}

fn only_sites(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for site in text.lines().map(str::trim).filter(|line| is_public_name(line)) {
        out.push_str(site);
        out.push('\n');
    }
    out
}

/// None if there is no file, or its date is in the future.
fn age(file: &Path, now: SystemTime) -> Option<Duration> {
    now.duration_since(fs::metadata(file).ok()?.modified().ok()?).ok()
}

impl Store {
    /// The lists, downloaded again if a day has passed. Never fails: mail is still
    /// checked by the other rules, and a notice says what was missing.
    pub fn bad_sites(&self) -> Lists {
        self.bad_sites_from(download, SystemTime::now())
    }

    fn bad_sites_from(&self, download: impl Fn(&str) -> Result<String, String>, now: SystemTime) -> Lists {
        let mut lists = Lists::default();
        for source in &SOURCES {
            let file = self.file(source.file);
            let current = age(&file, now).is_some_and(|age| age < DAY);
            let saved = || fs::read_to_string(&file).ok();
            if let Some(sites) = saved().filter(|_| current) {
                lists.all.push(List { says: source.says, sites });
                continue;
            }
            let failed = self.file(&source.failed_file());
            let answer = if age(&failed, now).is_some_and(|age| age < WAIT) {
                Err("The last download failed, so the app waits before it tries again.".to_string())
            } else {
                download(source.address).inspect_err(|_| _ = write_private(&failed, b""))
            };
            match (answer, saved()) {
                (Ok(sites), _) => {
                    let _ = fs::remove_file(&failed);
                    // Without the file it is downloaded again next time, which is no harm.
                    let _ = write_private(&file, sites.as_bytes());
                    lists.all.push(List { says: source.says, sites });
                }
                (Err(_), Some(sites)) => {
                    if let Some(days) = age(&file, now).filter(|age| *age >= OLD).map(|age| age.as_secs() / DAY.as_secs()) {
                        lists.notices.push(format!("{}, a public list of scam sites, is {days} days old because a newer one couldn't be downloaded. Links to newer scam sites may be missed.", source.name));
                    }
                    lists.all.push(List { says: source.says, sites });
                }
                (Err(why), None) => lists.notices.push(missing(source, &why)),
            }
        }
        lists
    }
}

#[cfg(feature = "phone")]
impl Store {
    /// Only what was downloaded earlier: both lists together are about 14 MB, which
    /// a phone shouldn't spend from someone's mobile data.
    pub fn saved_bad_sites(&self) -> Lists {
        let mut lists = Lists::default();
        for source in &SOURCES {
            match fs::read_to_string(self.file(source.file)) {
                Ok(sites) => lists.all.push(List { says: source.says, sites }),
                Err(_) => lists.notices.push(missing(source, "It is downloaded once the phone is on Wi-Fi.")),
            }
        }
        lists
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::phishing::Link;
    use std::cell::Cell;

    fn lists(confirmed: &str, suspected: &str) -> Lists {
        let list = |says, sites: &str| List { says, sites: sites.into() };
        Lists { all: vec![list(ListedSite::Confirmed, confirmed), list(ListedSite::Suspected, suspected)], notices: Vec::new() }
    }
    fn message(from: &str, link: &str, code: &str) -> Message {
        let hosts = |host: &str| Some(host.to_string()).filter(|h| !h.is_empty());
        let body = Body { links: hosts(link).map(|host| Link { host, shown: None, asks: false }).into_iter().collect(), qr_sites: hosts(code).into_iter().collect(), ..Default::default() };
        Message { from_email: from.into(), body: Some(body), ..Default::default() }
    }
    fn compared(lists: &Lists, m: Message) -> Option<ListedSite> {
        let mut mailbox = Mailbox { messages: vec![m], ..Default::default() };
        lists.compare(&mut mailbox);
        mailbox.messages[0].listed_site
    }

    #[test]
    fn a_listed_site_is_found_in_links_codes_and_the_senders_address() {
        let lists = lists("evil.example\ndeep.host.example\n", "maybe.example\nevil.example\n");
        let is = |from, link, code| compared(&lists, message(from, link, code));
        assert_eq!(is("a@shop.example", "evil.example", ""), Some(ListedSite::Confirmed), "the stronger list decides");
        assert_eq!(is("a@shop.example", "login.www.evil.example", ""), Some(ListedSite::Confirmed));
        assert_eq!(is("a@mail.evil.example", "", ""), Some(ListedSite::Confirmed));
        assert_eq!(is("a@shop.example", "", "maybe.example"), Some(ListedSite::Suspected));
        assert_eq!(is("a@shop.example", "x.deep.host.example", ""), Some(ListedSite::Confirmed));
        for fine in ["host.example", "other.host.example", "notevil.example", "evil.example.net"] {
            assert_eq!(is("a@shop.example", fine, ""), None, "{fine}");
        }
        assert_eq!(compared(&lists, Message::default()), None);
    }

    #[test]
    fn shared_and_well_known_sites_are_never_matched_whole() {
        let hosts = ["sites.google.com", "docs.google.com", "gmail.com", "bit.ly", "aka.ms", "www.paypal.com", "eur01.safelinks.protection.outlook.com", "ssa.gov"];
        let all = lists(&hosts.join("\n"), "github.io\nblogspot.com\ncom\n");
        for host in hosts {
            assert_eq!(compared(&all, message(&format!("a@{host}"), host, "")), None, "{host}");
        }
        // One person's page on a shared host is a site of its own.
        assert_eq!(compared(&all, message("a@x.example", "innocent.github.io", "")), None);
        assert_eq!(compared(&lists("evil.github.io\n", ""), message("a@x.example", "evil.github.io", "")), Some(ListedSite::Confirmed));
    }

    #[test]
    fn a_list_is_downloaded_once_a_day_and_kept_if_a_newer_one_cant_be() {
        let store = TempStore::new("bad-sites");
        let (asked, works) = (Cell::new(0), Cell::new(true));
        let start = SystemTime::now() + Duration::from_secs(60);
        let get = |days: u32| {
            store.bad_sites_from(|_| { asked.set(asked.get() + 1); if works.get() { Ok("evil.example\n".into()) } else { Err("No internet.".into()) } }, start + DAY * days)
        };
        works.set(false);
        let none = get(0);
        assert!(none.all.is_empty() && none.notices.len() == 2 && none.notices[0].contains("CERT Polska") && none.notices[0].contains("No internet."));
        works.set(true);
        assert_eq!((get(0).notices.len(), asked.get()), (2, 2), "not again so soon after a failure");
        assert_eq!((get(1).all.len(), asked.get()), (2, 4));
        assert_eq!((get(0).all.len(), asked.get()), (2, 4), "still fresh");
        works.set(false);
        let kept = get(2);
        assert!(asked.get() == 6 && kept.notices.is_empty());
        assert_eq!(compared(&kept, message("a@evil.example", "", "")), Some(ListedSite::Confirmed));
        let old = get(9);
        assert!(old.all.len() == 2 && old.notices[1].contains("Phishing.Database") && old.notices[1].contains("9 days old"), "{:?}", old.notices);
    }

    #[test]
    fn only_plain_site_names_are_kept_from_a_download() {
        assert_eq!(only_sites("evil.example\r\n# a note\n\n<html>\n127.0.0.1\nEvil.example\nhttps://x.example/\nb.example\n"), "evil.example\nb.example\n");
    }

    /// Says so when a list moves or changes its form: cargo test -- --ignored
    #[test]
    #[ignore = "needs the internet"]
    fn both_lists_can_be_downloaded() {
        let lists = Lists::download();
        assert_eq!((lists.all.len(), lists.notices.len()), (2, 0), "{:?}", lists.notices);
        let common = ["amazon.com", "bbc.co.uk", "sendgrid.net", "mailchimp.com", "list-manage.com", "mandrillapp.com", "nytimes.com", "substack.com", "constantcontact.com",
            "hubspot.com", "eventbrite.com", "github.com", "linkedin.com", "exacttarget.com", "mailgun.org", "klaviyo.com", "shopify.com", "squarespace.com", "zoom.us", "wikipedia.org"];
        for site in common {
            assert_eq!(compared(&lists, message("a@x.example", &format!("click.{site}"), "")), None, "{site}");
        }
        let started = std::time::Instant::now();
        let many = (0..3_000).map(|i| message(&format!("a@sender{i}.example"), &format!("www.site{i}.example"), "")).collect();
        lists.compare(&mut Mailbox { messages: many, ..Default::default() });
        println!("{:?} sites, compared in {:?}", lists.all.iter().map(|l| l.sites.lines().count()).collect::<Vec<_>>(), started.elapsed());
    }
}
