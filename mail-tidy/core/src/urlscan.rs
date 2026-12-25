//! Asks URLScan.io about one site. A new scan, which opens the site, needs the
//! person to agree to that exact site. Earlier scans may be looked up without.
//!
//! Only `https://site/` is ever sent, never the rest of a link, which could name
//! the person or do something when opened. Scans must be private. Nothing
//! URLScan writes is passed on except its yes or no, because the pages it
//! describes are written by whoever is being checked.

use crate::phishing::is_public_name;
use crate::{google, DateTime, Utc};
use reqwest::blocking::{Client as Http, RequestBuilder};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const BASE: &str = "https://urlscan.io/api/v1/";
/// An earlier scan newer than this is used instead of visiting the site again.
const RECENT_DAYS: i64 = 30;

/// How URLScan asks apps to wait for a scan.
struct Waits {
    first: Duration,
    between: Duration,
    at_most: Duration,
}
const WAITS: Waits = Waits { first: Duration::from_secs(10), between: Duration::from_secs(2), at_most: Duration::from_secs(90) };

pub struct Client {
    http: Http,
    base: Url,
    key: String,
    waits: Waits,
}

/// There is no "safe": scam pages can hide from scanners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Finding {
    Malicious,
    Nothing,
}

/// Finds earlier scans, which never opens the site.
pub trait LookUp {
    /// None if there is no recent scan.
    fn look_up(&self, site: &str) -> Result<Option<Finding>, String>;
}

impl LookUp for Client {
    fn look_up(&self, site: &str) -> Result<Option<Finding>, String> {
        if !is_public_name(site) {
            return Err("That site can't be checked.".into());
        }
        self.earlier(site)?.map(|checked| checked.finding).transpose()
    }
}

pub struct Checked {
    /// The person's own private scan of the site, if there is one. Set even when
    /// the check failed later, because the scan still exists at URLScan.
    pub own_scan: Option<String>,
    pub finding: Result<Finding, String>,
}

impl Checked {
    fn without_scan(finding: Result<Finding, String>) -> Self {
        Checked { own_scan: None, finding }
    }
}

/// The page for one scan. URLScan offers apps no way to delete a scan, but this
/// page has a Report button for asking.
pub fn scan_page(id: &str) -> String {
    format!("https://urlscan.io/result/{id}/")
}

