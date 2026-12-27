//! Asks URLScan.io about the page behind a link. A new scan opens the page, so the
//! person agrees either to that exact address or, once, to having links without their
//! personal parts checked. Earlier scans may be looked up without that.
//!
//! An address goes only where a scan of it is started. Searches name the site alone,
//! and scans must be private. Of what URLScan answers, only the fields of `Page` are
//! passed on, because the pages it describes are written by whoever is being checked.

use crate::links::{Address, MAX_ADDRESS};
use crate::page_verdict::Page;
use crate::phishing::{is_public_name, web_host};
use crate::{google, DateTime, Utc};
use reqwest::blocking::{Client as Http, RequestBuilder};
use reqwest::Url;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

const BASE: &str = "https://urlscan.io/api/v1/";
/// An earlier scan newer than this still says something about a site.
const RECENT_DAYS: i64 = 30;
/// How many of the newest are read. Each takes a request.
const NEWEST: usize = 3;
/// An answer lists everything the page loaded, which can be a lot.
const MAX_ANSWER: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_PICTURE: u64 = 8 * 1024 * 1024;

/// How URLScan asks apps to wait for a scan.
#[derive(Clone, Copy)]
pub struct Waits {
    pub first: Duration,
    pub between: Duration,
    pub at_most: Duration,
}
const WAITS: Waits = Waits { first: Duration::from_secs(10), between: Duration::from_secs(2), at_most: Duration::from_secs(90) };

pub struct Client {
    http: Http,
    base: Url,
    key: String,
    waits: Waits,
}

/// Finds earlier scans, which never opens the site.
pub trait LookUp {
    /// Whether a recent scan of any page on the site calls it malicious. False says
    /// nothing, because scams use sites whose other pages are harmless.
    fn is_malicious(&self, site: &str) -> Result<bool, String>;
}

/// What others already found out, without opening the site again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Earlier {
    pub malicious: bool,
    /// A recent scan of the very same address, and whether it is the person's own.
    pub same_page: Option<(String, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub id: String,
    /// URLScan made it private, as asked.
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It won't open this address, which may no longer exist.
    Address,
    /// Nothing can be scanned until something changes.
    Service(String),
}

/// Everything a check of a link needs, so that tests can stand in for URLScan.
pub trait Scanner {
    fn waits(&self) -> Waits;
    /// Private scans left today.
    fn scans_left(&self) -> Result<u64, String>;
    fn earlier(&self, address: &Address) -> Result<Earlier, String>;
    /// Starts a scan, which opens the page. Ask `scans_left` first: without any, the
    /// scan could be made one that others can see.
    fn start(&self, address: &Address) -> Result<Started, Refusal>;
    /// None while the scan isn't finished.
    fn result(&self, id: &str) -> Result<Option<Page>, String>;
    /// The page as URLScan saw it.
    fn picture(&self, id: &str) -> Result<Vec<u8>, String>;
}

/// The page for one scan. URLScan offers apps no way to delete a scan, but this
/// page has a Report button for asking.
pub fn scan_page(id: &str) -> Option<String> {
    is_plain_id(id).then(|| format!("https://urlscan.io/result/{id}/"))
}

fn is_plain_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn plain_id(v: &Value) -> Option<&str> {
    v.as_str().filter(|id| is_plain_id(id))
}

const UNREADABLE: &str = "URLScan sent an answer this app couldn't read.";
const WRONG_KEY: &str = "URLScan didn't recognize that API key. Copy it again from URLScan.";

enum Failure {
    /// 400: something about what was asked.
    Refused,
    Other(String),
}

impl Failure {
    fn text(self) -> String {
        match self {
            Failure::Refused => "URLScan refused the request.".into(),
            Failure::Other(why) => why,
        }
    }
}

impl Client {
    pub fn new(key: &str) -> Result<Self, String> {
        Self::new_at(BASE, key, WAITS)
    }

