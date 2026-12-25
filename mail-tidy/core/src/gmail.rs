//! Reads mail from Gmail.
//!
//! Nothing here can change mail: `get` is the only way to reach Gmail, it only
//! sends GET requests, and the sign-in only asks for read-only permissions.
//!
//! Gmail limits how fast one person's mail can be read, and reading a message's
//! headers costs far more than listing ids. So headers, which never change, are
//! read once and cached, while everything that can change (unread, starred,
//! labels, Trash) comes from id lists on every scan. Who she has written to is
//! cached too, and checked against new mail in Sent.

use crate::google::{self, Access, Credentials};
use crate::phishing::{self, Auth, Body, FINDINGS_VERSION};
use crate::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Duration as Days;
use reqwest::blocking::Client as Http;
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Google allows 6,000 units a minute per person and project. Another app that
/// shares the project shares the allowance, so leave some room.
const UNITS_PER_MINUTE: f64 = 5_000.0;
const LIST: f64 = 5.0;
const GET: f64 = 20.0;
/// Reading a message with its text.
const GET_FULL: f64 = 60.0;
const PAGE: usize = 500;
const MAX_TRASH: usize = 2_000;
/// Gmail empties Spam after 30 days, and each message costs time to read.
const MAX_SPAM: usize = 200;
const MAX_CONTACT_PAGES: usize = 20;
const SAVE_EVERY: usize = 100;
/// How much of Sent is remembered, to notice new mail there. One page, so one request.
const RECENT_SENT: usize = PAGE;

struct Endpoints {
    token: String,
    gmail: String,
    people: String,
}

pub struct Client {
    http: Http,
    endpoints: Endpoints,
    credentials: Credentials,
    access: Access,
    pace: Pace,
    cache: Cache,
    pub address: String,
}

struct Pace {
    per_minute: f64,
    available: f64,
    last: Instant,
}

impl Pace {
    fn spend(&mut self, units: f64) {
        loop {
            let now = Instant::now();
            let earned = (now - self.last).as_secs_f64() * self.per_minute / 60.0;
            self.available = (self.available + earned).min(self.per_minute / 10.0);
            self.last = now;
            if self.available >= units {
                self.available -= units;
                return;
            }
            std::thread::sleep(Duration::from_secs_f64((units - self.available) * 60.0 / self.per_minute));
        }
    }
}

/// The parts of a message that never change.
#[derive(Clone, Serialize, Deserialize)]
struct Headers {
    from_name: String,
    from_email: String,
    subject: String,
    preview: String,
    received_at: DateTime<Utc>,
    bulk: bool,
    /// Older caches didn't record this. Yes is the answer that raises no doubt.
    #[serde(default = "yes")]
    can_unsubscribe: bool,
    padded: bool,
    auth: Auth,
    reply_to: String,
    hidden_text: bool,
}

fn yes() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct CacheFile {
    address: String,
    messages: HashMap<String, Headers>,
    /// What was found in each text that was read. Never the text.
    #[serde(default)]
    bodies: HashMap<String, Body>,
    /// The `FINDINGS_VERSION` that filled `bodies`. Zero in caches from before it existed.
    #[serde(default)]
    findings_version: u32,
    /// Whether she has ever written to each sender asked about.
    #[serde(default)]
    written_to: HashMap<String, bool>,
    /// The newest ids in Sent when `written_to` was last brought up to date.
    #[serde(default)]
    sent: Vec<String>,
}

struct Cache {
    path: PathBuf,
    file: CacheFile,
}

impl Cache {
    /// A missing, damaged or other person's cache is simply not used.
    fn open(path: &Path, address: &str) -> Self {
        let mut file = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<CacheFile>(&b).ok())
            .filter(|f| f.address == address)
            .unwrap_or_else(|| CacheFile { address: address.into(), ..Default::default() });
        if file.findings_version == 0 {
            // Saved before signatures counted, which can settle an unclear check.
            file.messages.retain(|_, h| h.auth != Auth::Unclear);
        }
        if file.findings_version != FINDINGS_VERSION {
            file.bodies.clear();
            file.findings_version = FINDINGS_VERSION;
        }
        Cache { path: path.into(), file }
    }

    /// Losing the cache only costs time, so failures don't stop a scan.
    fn save(&self) {
        let _ = self.try_save();
    }

    fn try_save(&self) -> std::io::Result<()> {
        write_private(&self.path, &serde_json::to_vec(&self.file)?)
    }
}

impl Client {
    /// `cache_at` is given the account's address and says where its cache is kept.
    pub fn connect(credentials: Credentials, cache_at: impl FnOnce(&str) -> PathBuf) -> Result<Self, String> {
        let endpoints = Endpoints {
            token: google::TOKEN_URL.into(),
            gmail: "https://gmail.googleapis.com/gmail/v1/users/me".into(),
            people: "https://people.googleapis.com/v1/people/me".into(),
        };
        Self::connect_to(endpoints, UNITS_PER_MINUTE, credentials, cache_at)
    }