fn plain_id(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| (1..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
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
    fn send(&self, request: RequestBuilder) -> Result<Option<Value>, String> {
        let response = request
            .header("api-key", &self.key)
            .send()
            .map_err(|_| "Couldn't reach URLScan. Check the internet connection, then try again.")?;
        match response.status().as_u16() {
            200 => response.json().map(Some).map_err(|_| "URLScan sent an answer this app couldn't read.".into()),
            404 => Ok(None),
            401 | 403 => Err("URLScan didn't accept the API key.".into()),
            429 => Err("URLScan's limit for this key is used up. Try again later.".into()),
            400 => Err("URLScan refused the request. The site may no longer exist.".into()),
            status => Err(format!("URLScan returned an error ({status}). Try again later.")),
        }
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>, String> {
        let mut url = self.base.join(path).map_err(|e| e.to_string())?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        self.send(self.http.get(url))
    }

    /// Private scans left today for this key.
    pub fn private_scans_left(&self) -> Result<u64, String> {
        let wrong_key = "URLScan didn't recognize that API key. Copy it again from URLScan.";
        let quotas = self.get("quotas", &[]).map_err(|e| if e.contains("refused the request") { wrong_key.into() } else { e })?;
        let quotas = quotas.unwrap_or(Value::Null);
        // Without an account, URLScan answers for the internet address instead.
        if quotas["scope"] == "ip-address" {
            return Err(wrong_key.into());
        }
        quotas["limits"]["private"]["day"]["remaining"]
            .as_u64()
            .ok_or_else(|| "URLScan didn't say whether this key allows private scans, so nothing was sent.".into())
    }

    pub fn check(&self, site: &str) -> Checked {
        if !is_public_name(site) {
            return Checked::without_scan(Err("That site can't be checked.".into()));
        }
        match self.earlier(site) {
            Err(why) => return Checked::without_scan(Err(why)),
            Ok(Some(checked)) => return checked,
            Ok(None) => {}
        }
        match self.submit(site) {
            Err(why) => Checked::without_scan(Err(why)),
            Ok((id, private)) => {
                let finding = if private {
                    self.wait_for(&id)
                } else {
                    Err("URLScan didn't confirm that the scan is private, so the app stopped. Others may be able to see that this site was checked.".into())
                };
                Checked { own_scan: Some(id), finding }
            }
        }
    }

    /// Starts a scan. Returns its id, and whether URLScan made it private as asked.
    fn submit(&self, site: &str) -> Result<(String, bool), String> {
        if self.private_scans_left()? == 0 {
            return Err("No private scans are left today, so the site wasn't scanned. Try again tomorrow.".into());
        }
        let scan = json!({ "url": format!("https://{site}/"), "visibility": "private" });
        let url = self.base.join("scan").map_err(|e| e.to_string())?;
        let started = self.send(self.http.post(url).json(&scan))?.unwrap_or(Value::Null);
        let id = plain_id(&started["uuid"]).ok_or("URLScan sent an answer this app couldn't read.")?;
        Ok((id.to_string(), started["visibility"] == "private"))
    }

    fn wait_for(&self, id: &str) -> Result<Finding, String> {
        let deadline = Instant::now() + self.waits.at_most;
        std::thread::sleep(self.waits.first);
        loop {
            if let Some(finding) = self.finding(id)? {
                return Ok(finding);
            }
            if Instant::now() >= deadline {
                return Err("URLScan took too long. Try again in a few minutes.".into());
            }
            std::thread::sleep(self.waits.between);
        }
    }

    /// The newest recent scan of exactly this site, if there is one. Looking
    /// doesn't open the site.
    fn earlier(&self, site: &str) -> Result<Option<Checked>, String> {
        let found = self.get("search", &[("q", &format!("task.domain:\"{site}\"")), ("size", "20")])?.unwrap_or(Value::Null);
        let since = Utc::now() - chrono::Duration::days(RECENT_DAYS);
        let newest = found["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["task"]["domain"] == site)
            .filter_map(|r| {
                // Only the account that made a private scan can find it.
                let own = r["task"]["visibility"] == "private";
                Some((r["task"]["time"].as_str()?.parse::<DateTime<Utc>>().ok()?, plain_id(&r["_id"])?, own))
            })
            .filter(|(time, ..)| *time > since)
            .max();
        match newest {
            Some((_, id, own)) => {
                Ok(self.finding(id)?.map(|finding| Checked { own_scan: own.then(|| id.to_string()), finding: Ok(finding) }))
            }
            None => Ok(None),
        }
    }

    /// None while the scan isn't finished.
    fn finding(&self, id: &str) -> Result<Option<Finding>, String> {
        let Some(result) = self.get(&format!("result/{id}/"), &[])? else { return Ok(None) };
        match result["verdicts"]["overall"]["malicious"].as_bool() {
            Some(true) => Ok(Some(Finding::Malicious)),
            Some(false) => Ok(Some(Finding::Nothing)),
            None => Err("URLScan sent an answer this app couldn't read.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct Fake {
        /// Scans the search finds: site, days ago, id, visibility.
        earlier: Vec<(&'static str, i64, &'static str, &'static str)>,
        left: Value,
        scope: &'static str,
        visibility: &'static str,
        malicious: Value,
    }
    const NONE_YET: Fake = Fake { earlier: Vec::new(), left: Value::Null, scope: "user", visibility: "private", malicious: Value::Bool(false) };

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
                let result = json!({ "verdicts": { "overall": { "malicious": fake.malicious } } });
                let (status, answer) = match path.as_str() {
                    "/search" => (200, json!({ "results": fake.earlier.iter().map(|(site, days, id, visibility)| json!({
                        "_id": id, "task": { "domain": site, "visibility": visibility, "time": (Utc::now() - chrono::Duration::days(*days)).to_rfc3339() }
                    })).collect::<Vec<_>>() })),
                    "/quotas" => (200, json!({ "scope": fake.scope, "limits": { "private": { "day": { "remaining": fake.left } } } })),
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

    #[test]
    fn a_new_scan_is_private_and_sends_only_the_site() {
        let (c, log) = urlscan(Fake { left: json!(3), malicious: json!(true), ..NONE_YET });
        let checked = c.check("login.evil.example");
        assert_eq!((checked.finding, checked.own_scan.as_deref()), (Ok(Finding::Malicious), Some("new-1")));
        let log = log.lock().unwrap();
        let posts: Vec<_> = log.iter().filter(|l| l.starts_with("POST")).collect();
        assert_eq!(posts.len(), 1);
        let sent: Value = serde_json::from_str(posts[0].strip_prefix("POST /scan ").unwrap()).unwrap();
        assert_eq!(sent, json!({ "url": "https://login.evil.example/", "visibility": "private" }));
        assert!(log[0].starts_with("GET /search?q=task.domain%3A%22login.evil.example%22"), "{}", log[0]);
    }

    #[test]
    fn a_recent_scan_of_the_same_site_is_used_instead() {
        let earlier = vec![
            ("evil.example", 40, "old", "public"),
            ("evil.example", 2, "recent", "public"),
            ("other.example", 1, "other", "public"),
            ("evil.example", 1, "../x", "public"),
        ];
        let (c, log) = urlscan(Fake { earlier, ..NONE_YET });
        let checked = c.check("evil.example");
        assert_eq!((checked.finding, checked.own_scan), (Ok(Finding::Nothing), None), "somebody else's scan");
        let log = log.lock().unwrap();
        assert_eq!((log.len(), log[1].as_str()), (2, "GET /result/recent/"));
        let (c, _) = urlscan(Fake { earlier: vec![("evil.example", 1, "mine", "private")], ..NONE_YET });
        assert_eq!(c.check("evil.example").own_scan.as_deref(), Some("mine"));
    }

    #[test]
    fn looking_up_never_starts_a_scan() {
        let (c, log) = urlscan(Fake { left: json!(5), ..NONE_YET });
        assert_eq!(c.look_up("evil.example"), Ok(None));
        assert!(c.look_up("evil.example/x").is_err());
        let earlier = vec![("evil.example", 2, "recent", "public")];
        let (found, _) = urlscan(Fake { earlier, malicious: json!(true), ..NONE_YET });
        assert_eq!(found.look_up("evil.example"), Ok(Some(Finding::Malicious)));
        let log = log.lock().unwrap();
        assert!(log.len() == 1 && log[0].starts_with("GET /search/?") || log[0].starts_with("GET /search?"), "{log:?}");
    }

    #[test]
    fn nothing_is_scanned_unless_it_can_be_private() {
        for left in [json!(0), Value::Null] {
            let (c, log) = urlscan(Fake { left, ..NONE_YET });
            let checked = c.check("evil.example");
            assert!(checked.finding.is_err() && checked.own_scan.is_none());
            assert!(log.lock().unwrap().iter().all(|l| l.starts_with("GET")));
        }
        let (c, _) = urlscan(Fake { left: json!(1), visibility: "unlisted", ..NONE_YET });
        let checked = c.check("evil.example");
        assert!(checked.finding.unwrap_err().contains("didn't confirm"));
        assert!(checked.own_scan.is_some(), "it exists, so its removal can be asked for");
    }

    #[test]
    fn an_unreadable_verdict_is_an_error_not_a_clean_result() {
        let (c, _) = urlscan(Fake { left: json!(1), malicious: Value::Null, ..NONE_YET });
        assert!(c.check("evil.example").finding.unwrap_err().contains("couldn't read"));
    }

    #[test]
    fn bad_keys_and_sites_are_refused_before_anything_is_sent() {
        assert!(Client::new("").is_err() && Client::new("a\r\nb").is_err());
        let (c, log) = urlscan(NONE_YET);
        for site in ["", "localhost", "203.0.113.9", "a\" OR x:\"b.example", "evil.example/path", "EVIL.example", "user@evil.example"] {
            assert!(c.check(site).finding.is_err(), "{site}");
        }
        assert!(log.lock().unwrap().is_empty());
        let (c, _) = urlscan(Fake { scope: "ip-address", left: json!(25), ..NONE_YET });
        assert!(c.private_scans_left().unwrap_err().contains("didn't recognize"));
    }
}