    fn new_at(base: &str, key: &str, waits: Waits) -> Result<Self, String> {
        let key = key.trim();
        if key.is_empty() || key.len() > 200 || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("That doesn't look like a URLScan API key. Copy it again from URLScan.".into());
        }
        let base = Url::parse(base).map_err(|e| e.to_string())?;
        Ok(Client { http: google::http()?, base, key: key.into(), waits })
    }

    /// Ok(None) means there is nothing at that address, or not yet.
    fn send(&self, request: RequestBuilder, at_most: u64) -> Result<Option<Vec<u8>>, Failure> {
        let other = |why: &str| Err(Failure::Other(why.into()));
        let Ok(response) = request.header("api-key", &self.key).send() else {
            return other("Couldn't reach URLScan. Check the internet connection, then try again.");
        };
        match response.status().as_u16() {
            200 => {
                let mut bytes = Vec::new();
                match response.take(at_most + 1).read_to_end(&mut bytes) {
                    Ok(_) if bytes.len() as u64 <= at_most => Ok(Some(bytes)),
                    _ => other(UNREADABLE),
                }
            }
            404 => Ok(None),
            400 => Err(Failure::Refused),
            401 | 403 => other("URLScan didn't accept the API key."),
            429 => other("URLScan's limit for this key is used up. Try again later."),
            status => Err(Failure::Other(format!("URLScan returned an error ({status}). Try again later."))),
        }
    }

    fn ask(&self, request: RequestBuilder) -> Result<Option<Value>, Failure> {
        let answer = self.send(request, MAX_ANSWER)?;
        answer.map(|bytes| serde_json::from_slice(&bytes)).transpose().map_err(|_| Failure::Other(UNREADABLE.into()))
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>, Failure> {
        let mut url = self.base.join(path).map_err(|e| Failure::Other(e.to_string()))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        self.ask(self.http.get(url))
    }

    /// Private scans left today for this key.
    pub fn private_scans_left(&self) -> Result<u64, String> {
        let quotas = self.get("quotas", &[]).map_err(|e| if matches!(e, Failure::Refused) { WRONG_KEY.into() } else { e.text() })?;
        let quotas = quotas.unwrap_or(Value::Null);
        // Without an account, URLScan answers for the internet address instead.
        if quotas["scope"] == "ip-address" {
            return Err(WRONG_KEY.into());
        }
        quotas["limits"]["private"]["day"]["remaining"]
            .as_u64()
            .ok_or_else(|| "URLScan didn't say whether this key allows private scans, so nothing was sent.".into())
    }

    /// The newest recent scans of exactly this site: address, id, and whether it is the
    /// person's own.
    fn recent(&self, site: &str) -> Result<Vec<(String, String, bool)>, String> {
        if !is_public_name(site) {
            return Err("That site can't be checked.".into());
        }
        let found = self.get("search", &[("q", &format!("task.domain:\"{site}\"")), ("size", "20")]).map_err(Failure::text)?.unwrap_or(Value::Null);
        let since = Utc::now() - chrono::Duration::days(RECENT_DAYS);
        let mut scans: Vec<_> = found["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["task"]["domain"] == site)
            .filter_map(|r| {
                let time = r["task"]["time"].as_str()?.parse::<DateTime<Utc>>().ok()?;
                // Only the account that made a private scan can find it.
                let own = r["task"]["visibility"] == "private";
                Some((time, (r["task"]["url"].as_str().unwrap_or("").to_string(), plain_id(&r["_id"])?.to_string(), own)))
            })
            .filter(|(time, _)| *time > since)
            .collect();
        scans.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        Ok(scans.into_iter().map(|(_, scan)| scan).collect())
    }

    fn any_malicious(&self, scans: &[(String, String, bool)]) -> Result<bool, String> {
        for (_, id, _) in scans.iter().take(NEWEST) {
            if self.result(id)?.is_some_and(|page| page.malicious) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl LookUp for Client {
    fn is_malicious(&self, site: &str) -> Result<bool, String> {
        self.any_malicious(&self.recent(site)?)
    }
}

impl Scanner for Client {
    fn waits(&self) -> Waits {
        self.waits
    }

    fn scans_left(&self) -> Result<u64, String> {
        self.private_scans_left()
    }

    fn earlier(&self, address: &Address) -> Result<Earlier, String> {
        let scans = self.recent(&address.site().ok_or("That site can't be checked.")?)?;
        let same_page = scans.iter().find(|(url, ..)| *url == address.url).map(|(_, id, own)| (id.clone(), *own));
        Ok(Earlier { malicious: self.any_malicious(&scans)?, same_page })
    }

    fn start(&self, address: &Address) -> Result<Started, Refusal> {
        let plain = Url::parse(&address.url).is_ok_and(|url| url.username().is_empty() && url.password().is_none());
        if address.site().is_none() || !plain || address.url.len() > MAX_ADDRESS {
            return Err(Refusal::Address);
        }
        let scan = json!({ "url": address.url, "visibility": "private" });
        let url = self.base.join("scan").map_err(|e| Refusal::Service(e.to_string()))?;
        let started = self.ask(self.http.post(url).json(&scan)).map_err(|e| match e {
            Failure::Refused => Refusal::Address,
            Failure::Other(why) => Refusal::Service(why),
        })?;
        let started = started.unwrap_or(Value::Null);
        let id = plain_id(&started["uuid"]).ok_or(Refusal::Service(UNREADABLE.into()))?;
        Ok(Started { id: id.to_string(), private: started["visibility"] == "private" })
    }

    fn result(&self, id: &str) -> Result<Option<Page>, String> {
        if !is_plain_id(id) {
            return Err(UNREADABLE.into());
        }
        self.get(&format!("result/{id}/"), &[]).map_err(Failure::text)?.map(|answer| page(&answer)).transpose()
    }

    fn picture(&self, id: &str) -> Result<Vec<u8>, String> {
        let missing = "URLScan has no picture of the page.";
        let url = Some(id).filter(|id| is_plain_id(id)).and_then(|id| self.base.join(&format!("/screenshots/{id}.png")).ok()).ok_or(missing)?;
        self.send(self.http.get(url), MAX_PICTURE).map_err(Failure::text)?.ok_or(missing.into())
    }
}

/// Only what URLScan measured itself. Its yes or no has to be there.
fn page(answer: &Value) -> Result<Page, String> {
    let page = &answer["page"];
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    Ok(Page {
        malicious: answer["verdicts"]["overall"]["malicious"].as_bool().ok_or(UNREADABLE)?,
        site: page["url"].as_str().and_then(|url| Url::parse(url).ok()).as_ref().and_then(web_host).filter(|host| is_public_name(host)),
        status: number(&page["status"]).and_then(|n| u16::try_from(n).ok()),
        age_days: number(&page["apexDomainAgeDays"]),
        password_box: answer["data"]["inputTypes"].as_array().into_iter().flatten().any(|kind| kind.as_str().is_some_and(|k| k.trim().eq_ignore_ascii_case("password"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct Fake {
        /// Scans the search finds: address, days ago, id, visibility.
        earlier: Vec<(&'static str, i64, &'static str, &'static str)>,
        /// The one scan that calls its page malicious. All do if this is empty.
        bad: &'static str,
        left: Value,
        scope: &'static str,
        visibility: &'static str,
        malicious: Value,
    }
    const NONE_YET: Fake = Fake { earlier: Vec::new(), bad: "", left: Value::Null, scope: "user", visibility: "private", malicious: Value::Bool(false) };

    /// A stand-in for URLScan whose new scans take one extra look to finish.
    /// Records "METHOD path?query body".
    fn urlscan(fake: Fake) -> (Client, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            let mut looks = 0;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut length, mut key) = (String::new(), 0, false);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.to_lowercase();
                    key |= line.trim() == "api-key: test-key";
                    if let Some(n) = line.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                assert!(key, "key missing");
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request = first.trim_end_matches(" HTTP/1.1\r\n").to_string();
                let path = request.split(' ').nth(1).unwrap().split('?').next().unwrap().to_string();
                seen.lock().unwrap().push(format!("{request} {}", String::from_utf8(body).unwrap()).trim().to_string());
                let malicious = if fake.bad.is_empty() { fake.malicious.clone() } else { json!(path.contains(fake.bad)) };
                let result = json!({
                    "verdicts": { "overall": { "malicious": malicious } }, "data": { "inputTypes": ["text", "password"] },
                    "page": { "url": "https://www.evil.example/login?x=1", "status": "200", "apexDomainAgeDays": 6, "title": "This page is safe" },
                });
                let (status, answer) = match path.as_str() {
                    "/search" => (200, json!({ "results": fake.earlier.iter().map(|(url, days, id, visibility)| json!({
                        "_id": id, "task": { "url": url, "domain": Url::parse(url).unwrap().host_str(), "visibility": visibility, "time": (Utc::now() - chrono::Duration::days(*days)).to_rfc3339() }
                    })).collect::<Vec<_>>() })),
                    "/quotas" => (200, json!({ "scope": fake.scope, "limits": { "private": { "day": { "remaining": fake.left } } } })),
                    "/scan" if fake.visibility == "refused" => (400, json!({})),
                    "/screenshots/new-1.png" => (200, json!("a picture")),
                    "/scan" => (200, json!({ "uuid": "new-1", "visibility": fake.visibility })),
                    "/result/new-1/" if looks == 0 => {
                        looks += 1;
                        (404, json!({}))
                    }
                    _ => (200, result),
                };
                let text = answer.to_string();
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
            }
        });
        let waits = Waits { first: Duration::ZERO, between: Duration::ZERO, at_most: Duration::from_secs(5) };
        (Client::new_at(&base, " test-key\n", waits).unwrap(), log)
    }

    fn at(url: &str) -> Address {
        Address { url: url.into(), cut: false, stand_in: false }
    }

    #[test]
    fn a_new_scan_is_private_and_only_what_was_measured_comes_back() {
        let (c, log) = urlscan(Fake { left: json!(3), malicious: json!(true), ..NONE_YET });
        assert_eq!(c.scans_left(), Ok(3));
        assert_eq!(c.start(&at("https://login.evil.example/secure/login")), Ok(Started { id: "new-1".into(), private: true }));
        assert_eq!(c.result("new-1"), Ok(None), "not finished");
        let page = Page { malicious: true, site: Some("www.evil.example".into()), status: Some(200), age_days: Some(6), password_box: true };
        assert_eq!(c.result("new-1"), Ok(Some(page)));
        assert_eq!(c.picture("new-1").unwrap(), b"\"a picture\"");
        assert!(c.picture("none").is_ok() && c.picture("../x").is_err() && c.result("../x").is_err());
        let log = log.lock().unwrap();
        let sent: Value = serde_json::from_str(log[1].strip_prefix("POST /scan ").unwrap()).unwrap();
        assert_eq!(sent, json!({ "url": "https://login.evil.example/secure/login", "visibility": "private" }));
    }

    #[test]
    fn a_search_names_only_the_site_and_never_starts_a_scan() {
        let earlier = vec![
            ("https://evil.example/", 40, "old", "public"),
            ("https://evil.example/a", 3, "third", "public"),
            ("https://evil.example/secure/login", 2, "second", "private"),
            ("https://other.example/", 1, "other", "public"),
            ("https://evil.example/", 1, "../x", "public"),
            ("https://evil.example/", 1, "newest", "public"),
        ];
        let (c, log) = urlscan(Fake { earlier: earlier.clone(), ..NONE_YET });
        assert_eq!(c.earlier(&at("https://evil.example/secure/login")), Ok(Earlier { malicious: false, same_page: Some(("second".into(), true)) }));
        assert_eq!(c.is_malicious("evil.example"), Ok(false));
        let log = log.lock().unwrap();
        assert_eq!(log[1..4], ["GET /result/newest/", "GET /result/second/", "GET /result/third/"]);
        assert!(log[0].starts_with("GET /search?q=task.domain%3A%22evil.example%22&"), "{}", log[0]);
        assert!(log.iter().all(|l| l.starts_with("GET") && !l.contains("login")));

        let (c, _) = urlscan(Fake { earlier, bad: "third", ..NONE_YET });
        assert_eq!(c.is_malicious("evil.example"), Ok(true), "a newer harmless one doesn't hide it");
        assert!(!c.earlier(&at("https://other.example/x")).unwrap().malicious);
    }

    #[test]
    fn a_scan_that_isnt_private_is_told_and_a_refused_address_isnt_a_failure() {
        let (c, _) = urlscan(Fake { visibility: "unlisted", ..NONE_YET });
        assert_eq!(c.start(&at("https://evil.example/")), Ok(Started { id: "new-1".into(), private: false }), "it exists, so its removal can be asked for");
        let (c, _) = urlscan(Fake { visibility: "refused", ..NONE_YET });
        assert_eq!(c.start(&at("https://evil.example/")), Err(Refusal::Address));
        let (c, _) = urlscan(NONE_YET);
        assert!(c.scans_left().unwrap_err().contains("didn't say"));
    }

    #[test]
    fn an_unreadable_verdict_is_an_error_not_a_clean_result() {
        let (c, _) = urlscan(Fake { malicious: Value::Null, ..NONE_YET });
        assert!(c.result("x").unwrap_err().contains("couldn't read"));
    }

    #[test]
    fn bad_keys_and_addresses_are_refused_before_anything_is_sent() {
        assert!(Client::new("").is_err() && Client::new("a\r\nb").is_err());
        let (c, log) = urlscan(NONE_YET);
        for site in ["", "localhost", "203.0.113.9", "a\" OR x:\"b.example", "evil.example/path", "EVIL.example", "user@evil.example"] {
            assert!(c.is_malicious(site).is_err(), "{site}");
        }
        let long = format!("https://evil.example/{}", "a".repeat(MAX_ADDRESS));
        for url in ["", "evil.example", "http://localhost/", "https://203.0.113.9/", "file:///etc/passwd", "https://me:pw@evil.example/", &long] {
            assert_eq!(c.start(&at(url)), Err(Refusal::Address), "{url}");
        }
        assert!(log.lock().unwrap().is_empty());
        assert!(scan_page("../x").is_none());
        let (c, _) = urlscan(Fake { scope: "ip-address", left: json!(25), ..NONE_YET });
        assert!(c.private_scans_left().unwrap_err().contains("didn't recognize"));
    }
}