    fn connect_to(endpoints: Endpoints, per_minute: f64, credentials: Credentials, cache_at: impl FnOnce(&str) -> PathBuf) -> Result<Self, String> {
        let access = google::refresh(&endpoints.token, &credentials)?;
        let mut client = Client {
            http: google::http()?,
            endpoints,
            credentials,
            access,
            pace: Pace { per_minute, available: per_minute / 10.0, last: Instant::now() },
            cache: Cache { path: PathBuf::new(), file: CacheFile::default() },
            address: String::new(),
        };
        let profile = client.gmail("/profile", &[], LIST)?.ok_or("Gmail didn't say whose account this is.")?;
        client.address = profile["emailAddress"].as_str().unwrap_or("").to_lowercase();
        if client.address.is_empty() {
            return Err("Gmail didn't say whose account this is.".into());
        }
        client.cache = Cache::open(&cache_at(&client.address), &client.address);
        Ok(client)
    }

    fn gmail(&mut self, path: &str, query: &[(&str, &str)], cost: f64) -> Result<Option<Value>, String> {
        self.pace.spend(cost);
        self.get(&format!("{}{path}", self.endpoints.gmail), query)
    }

    /// Ok(None) means the thing asked for no longer exists.
    fn get(&mut self, url: &str, query: &[(&str, &str)]) -> Result<Option<Value>, String> {
        let url = Url::parse_with_params(url, query).map_err(|e| e.to_string())?;
        let mut renewed = false;
        let mut wait = if cfg!(test) { 0 } else { 4 };
        let mut tries = 0;
        loop {
            if Instant::now() >= self.access.expires {
                self.access = google::refresh(&self.endpoints.token, &self.credentials)?;
            }
            tries += 1;
            let last_try = tries >= 6;
            let problem = match self.http.get(url.clone()).bearer_auth(&self.access.token).send() {
                Err(_) => "Couldn't reach Google. Check the internet connection, then try again.".to_string(),
                Ok(r) => {
                    let status = r.status().as_u16();
                    let body: Value = r.json().unwrap_or(Value::Null);
                    match status {
                        200 => return Ok(Some(body)),
                        404 => return Ok(None),
                        401 if !renewed => {
                            renewed = true;
                            self.access = google::refresh(&self.endpoints.token, &self.credentials)?;
                            continue;
                        }
                        401 => return Err("Google has ended this sign-in. In Settings, choose Sign in again.".into()),
                        403 if !too_fast(&body) => return Err(refusal(&body)),
                        403 | 429 => "Google asked this app to slow down. Try again in a few minutes. It will pick up where it stopped.".into(),
                        500..=599 => format!("Google returned an error ({status}). Try again later. It will pick up where it stopped."),
                        _ => return Err(format!("Google returned an error ({status}).")),
                    }
                }
            };
            if last_try {
                return Err(problem);
            }
            std::thread::sleep(Duration::from_secs(wait));
            wait *= 2;
        }
    }

    /// Ids matching a search or label, newest first.
    fn ids(&mut self, query: &[(&str, &str)], limit: usize) -> Result<(Vec<String>, bool), String> {
        let (mut ids, mut page) = (Vec::new(), String::new());
        loop {
            let size = PAGE.min(limit - ids.len()).to_string();
            let mut q = query.to_vec();
            q.push(("maxResults", &size));
            if !page.is_empty() {
                q.push(("pageToken", &page));
            }
            let answer = self.gmail("/messages", &q, LIST)?.unwrap_or(Value::Null);
            ids.extend(answer["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)));
            page = answer["nextPageToken"].as_str().unwrap_or("").to_string();
            if page.is_empty() || ids.len() >= limit {
                ids.truncate(limit);
                return Ok((ids, !page.is_empty()));
            }
        }
    }

    fn contacts(&mut self) -> Result<HashSet<String>, String> {
        let url = format!("{}/connections", self.endpoints.people);
        let (mut found, mut page) = (HashSet::new(), String::new());
        for _ in 0..MAX_CONTACT_PAGES {
            let mut q = vec![("personFields", "emailAddresses"), ("pageSize", "1000")];
            if !page.is_empty() {
                q.push(("pageToken", &page));
            }
            let answer = self.get(&url, &q)?.unwrap_or(Value::Null);
            for person in answer["connections"].as_array().into_iter().flatten() {
                for e in person["emailAddresses"].as_array().into_iter().flatten() {
                    found.extend(e["value"].as_str().map(|v| v.trim().to_lowercase()));
                }
            }
            page = answer["nextPageToken"].as_str().unwrap_or("").to_string();
            if page.is_empty() {
                break;
            }
        }
        Ok(found)
    }

    /// Reads up to `limit` of the newest messages. `progress` gets
    /// (what's happening, done, out of). `others` are people known from elsewhere:
    /// her marks and her other accounts. They help choose which texts to read, and
    /// aren't added to the result.
    pub fn scan(&mut self, limit: usize, others: &People, progress: impl Fn(&str, usize, usize)) -> Result<Mailbox, String> {
        let mut notices = Vec::new();
        progress("Finding your mail", 0, 0);
        let mail = "-in:sent -in:drafts -in:chats";
        let (kept, more) = self.ids(&[("q", mail)], limit)?;
        if more {
            notices.push(format!("Only the newest {} messages were read.", kept.len()));
        }
        let (trash, _) = self.ids(&[("labelIds", "TRASH"), ("includeSpamTrash", "true")], MAX_TRASH)?;
        let (spam, more) = self.ids(&[("labelIds", "SPAM"), ("includeSpamTrash", "true")], MAX_SPAM)?;
        if more {
            notices.push(format!("Only the newest {MAX_SPAM} messages in Spam were checked."));
        }
        // Ask only about mail in this scan's reach, not the whole account.
        let mut among = |search: &str| -> Result<HashSet<String>, String> {
            Ok(self.ids(&[("q", &format!("{mail} {search}"))], limit)?.0.into_iter().collect())
        };
        let (unread, starred, filed) = (among("is:unread")?, among("is:starred")?, among("has:userlabels")?);

        progress("Reading your contacts", 0, 0);
        let mut people = People::default();
        people.written_to.insert(self.address.clone());
        people.own.insert(self.address.clone());
        match self.contacts() {
            Ok(found) => people.contacts = found,
            Err(why) => notices.push(format!("Contacts weren't checked. {why} People you've written to are still protected.")),
        }

        let trash: HashSet<String> = trash.into_iter().collect();
        let spam: HashSet<String> = spam.into_iter().filter(|id| !trash.contains(id)).collect();
        let all: Vec<&String> = kept.iter().filter(|id| !trash.contains(*id) && !spam.contains(*id)).chain(&trash).chain(&spam).collect();
        self.read_headers(&all, &progress)?;

        let mut messages: Vec<Message> = all
            .iter()
            .filter_map(|id| {
                let h = self.cache.file.messages.get(*id)?;
                Some(Message {
                    id: id.to_string(),
                    from_name: h.from_name.clone(),
                    from_email: h.from_email.clone(),
                    subject: h.subject.clone(),
                    preview: h.preview.clone(),
                    received_at: h.received_at,
                    unread: unread.contains(*id),
                    pinned: starred.contains(*id),
                    answered: false, // Gmail has no such mark; written_to covers it
                    bulk: h.bulk,
                    can_unsubscribe: h.can_unsubscribe,
                    padded: h.padded,
                    trashed: trash.contains(*id),
                    filed: filed.contains(*id),
                    spam: spam.contains(*id),
                    auth: h.auth,
                    reply_to: h.reply_to.clone(),
                    hidden_text: h.hidden_text,
                    ..Default::default()
                })
            })
            .collect();
        self.find_written_to(&messages, &mut people, &progress)?;

        let (ids, more) = phishing::to_read(&messages, &people.with(others), Utc::now());
        if !ids.is_empty() {
            let bodies = self.bodies(&ids, &progress);
            phishing::add_bodies(&mut messages, ids.len(), more, bodies, &mut notices);
        }

        let total = messages.iter().filter(|m| !m.trashed && !m.spam).count();
        Ok(Mailbox {
            provider: Provider::Gmail,
            account: self.address.clone(),
            web_account: self.address.clone(),
            messages,
            people,
            total,
            notices,
        })
    }

    /// Reads the text and attachment names of these messages, and keeps only what
    /// `Body` holds. That never changes, so it is cached. A failure ends the
    /// reading but not the scan, since the headers still count: `add_bodies` says
    /// how many are missing.
    fn bodies(&mut self, ids: &[String], progress: &impl Fn(&str, usize, usize)) -> phishing::Bodies {
        let missing: Vec<&String> = ids.iter().filter(|id| !self.cache.file.bodies.contains_key(*id)).collect();
        let mut downloaded = 0;
        for (i, id) in missing.iter().enumerate() {
            progress("Checking for scams", i, missing.len());
            let answer = self.gmail(&format!("/messages/{id}"), &[("format", "full"), ("fields", "payload")], GET_FULL);
            let Ok(answer) = answer else { break };
            if let Some(v) = answer {
                let mut parts = Parts::default();
                parts.read(&v["payload"]);
                let body = phishing::read_body(&parts.html, &parts.plain, parts.attachments.iter().map(String::as_str));
                self.cache.file.bodies.insert(id.to_string(), body);
                downloaded += 1;
            }
            if i % SAVE_EVERY == SAVE_EVERY - 1 {
                self.cache.save();
            }
        }
        if downloaded > 0 {
            self.cache.save();
        }
        let found = ids.iter().filter_map(|id| Some((id.clone(), self.cache.file.bodies.get(id)?.clone()))).collect();
        phishing::Bodies { found, downloaded }
    }

    fn read_headers(&mut self, all: &[&String], progress: &impl Fn(&str, usize, usize)) -> Result<(), String> {
        let wanted: HashSet<&str> = all.iter().map(|s| s.as_str()).collect();
        self.cache.file.messages.retain(|id, _| wanted.contains(id.as_str()));
        self.cache.file.bodies.retain(|id, _| wanted.contains(id.as_str()));
        let missing: Vec<&&String> = all.iter().filter(|id| !self.cache.file.messages.contains_key(**id)).collect();
        let query = [
            ("format", "metadata"),
            ("metadataHeaders", "From"),
            ("metadataHeaders", "Subject"),
            ("metadataHeaders", "List-Unsubscribe"),
            ("metadataHeaders", "List-Id"),
            ("metadataHeaders", "Reply-To"),
            ("metadataHeaders", "Authentication-Results"),
            ("fields", "id,snippet,internalDate,payload/headers"),
        ];
        for (i, id) in missing.iter().enumerate() {
            if i % 10 == 0 {
                let minutes = ((missing.len() - i) as f64 * GET / self.pace.per_minute).ceil() as usize;
                let label = match minutes {
                    0 | 1 => "Reading your mail, about a minute left".to_string(),
                    m => format!("Reading your mail, about {m} minutes left"),
                };
                progress(&label, i, missing.len());
            }
            match self.gmail(&format!("/messages/{id}"), &query, GET) {
                Ok(Some(v)) => {
                    if let Some(h) = headers(&v) {
                        self.cache.file.messages.insert(id.to_string(), h);
                    }
                }
                Ok(None) => {} // deleted since it was listed
                Err(e) => {
                    self.cache.save();
                    return Err(e);
                }
            }
            if i % SAVE_EVERY == SAVE_EVERY - 1 {
                self.cache.save();
            }
        }
        self.cache.save();
        Ok(())
    }

    /// Asks Gmail, for each sender that could appear in a suggestion, whether
    /// she has ever written to them. Cheaper and more complete than reading
    /// Sent. Answers are kept for the next scan. Any failure stops the scan:
    /// guessing here could suggest deleting mail from someone she knows.
    fn find_written_to(&mut self, messages: &[Message], people: &mut People, progress: &impl Fn(&str, usize, usize)) -> Result<(), String> {
        let recent = Utc::now() - Days::days(90);
        let mut senders: HashMap<&str, (usize, bool)> = HashMap::new();
        for m in messages.iter().filter(|m| !m.from_email.is_empty()) {
            let s = senders.entry(&m.from_email).or_default();
            s.0 += 1;
            // Mail in Spam that failed its check is never suggested, so it isn't worth asking about.
            s.1 |= if m.spam { m.auth == Auth::Pass } else { m.unread && !m.trashed && m.received_at > recent };
        }
        self.cache.file.written_to.retain(|email, _| senders.contains_key(email.as_str()));
        self.drop_outdated_answers()?;
        let mut ask: Vec<&str> = senders
            .iter()
            .filter(|(e, (count, unread))| (*count >= 3 || *unread) && !people.contacts.contains(**e))
            .map(|(e, _)| *e)
            .filter(|e| !self.cache.file.written_to.contains_key(*e))
            .collect();
        ask.sort();
        for (i, email) in ask.iter().enumerate() {
            progress("Checking who you write to", i, ask.len());
            let q = format!("in:sent {{to:{email} cc:{email} bcc:{email}}}");
            let found = match self.ids(&[("q", &q)], 1) {
                Ok((ids, _)) => !ids.is_empty(),
                Err(e) => {
                    self.cache.save();
                    return Err(e);
                }
            };
            self.cache.file.written_to.insert(email.to_string(), found);
            if i % SAVE_EVERY == SAVE_EVERY - 1 {
                self.cache.save();
            }
        }
        self.cache.save();
        people.written_to.extend(self.cache.file.written_to.iter().filter(|(_, yes)| **yes).map(|(email, _)| email.clone()));
        Ok(())
    }

    /// A saved yes stays true, but mail sent since can turn a no into a yes.
    /// Drops each no that new mail in Sent could have changed, so it is asked again.
    fn drop_outdated_answers(&mut self) -> Result<(), String> {
        let (sent, more) = self.ids(&[("q", "in:sent")], RECENT_SENT)?;
        let new: Vec<&String> = sent.iter().filter(|id| !self.cache.file.sent.contains(id)).collect();
        let noes = self.cache.file.written_to.values().filter(|yes| !**yes).count();
        // With nothing familiar on the page, there may be more new mail beyond it.
        let may_miss_some = more && new.len() == sent.len();
        let asking_is_cheaper = new.len() as f64 * GET >= noes as f64 * LIST;
        if may_miss_some || asking_is_cheaper && !new.is_empty() {
            self.cache.file.written_to.retain(|_, yes| *yes);
        } else {
            let query = [
                ("format", "metadata"),
                ("metadataHeaders", "To"),
                ("metadataHeaders", "Cc"),
                ("metadataHeaders", "Bcc"),
                ("fields", "payload/headers"),
            ];
            for id in new {
                let Some(v) = self.gmail(&format!("/messages/{id}"), &query, GET)? else { continue };
                let recipients = recipients(&v);
                // Matching the whole domain errs towards asking again, and covers other spellings of an address.
                self.cache.file.written_to.retain(|email, yes| *yes || !email.rfind('@').is_some_and(|at| recipients.contains(&email[at..])));
            }
        }
        // Only now: after a failure above, the same mail has to count as new again.
        self.cache.file.sent = sent;
        Ok(())
    }
}

fn reasons(body: &Value) -> String {
    body["error"].to_string()
}
fn too_fast(body: &Value) -> bool {
    let r = reasons(body);
    ["rateLimitExceeded", "userRateLimitExceeded", "RATE_LIMIT_EXCEEDED"].iter().any(|k| r.contains(k))
}
fn refusal(body: &Value) -> String {
    let r = reasons(body);
    let service = if r.contains("people.googleapis.com") { "People API" } else { "Gmail API" };
    if r.contains("accessNotConfigured") || r.contains("SERVICE_DISABLED") {
        format!("The {service} isn't turned on in your Google Cloud project. Turn it on there, wait a few minutes and try again.")
    } else if r.contains("insufficientPermissions") || r.contains("SCOPE_INSUFFICIENT") || r.contains("insufficient authentication scopes") {
        "Google wasn't given permission for this. In Settings, choose Sign in again, and tick every box.".into()
    } else {
        "Google refused the request.".into()
    }
}

/// Splits `"Name" <address>`. The last `<` counts, since names can contain one.
fn split_from(from: &str) -> (String, String) {
    match from.rfind('<') {
        Some(i) => {
            let address = from[i + 1..].split('>').next().unwrap_or("");
            (from[..i].trim().trim_matches('"').replace("\\\"", "\"").trim().to_string(), clean_address(address))
        }
        None => (String::new(), clean_address(from)),
    }
}

/// Gmail escapes previews as HTML. `&amp;` goes last so nothing decodes twice.
fn unescape(s: &str) -> String {
    s.replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// A message's text, up to the reading limit, and the names of its attachments.
#[derive(Default)]
struct Parts {
    html: String,
    plain: String,
    attachments: Vec<String>,
}

impl Parts {
    /// Collects from this part and those nested in it. Attachments themselves
    /// aren't in Gmail's answer, and are never asked for.
    fn read(&mut self, part: &Value) {
        self.attachments.extend(part["filename"].as_str().filter(|name| !name.is_empty()).map(str::to_string));
        let text = match part["mimeType"].as_str() {
            Some("text/html") => &mut self.html,
            Some("text/plain") => &mut self.plain,
            _ => {
                part["parts"].as_array().into_iter().flatten().for_each(|inner| self.read(inner));
                return;
            }
        };
        let data = part["body"]["data"].as_str().unwrap_or("").trim_end_matches('=').as_bytes();
        // Four characters hold three bytes, so a cut has to fall between groups of four.
        let room = phishing::MAX_BODY_BYTES.saturating_sub(text.len()) / 3 * 4;
        if let Ok(bytes) = URL_SAFE_NO_PAD.decode(&data[..data.len().min(room)]) {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
}

/// Everyone a sent message was addressed to, as lowercased header text.
fn recipients(v: &Value) -> String {
    let values = v["payload"]["headers"].as_array().into_iter().flatten().filter_map(|h| h["value"].as_str());
    values.collect::<Vec<_>>().join("\n").to_lowercase()
}

fn headers(v: &Value) -> Option<Headers> {
    let header = |name: &str| {
        v["payload"]["headers"].as_array().into_iter().flatten()
            .find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|h| h["value"].as_str())
    };
    let millis: i64 = v["internalDate"].as_str()?.parse().ok()?;
    let (from_name, from_email) = split_from(header("From").unwrap_or(""));
    let subject = header("Subject").unwrap_or("");
    let snippet = unescape(v["snippet"].as_str().unwrap_or(""));
    Some(Headers {
        // Only the topmost, which is the one Gmail added. It can lack a DMARC
        // result, and a forged header below it must not fill that gap.
        auth: phishing::read_auth(header("Authentication-Results"), Provider::Gmail, &from_email),
        reply_to: split_from(header("Reply-To").unwrap_or("")).1,
        hidden_text: has_hidden_text(&from_name) || has_hidden_text(subject),
        from_name: clean_text(&from_name, MAX_NAME),
        from_email,
        subject: clean_text(subject, MAX_SUBJECT),
        preview: clean_text(&snippet, MAX_PREVIEW),
        padded: has_padding(&snippet),
        received_at: DateTime::from_timestamp_millis(millis)?,
        can_unsubscribe: header("List-Unsubscribe").is_some(),
        bulk: header("List-Unsubscribe").is_some() || header("List-Id").is_some(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<String>>>;

    const FRIEND: &str = "friend@x.example";
    const READ_IN_FULL: [&str; 5] = ["j0", "j1", "j2", "k0", "k1"];

    /// A small stand-in for Google: 620 kept messages, 40 in Trash, and one in
    /// Sent to each of `sent_to`, oldest first.
    fn fake_google(contacts: bool, sent_to: &[&str]) -> (Endpoints, Log) {
        let sent_to: Vec<String> = sent_to.iter().map(|s| s.to_string()).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log: Log = Default::default();
        let seen = log.clone();
        std::thread::spawn(move || {
            let mut stumbles = 0;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut length) = (String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                let mut parts = first.split(' ');
                let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
                let url = Url::parse(&format!("http://x{path}")).unwrap();
                let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned()).unwrap_or_default();
                seen.lock().unwrap().push(format!("{method} {} {}", url.path(), q("q")));
                // The third header read is told to slow down once.
                let (mut status, mut answer) = respond(url.path(), &q, contacts, &sent_to);
                if url.path() == "/g/messages/k2" && stumbles == 0 {
                    stumbles += 1;
                    (status, answer) = (403, json!({ "error": { "errors": [{ "reason": "userRateLimitExceeded" }] } }));
                }
                let text = answer.to_string();
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
            }
        });
        (Endpoints { token: format!("{base}/token"), gmail: format!("{base}/g"), people: format!("{base}/p") }, log)
    }

    fn respond(path: &str, q: &dyn Fn(&str) -> String, contacts: bool, sent_to: &[String]) -> (u16, Value) {
        let list = |ids: Vec<String>| {
            let start: usize = q("pageToken").parse().unwrap_or(0);
            let size: usize = q("maxResults").parse().unwrap();
            let end = (start + size).min(ids.len());
            let mut v = json!({ "messages": ids[start..end].iter().map(|i| json!({ "id": i })).collect::<Vec<_>>() });
            if end < ids.len() {
                v["nextPageToken"] = json!(end.to_string());
            }
            (200, v)
        };
        let named = |p: &str, n: usize| (0..n).map(|i| format!("{p}{i}")).collect::<Vec<_>>();
        let search = q("q");
        match path {
            "/token" => (200, json!({ "access_token": "a", "expires_in": 3600 })),
            "/g/profile" => (200, json!({ "emailAddress": "Me@Gmail.example" })),
            "/p/connections" if contacts => (200, json!({ "connections": [{ "emailAddresses": [{ "value": "Nora@Family.example" }] }] })),
            "/p/connections" => (403, json!({ "error": { "message": "people.googleapis.com", "details": [{ "reason": "SERVICE_DISABLED" }] } })),
            "/g/messages" if q("labelIds") == "TRASH" => list(named("t", 40)),
            "/g/messages" if q("labelIds") == "SPAM" => list(named("j", 3)),
            "/g/messages" if search.starts_with("in:sent") => {
                let matches = |to: &String| search == "in:sent" || search.contains(&format!("{{to:{to} "));
                list((0..sent_to.len()).rev().filter(|i| matches(&sent_to[*i])).map(|i| format!("s{i}")).collect())
            }
            "/g/messages" if search.contains("is:unread") => list(named("k", 2)),
            "/g/messages" if search.contains("is:starred") => list(vec!["k3".into()]),
            "/g/messages" if search.contains("has:userlabels") => list(vec!["k4".into()]),
            "/g/messages" => list(named("k", 620)),
            _ => {
                let id = path.rsplit('/').next().unwrap();
                if id == "k9" {
                    return (404, json!({}));
                }
                if let Some(i) = id.strip_prefix('s') {
                    let to = format!("Someone <{}>", sent_to[i.parse::<usize>().unwrap()].to_uppercase());
                    return (200, json!({ "payload": { "headers": [{ "name": "To", "value": to }] } }));
                }
                if q("format") == "full" {
                    // Unread mail, and mail in Spam from senders she kept mail from or knows.
                    assert!(READ_IN_FULL.contains(&id), "{id}");
                    let part = |kind: &str, text: &str| json!({ "mimeType": kind, "body": { "data": base64::engine::general_purpose::URL_SAFE.encode(text) } });
                    return (200, json!({ "payload": { "mimeType": "multipart/mixed", "parts": [
                        { "mimeType": "multipart/alternative", "parts": [
                            part("text/plain", "Private words"), part("text/html", "Private words <a href='https://evil.example/token'>https://bank.example</a>")
                        ] }, { "mimeType": "application/pdf", "filename": "Private name.pdf.exe", "body": { "attachmentId": "a1" } }
                    ] } }));
                }
                let from = match id {
                    "k0" | "j1" => "Friend <friend@x.example>",
                    "k1" => "Bank <a@stranger.example>",
                    _ => "\"Shop, Inc\" <News@Shop.example>",
                };
                let auth = if id == "k1" { "mx.google.com; dmarc=fail" } else { "mx.google.com; dmarc=pass" };
                let marker = if id == "k1" { "x-other" } else { "list-id" };
                (200, json!({ "id": id, "snippet": "It&#39;s here &amp;lt;", "internalDate": Utc::now().timestamp_millis().to_string(),
                    "payload": { "headers": [{ "name": "From", "value": from }, { "name": "Subject", "value": "Hi" }, { "name": marker, "value": "x" },
                        { "name": "Authentication-Results", "value": auth }, { "name": "Authentication-Results", "value": "mx.google.com; dmarc=pass" }] } }))
            }
        }
    }

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mail-tidy-test-{}-{name}", std::process::id())).join("cache.json");
        let _ = fs::remove_file(&p);
        p
    }
    fn connect(e: Endpoints, path: &Path) -> Client {
        Client::connect_to(e, 1e9, google::test_credentials(), |_| path.into()).unwrap()
    }

    /// The stand-in account, checked once.
    pub(crate) fn scanned(cache: &Path) -> Mailbox {
        connect(fake_google(true, &[FRIEND]).0, cache).scan(10_000, &People::default(), |_, _, _| {}).unwrap()
    }

    #[test]
    fn scans_reads_only_and_remembers_headers() {
        let path = temp("scan");
        let (e, log) = fake_google(true, &[FRIEND]);
        let mut c = connect(e, &path);
        let mb = c.scan(10_000, &People::default(), |_, _, _| {}).unwrap();
        let count = |f: fn(&&Message) -> bool| mb.messages.iter().filter(f).count();
        assert_eq!((count(|m| !m.trashed && !m.spam), count(|m| m.trashed), count(|m| m.spam)), (619, 40, 3)); // k9 vanished
        assert_eq!((count(|m| m.unread), count(|m| m.pinned), count(|m| m.filed)), (2, 1, 1));
        assert!(mb.people.contacts.contains("nora@family.example"));
        assert!(mb.people.written_to.contains("friend@x.example") && mb.people.written_to.contains("me@gmail.example"));
        assert!(!mb.people.written_to.contains("news@shop.example"));
        let m = mb.messages.iter().find(|m| m.id == "k5").unwrap();
        assert_eq!((m.from_name.as_str(), m.from_email.as_str(), m.preview.as_str()), ("Shop, Inc", "news@shop.example", "It's here &lt;"));
        assert!(m.bulk);

        // Only findings are kept from the texts and attachment names.
        let mut read: Vec<_> = mb.messages.iter().filter(|m| m.body.is_some()).collect();
        read.sort_by_key(|m| &m.id);
        assert_eq!(read.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), READ_IN_FULL);
        let link = phishing::Link { host: "evil.example".into(), shown: Some("bank.example".into()) };
        let body = read[4].body.as_ref().unwrap();
        assert!(body.links == [link] && body.program_attached, "{body:?}");
        assert!(mb.notices.len() == 1 && mb.notices[0].contains("text of 5 messages."), "{:?}", mb.notices);
        for kept in [format!("{mb:?}"), fs::read_to_string(&path).unwrap()] {
            assert!(!kept.contains("Private") && !kept.contains("token"));
        }
        assert!(!log.lock().unwrap().iter().any(|l| l.contains("attachments")), "attachments are never asked for");
        // Reading is all it ever does; the only POST is for a sign-in token.
        assert!(log.lock().unwrap().iter().all(|l| l.starts_with("GET ") || l.starts_with("POST /token")));

        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);

        // A second scan by a new client reads nothing again, bar the missing one,
        // and still knows what it found.
        let (e, log) = fake_google(true, &[FRIEND]);
        let again = connect(e, &path).scan(10_000, &People::default(), |_, _, _| {}).unwrap();
        assert_eq!((again.messages.len(), again.messages.iter().filter(|m| m.body.is_some()).count()), (662, 5));
        assert!(again.notices.is_empty(), "no text was read this time: {:?}", again.notices);
        assert_eq!(log.lock().unwrap().iter().filter(|l| l.starts_with("GET /g/messages/")).count(), 1); // k9
    }

    #[test]
    fn who_was_written_to_is_remembered_until_new_mail_is_sent() {
        let path = temp("written");
        let scan = |sent_to: &[&str]| {
            let (e, log) = fake_google(true, sent_to);
            let people = connect(e, &path).scan(10_000, &People::default(), |_, _, _| {}).unwrap().people;
            let searches = log.lock().unwrap().iter().filter(|l| l.contains("in:sent {")).count();
            (people.written_to, searches)
        };
        let (known, searches) = scan(&[FRIEND]);
        assert!(known.contains(FRIEND) && !known.contains("news@shop.example"));
        assert_eq!(searches, 3);

        assert_eq!(scan(&[FRIEND]), (known, 0));

        let (known, searches) = scan(&[FRIEND, "news@shop.example"]);
        assert!(known.contains(FRIEND) && known.contains("news@shop.example"));
        assert_eq!(searches, 2); // the yes isn't asked about again
    }

    #[test]
    fn new_sent_mail_only_reopens_the_answers_it_could_change() {
        let noes = ["a@one.example", "b@two.example", "c@three.example", "d@four.example", "e@five.example", "f@new.example"];
        let after = |name: &str, sent_to: &[&str]| {
            let mut c = connect(fake_google(true, sent_to).0, &temp(name));
            c.cache.file.written_to = noes.iter().map(|e| (e.to_string(), false)).chain([(FRIEND.to_string(), true)]).collect();
            c.cache.file.sent = vec!["s0".into()];
            c.drop_outdated_answers().unwrap();
            let mut left: Vec<String> = c.cache.file.written_to.into_keys().collect();
            left.sort();
            (left, c.cache.file.sent)
        };
        let (left, sent) = after("reopen-one", &[FRIEND, "other@new.example"]);
        assert_eq!(left, ["a@one.example", "b@two.example", "c@three.example", "d@four.example", "e@five.example", FRIEND]);
        assert_eq!(sent, ["s1", "s0"]);

        // So much new mail that the last known message is off the page.
        let (left, _) = after("reopen-all", &vec!["other@new.example"; RECENT_SENT + 1]);
        assert_eq!(left, [FRIEND]);
    }

    #[test]
    fn an_older_cache_is_kept_except_for_what_newer_rules_could_change() {
        let path = temp("older");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let message = |auth| json!({ "from_name": "", "from_email": "", "subject": "", "preview": "", "received_at": Utc::now(), "bulk": true,
            "padded": false, "auth": auth, "reply_to": "", "hidden_text": false });
        let open = |file: Value| {
            fs::write(&path, file.to_string()).unwrap();
            Cache::open(&path, "a@x.example").file
        };
        let messages = json!({ "1": message(Auth::Pass), "2": message(Auth::Unclear) });
        let file = open(json!({ "address": "a@x.example", "messages": messages }));
        assert_eq!(file.messages.keys().collect::<Vec<_>>(), ["1"], "a signature may settle the unclear one");
        assert!(file.messages["1"].can_unsubscribe, "not recorded, so it raises no doubt");

        let saved = |version: u32| json!({ "address": "a@x.example", "messages": messages, "bodies": { "1": Body::default() }, "findings_version": version });
        let current = open(saved(FINDINGS_VERSION));
        assert_eq!((current.messages.len(), current.bodies.len()), (2, 1));
        let outdated = open(saved(FINDINGS_VERSION + 1));
        assert_eq!((outdated.messages.len(), outdated.bodies.len()), (2, 0));
    }

    #[test]
    fn limit_and_missing_contacts_are_reported() {
        let (e, _) = fake_google(false, &[FRIEND]);
        let mb = connect(e, &temp("limit")).scan(100, &People::default(), |_, _, _| {}).unwrap();
        assert_eq!(mb.messages.iter().filter(|m| !m.trashed && !m.spam).count(), 99);
        assert!(mb.notices[0].contains("newest 100") && mb.notices[1].contains("People API isn't turned on"), "{:?}", mb.notices);
    }

    #[test]
    fn a_forged_check_below_gmails_own_is_not_read() {
        let check = |value: &str| json!({ "name": "Authentication-Results", "value": value });
        let auth = |checks: Vec<Value>| {
            let all: Vec<Value> = checks.into_iter().chain([json!({ "name": "From", "value": "a@bank.example" })]).collect();
            headers(&json!({ "internalDate": "0", "payload": { "headers": all } })).unwrap().auth
        };
        let forged = check("mx.google.com; dmarc=pass header.from=bank.example");
        assert_eq!(auth(vec![check("mx.google.com; spf=none"), forged.clone()]), Auth::Unclear);
        assert_eq!(auth(vec![check("mx.google.com; dkim=pass header.i=@bank.example header.s=s1; spf=pass"), forged]), Auth::Pass);
    }

    #[test]
    fn padding_is_noticed_before_it_is_removed() {
        let h = headers(&json!({ "internalDate": "0", "snippet": "Sale\u{34F}\u{200C} \u{34F}\u{200C}" })).unwrap();
        assert!(h.padded);
        assert_eq!(h.preview, "Sale");
    }

    #[test]
    fn hostile_senders_cannot_change_a_search() {
        for bad in ["a@b.example} OR in:inbox", "a b@c.example", "a@b@c.example", "x{y@z.example", "", "-a@b.example", "a@"] {
            assert_eq!(clean_address(bad), "", "{bad}");
        }
        assert_eq!(split_from("Boss <boss@work.example> <real@scam.example>").1, "real@scam.example");
        assert_eq!(split_from("Plain@Mail.example").1, "plain@mail.example");
    }

    #[test]
    fn another_accounts_cache_is_not_used() {
        let path = temp("other");
        let mut cache = Cache::open(&path, "a@x.example");
        cache.file.messages.insert("1".into(), Headers { from_name: String::new(), from_email: String::new(), subject: String::new(), preview: String::new(), received_at: Utc::now(), bulk: false, can_unsubscribe: false, padded: false, auth: Auth::Pass, reply_to: String::new(), hidden_text: false });
        cache.try_save().unwrap();
        assert_eq!(Cache::open(&path, "a@x.example").file.messages.len(), 1);
        assert!(Cache::open(&path, "b@x.example").file.messages.is_empty());
    }

    #[test]
    fn pace_keeps_to_the_limit() {
        let mut p = Pace { per_minute: 60_000.0, available: 0.0, last: Instant::now() };
        let start = Instant::now();
        (0..20).for_each(|_| p.spend(20.0));
        assert!(start.elapsed() >= Duration::from_millis(390));
    }
}
