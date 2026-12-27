//! Reads mail from Fastmail over JMAP (RFC 8620, 8621, 9610).
//!
//! `Client` can't change mail: `call` refuses any method outside `READ_METHODS`,
//! whatever the token allows, and its only other requests download a picture and
//! wait for word of new mail.
//! `Changer` uses a token of its own, and can ask only for what `Change` can
//! describe. So does `ContactEditor`, which only changes the text of a contact.

use crate::filing::{Folder, Folders, Role, Service};
use crate::phishing;
use crate::problem::{Kind, Problem};
use crate::qr::{Allowance, Picture, MAX_PICTURE_BYTES};
use crate::source::{Source, Sources};
use crate::update::{Reach, Say, Updates};
use crate::waiting::{self, Listener};
use crate::web::plain;
use crate::*;
use reqwest::blocking::{Client as Http, Response};
use reqwest::{redirect, StatusCode, Url};
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

#[cfg(feature = "phone")]
pub(crate) mod phone;
#[cfg(feature = "contact-secrets")]
mod contacts;
#[cfg(feature = "contact-secrets")]
pub use contacts::Editor as ContactEditor;

const SESSION_URL: &str = "https://api.fastmail.com/jmap/session";
const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";
const CONTACTS: &str = "urn:ietf:params:jmap:contacts";
const PAGE: usize = 200;
const MAX_SENT: usize = 5_000;
const MAX_TRASH: usize = 5_000;
const MAX_SPAM: usize = 500;
const MAX_CONTACTS: usize = 10_000;
/// In one answer, and in all before everything is read again instead.
const MAX_CHANGES: usize = 500;
const MANY_CHANGES: usize = 3_000;
const UNREADABLE: &str = "Fastmail sent an answer this app couldn't read.";
/// Texts are large, so few are asked for at once.
const BODIES_PER_CALL: usize = 25;

const READ_METHODS: &[&str] = &[
    "Mailbox/get", "Email/query", "Email/get", "ContactCard/query", "ContactCard/get",
    "Email/changes",
];

pub struct Client {
    http: Http,
    token: String,
    api_url: Url,
    /// Where pictures are downloaded from, with gaps to fill in. See `picture`.
    download_url: String,
    /// Where Fastmail says that something changed, with gaps to fill in. See `listener`.
    events_url: String,
    pub username: String,
    mail_account: String,
    contacts_account: Option<String>,
    #[cfg(feature = "contact-secrets")]
    contacts_read_only: Option<bool>,
    /// What Fastmail reports for this token. None if it reports nothing.
    pub read_only: Option<bool>,
    page: usize,
}

/// The token is only ever sent to Fastmail over HTTPS.
fn trusted(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("");
    if cfg!(test) && host == "127.0.0.1" {
        return true;
    }
    url.scheme() == "https" && (host == "fastmail.com" || host.ends_with(".fastmail.com"))
}

/// Fastmail serves what people send from a host of its own, apart from its website.
/// Its name can start with the place that keeps the account, as in `phl-www`.
fn trusted_for_downloads(url: &Url) -> bool {
    let is_place = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
    let for_files = |host: &str| {
        let place = host.strip_suffix("www.fastmailusercontent.com");
        place.is_some_and(|place| place.is_empty() || place.strip_suffix('-').is_some_and(is_place))
    };
    trusted(url) || url.scheme() == "https" && url.host_str().is_some_and(for_files)
}

fn body(response: Result<Response, reqwest::Error>) -> Result<Value, Problem> {
    let response = response.map_err(|e| {
        let text = if e.is_timeout() {
            "Fastmail took too long to answer. Try again in a minute."
        } else {
            "Couldn't reach Fastmail. Check the internet connection, then try again."
        };
        Problem::new(Kind::Offline, text)
    })?;
    match response.status() {
        s if s.is_success() => response.json().map_err(|_| "Fastmail sent an answer this app couldn't read.".into()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            Err(Problem::new(Kind::SignIn, "Fastmail didn't accept the token. Create a new one in Fastmail and sign in again with it."))
        }
        StatusCode::TOO_MANY_REQUESTS => Err(Problem::new(Kind::Offline, "Fastmail asked this app to slow down. Try again in a few minutes.")),
        s if s.is_server_error() => Err(Problem::new(Kind::Offline, format!("Fastmail returned an error ({}). Try again later.", s.as_u16()))),
        s => Err(format!("Fastmail returned an error ({}). Try again later.", s.as_u16()).into()),
    }
}

impl Client {
    pub fn connect(token: &str) -> Result<Self, String> {
        Self::connect_to(SESSION_URL, token)
    }

    /// The same, for code that has to know what kind of problem there was.
    pub(crate) fn sign_in(token: &str) -> Result<Self, Problem> {
        Self::open(SESSION_URL, token, true)
    }

    fn connect_to(session_url: &str, token: &str) -> Result<Self, String> {
        Ok(Self::open(session_url, token, true)?)
    }

    /// Without `for_mail`, a token that can't read mail will do. `mail_account` is
    /// then empty.
    fn open(session_url: &str, token: &str, for_mail: bool) -> Result<Self, Problem> {
        let token = token.trim().to_string();
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err("That doesn't look like a Fastmail API token. Copy it again from Fastmail.".into());
        }
        let http = Http::builder()
            .timeout(Duration::from_secs(60))
            .redirect(redirect::Policy::none())
            .user_agent("MailTidy/0.1")
            .build()
            .map_err(|e| format!("Couldn't start a secure connection: {e}"))?;
        let session = body(http.get(session_url).bearer_auth(&token).send())?;

        let api_url = session["apiUrl"]
            .as_str()
            .and_then(|u| Url::parse(u).ok())
            .filter(trusted)
            .ok_or("Fastmail sent an unexpected address, so the app stopped.")?;
        let primary = |cap: &str| session["primaryAccounts"][cap].as_str().map(str::to_string);
        let mail_account = match primary(MAIL) {
            None if for_mail => return Err("This token can't read mail. Create a new one that includes Email.".into()),
            account => account.unwrap_or_default(),
        };
        let limit = session["capabilities"][CORE]["maxObjectsInGet"].as_u64().unwrap_or(PAGE as u64) as usize;

        Ok(Client {
            read_only: session["accounts"][&mail_account]["isReadOnly"].as_bool(),
            username: session["username"].as_str().unwrap_or("Fastmail account").to_string(),
            #[cfg(feature = "contact-secrets")]
            contacts_read_only: primary(CONTACTS).and_then(|id| session["accounts"][&id]["isReadOnly"].as_bool()),
            contacts_account: primary(CONTACTS),
            page: PAGE.min(limit.max(1)),
            http,
            token,
            api_url,
            download_url: session["downloadUrl"].as_str().unwrap_or("").to_string(),
            events_url: session["eventSourceUrl"].as_str().unwrap_or("").to_string(),
            mail_account,
        })
    }

    fn call(&self, calls: Value) -> Result<Vec<Value>, Problem> {
        let calls_list = calls.as_array().ok_or("Internal error: bad request")?;
        for c in calls_list {
            let name = c[0].as_str().unwrap_or("");
            if !READ_METHODS.contains(&name) {
                return Err(format!("Blocked: {name} is not a read-only request.").into());
            }
        }
        self.send(calls)
    }

    /// Only for `call`, `Changer::change` and `change` in `contacts.rs`, which
    /// decide what may be sent.
    fn send(&self, calls: Value) -> Result<Vec<Value>, Problem> {
        let calls_list = calls.as_array().ok_or("Internal error: bad request")?;
        let expected: Vec<String> = calls_list.iter().map(|c| c[0].as_str().unwrap_or("").to_string()).collect();
        // Only claim the contacts capability when needed: a token without it
        // would have the whole request rejected.
        let mut using = vec![CORE];
        if !self.mail_account.is_empty() {
            using.push(MAIL);
        }
        if expected.iter().any(|n| n.starts_with("ContactCard/")) {
            using.push(CONTACTS);
        }
        let request = json!({ "using": using, "methodCalls": calls });
        let answer = body(self.http.post(self.api_url.clone()).bearer_auth(&self.token).json(&request).send())?;

        let responses = answer["methodResponses"].as_array().cloned().unwrap_or_default();
        let mut results = Vec::new();
        for (i, name) in expected.iter().enumerate() {
            match responses.get(i) {
                Some(r) if r[0] == name.as_str() => results.push(r[1].clone()),
                Some(r) => {
                    let kind = r[1]["type"].as_str().unwrap_or("unknown");
                    return Err(format!("Fastmail couldn't complete {name} ({kind}).").into());
                }
                None => return Err(format!("Fastmail didn't answer {name}.").into()),
            }
        }
        Ok(results)
    }

    /// Pages through a query, newest first, and returns (items, total).
    fn fetch(
        &self,
        kind: &str,
        account: &str,
        query: Value,
        properties: Value,
        limit: usize,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<(Vec<Value>, usize), Problem> {
        let (mut items, mut seen, mut position) = (Vec::new(), HashSet::new(), 0);
        loop {
            let mut q = query.clone();
            q["accountId"] = json!(account);
            q["position"] = json!(position);
            q["limit"] = json!(self.page.min(limit - position));
            q["calculateTotal"] = json!(true);
            let results = self.call(json!([
                [format!("{kind}/query"), q, "q"],
                [format!("{kind}/get"), {
                    "accountId": account,
                    "#ids": { "resultOf": "q", "name": format!("{kind}/query"), "path": "/ids" },
                    "properties": properties,
                }, "g"]
            ]))?;
            let got = results[0]["ids"].as_array().map_or(0, Vec::len);
            // Mail arriving mid-scan shifts positions, so pages can overlap.
            for item in results[1]["list"].as_array().into_iter().flatten() {
                if seen.insert(item["id"].as_str().unwrap_or("").to_string()) {
                    items.push(item.clone());
                }
            }
            position += got;
            let total = results[0]["total"].as_u64().unwrap_or(position as u64) as usize;
            progress(position, total.min(limit));
            if got == 0 || position >= total || position >= limit {
                return Ok((items, total));
            }
        }
    }

    /// Reads up to `limit` of the newest messages. `progress` gets
    /// (what's happening, done, out of). `others` are people known from elsewhere:
    /// her marks and her other accounts. They help choose which texts to read, and
    /// aren't added to the result.
    pub fn scan(&self, limit: usize, others: &People, progress: impl Fn(&str, usize, usize)) -> Result<Mailbox, String> {
        progress("Finding your folders", 0, 0);
        let boxes = Boxes::read(&self.call(json!([self.ask_for_folders()]))?[0]);
        let role = |wanted: &str| boxes.role(wanted);
        let (mut notices, mut text_notices) = (Vec::new(), Vec::new());
        let mut people = People::default();
        people.written_to.insert(self.username.to_lowercase());
        people.own.insert(self.username.to_lowercase());

        // People first. If Sent can't be read, stop: suggesting deletions
        // without knowing who she writes to would be unsafe.
        let sent = role("sent").ok_or("Couldn't find the Sent folder, which is needed to protect people she writes to.")?;
        let (messages, total_sent) = self.fetch(
            "Email", &self.mail_account,
            json!({ "filter": { "inMailbox": sent }, "sort": [{ "property": "receivedAt", "isAscending": false }] }),
            json!(["id", "to", "cc", "bcc"]),
            MAX_SENT,
            |done, of| progress("Learning who you write to", done, of),
        )?;
        people.written_to.extend(messages.iter().flat_map(written_to));
        if total_sent > MAX_SENT {
            notices.push(format!("Only the newest {MAX_SENT} sent messages were checked, so someone you wrote to long ago may not be recognized."));
        }

        match self.contact_addresses(|done, of| progress("Reading your contacts", done, of)) {
            Ok(found) => people.contacts = found,
            Err(why) => notices.push(format!(
                "Contacts weren't checked ({}). Only people you've written to are protected.",
                why.text.trim_end_matches('.')
            )),
        }

        let skip = boxes.skipped();
        let properties = json!(SUMMARY);
        let by_newest = json!([{ "property": "receivedAt", "isAscending": false }]);

        // Trash is read only to learn what she deletes. Role lookups can come
        // back empty, and an empty Trash just means no habits to show.
        let mut messages = Vec::new();
        let mut in_trash = HashSet::new();
        if let Some(trash) = role("trash") {
            let (raw, _) = self.fetch(
                "Email", &self.mail_account,
                json!({ "filter": { "inMailbox": trash }, "sort": by_newest }),
                properties.clone(),
                MAX_TRASH,
                |done, of| progress("Seeing what you usually delete", done, of),
            )?;
            for m in raw.iter().filter_map(|v| boxes.message(v, Group::Trash)) {
                in_trash.insert(m.id.clone());
                messages.push(m);
            }
        }
        if let Some(junk) = role("junk") {
            let (raw, found) = self.fetch(
                "Email", &self.mail_account,
                json!({ "filter": { "inMailbox": junk }, "sort": by_newest }),
                properties.clone(),
                MAX_SPAM,
                |done, of| progress("Looking for real mail in Spam", done, of),
            )?;
            messages.extend(raw.iter().filter_map(|v| boxes.message(v, Group::Spam)).filter(|m| !in_trash.contains(&m.id)));
            if found > MAX_SPAM {
                notices.push(format!("Only the newest {MAX_SPAM} of {found} messages in Spam were checked."));
            }
        }
        let (raw, total) = self.fetch(
            "Email", &self.mail_account,
            json!({ "filter": { "inMailboxOtherThan": skip }, "sort": by_newest }),
            properties,
            limit,
            |done, of| progress("Reading your mail", done, of),
        )?;
        // Labeled and in Trash: count it once, as deleted.
        messages.extend(raw.iter().filter_map(|v| boxes.message(v, Group::Kept)).filter(|m| !in_trash.contains(&m.id)));
        if total > limit {
            notices.push(format!("Only the newest {limit} of {total} messages were read."));
        }
        let others_too = &people.with(others);
        let (ids, more) = phishing::to_read(&messages, others_too, Utc::now());
        if !ids.is_empty() {
            let bodies = self.bodies(&ids, &phishing::from_strangers(&messages, others_too), &progress);
            phishing::add_bodies(&mut messages, ids.len(), more, bodies, &mut text_notices);
        }
        Ok(Mailbox {
            provider: Provider::Fastmail,
            account: self.username.clone(),
            web_account: self.mail_account.clone(),
            folders: boxes.folders.known(),
            messages,
            people,
            total,
            notices,
            text_notices,
        })
    }

    fn ask_for_folders(&self) -> Value {
        json!(["Mailbox/get", { "accountId": self.mail_account, "ids": null, "properties": FOLDER_PROPERTIES }, "m"])
    }

    fn contact_addresses(&self, progress: impl FnMut(usize, usize)) -> Result<HashSet<String>, Problem> {
        let account = self.contacts_account.as_ref().ok_or("not included in this token")?;
        let (cards, _) = self.fetch("ContactCard", account, json!({}), json!(["id", "emails"]), MAX_CONTACTS, progress)?;
        let emails = cards.iter().filter_map(|card| card["emails"].as_object()).flat_map(|all| all.values());
        Ok(emails.filter_map(|e| Some(e["address"].as_str()?.trim().to_lowercase())).collect())
    }

    /// Reads the text and attachment names of these messages, and any QR codes in
    /// the pictures of those from strangers. Keeps only what `Body` holds. A failure ends the reading but not the scan, since the headers
    /// still count: `add_bodies` says how many are missing.
    fn bodies(&self, ids: &[String], strangers: &HashSet<String>, progress: &impl Fn(&str, usize, usize)) -> phishing::Bodies {
        let mut found = HashMap::new();
        let mut allowance = Allowance::default();
        for some in ids.chunks(self.page.min(BODIES_PER_CALL)) {
            progress("Checking for scams", found.len(), ids.len());
            let answer = self.call(json!([["Email/get", {
                "accountId": self.mail_account, "ids": some,
                "properties": ["id", "htmlBody", "bodyValues", "attachments"], "bodyProperties": ["partId", "type", "name", "blobId", "size"],
                "fetchHTMLBodyValues": true, "maxBodyValueBytes": phishing::MAX_BODY_BYTES,
            }, "b"]]));
            let Ok(results) = answer else { break };
            for m in results[0]["list"].as_array().into_iter().flatten() {
                let (html, plain) = texts(m);
                let attachments = m["attachments"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str());
                if let Some(id) = m["id"].as_str() {
                    let mut body = phishing::read_body(&html, &plain, attachments);
                    if strangers.contains(id) {
                        body.qr_sites = allowance.read(&pictures(m), |p| self.picture(p)).sites;
                    }
                    found.insert(id.to_string(), body);
                }
            }
        }
        phishing::Bodies { downloaded: found.len(), found, pictures: allowance.count }
    }

    fn picture(&self, picture: &Picture) -> Option<Vec<u8>> {
        self.download(&picture.id, MAX_PICTURE_BYTES)
    }

    /// Downloads something from a message, and one byte more than `most` if it is
    /// larger. Nothing the sender wrote goes into the address.
    fn download(&self, id: &str, most: usize) -> Option<Vec<u8>> {
        let gaps = [("{accountId}", plain(&self.mail_account)?), ("{blobId}", plain(id)?), ("{name}", "picture"), ("{type}", "application/octet-stream")];
        let address = gaps.iter().fold(self.download_url.clone(), |address, (gap, value)| address.replace(gap, value));
        let url = Url::parse(&address).ok().filter(trusted_for_downloads)?;
        let answer = self.http.get(url).bearer_auth(&self.token).send().ok().filter(|r| r.status().is_success())?;
        let mut bytes = Vec::new();
        answer.take(most as u64 + 1).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }
}

/// The pictures in a message. Fastmail lists those between the text with the text.
fn pictures(m: &Value) -> Vec<Picture> {
    let parts = [&m["htmlBody"], &m["attachments"]].into_iter().filter_map(Value::as_array).flatten();
    let mut found: Vec<Picture> = Vec::new();
    for part in parts {
        let text = |name: &str| part[name].as_str().unwrap_or("");
        found.extend(Picture::new(text("type"), text("name"), text("blobId"), part["size"].as_u64().unwrap_or(0)).filter(|p| !found.contains(p)));
    }
    found
}

/// The HTML and plain text of a message.
fn texts(m: &Value) -> (String, String) {
    // Fastmail lists plain text here too when a message has no HTML.
    let (mut html, mut plain) = (String::new(), String::new());
    for part in m["htmlBody"].as_array().into_iter().flatten() {
        let text = part["partId"].as_str().and_then(|id| m["bodyValues"][id]["value"].as_str()).unwrap_or("");
        match part["type"].as_str() {
            Some("text/html") => html.push_str(text),
            Some("text/plain") => plain.push_str(text),
            _ => {}
        }
    }
    (html, plain)
}

impl Updates for Client {
    fn cursor(&mut self) -> Result<String, Problem> {
        let answer = self.call(json!([["Email/get", { "accountId": self.mail_account, "ids": [], "properties": ["id"] }, "s"]]))?;
        Ok(answer[0]["state"].as_str().ok_or(UNREADABLE)?.into())
    }

    fn whole(&mut self, limit: usize, others: &People, say: Say) -> Result<Mailbox, Problem> {
        Ok(self.scan(limit, others, say)?)
    }

    fn has_news(&mut self, cursor: &str) -> Result<bool, Problem> {
        Ok(self.cursor()? != cursor)
    }

    fn changes(&mut self, mailbox: &mut Mailbox, cursor: &str, _limit: usize, _: Reach, say: Say) -> Result<Option<String>, Problem> {
        let boxes = Boxes::read(&self.call(json!([self.ask_for_folders()]))?[0]);
        let sent = boxes.role("sent").ok_or("Couldn't find the Sent folder, which is needed to protect people she writes to.")?;
        let (mut cursor, mut changed, mut gone) = (cursor.to_string(), HashSet::new(), HashSet::new());
        loop {
            let answer = match self.call(json!([["Email/changes", { "accountId": self.mail_account, "sinceState": cursor, "maxChanges": MAX_CHANGES }, "c"]])) {
                Err(why) if why.text.contains("cannotCalculateChanges") => return Ok(None),
                answer => answer?,
            };
            let ids = |what: &str| answer[0][what].as_array().into_iter().flatten().filter_map(|id| Some(plain(id.as_str()?)?.to_string())).collect::<Vec<_>>();
            changed.extend(ids("created").into_iter().chain(ids("updated")));
            gone.extend(ids("destroyed"));
            let next = answer[0]["newState"].as_str().ok_or(UNREADABLE)?.to_string();
            let more = answer[0]["hasMoreChanges"] == true;
            // Reading everything is quicker than going through this many.
            if changed.len() > MANY_CHANGES || more && next == cursor {
                return Ok(None);
            }
            cursor = next;
            if !more {
                break;
            }
        }
        changed.retain(|id| !gone.contains(id));
        let wanted: Vec<&String> = changed.iter().collect();
        let mut found: HashMap<String, Message> = HashMap::new();
        for (i, some) in wanted.chunks(self.page).enumerate() {
            say("Reading your mail", i * self.page, wanted.len());
            let properties = [SUMMARY.as_slice(), &["to", "cc", "bcc"]].concat();
            let answer = self.call(json!([["Email/get", { "accountId": self.mail_account, "ids": some, "properties": properties }, "e"]]))?;
            // Those that are missing from it were deleted meanwhile.
            for v in answer[0]["list"].as_array().ok_or(UNREADABLE)? {
                if ids_of(v).any(|id| id == sent) {
                    mailbox.people.written_to.extend(written_to(v));
                }
                if let Some(m) = boxes.group(v).and_then(|group| boxes.message(v, group)) {
                    found.insert(m.id.clone(), m);
                }
            }
        }
        mailbox.folders = boxes.folders.known();
        mailbox.replace(|id| changed.contains(id) || gone.contains(id), found);
        Ok(Some(cursor))
    }

    fn contacts(&mut self) -> Result<HashSet<String>, Problem> {
        self.contact_addresses(|_, _| {})
    }

    fn texts(&mut self, ids: &[String], strangers: &HashSet<String>, say: Say) -> phishing::Bodies {
        self.bodies(ids, strangers, &say)
    }

    fn most(&self) -> (usize, usize) {
        (MAX_TRASH, MAX_SPAM)
    }

    fn listener(&self) -> Result<Listener, Problem> {
        let gaps = [("{types}", "Email"), ("{closeafter}", "no"), ("{ping}", waiting::PING)];
        let address = gaps.iter().fold(self.events_url.clone(), |address, (gap, value)| address.replace(gap, value));
        let stream = Url::parse(&address).ok().filter(trusted).map(|url| Listener::stream(url, &self.token)).transpose()?.flatten();
        Ok(stream.unwrap_or_else(|| Listener::every(waiting::OFTEN)))
    }
}

impl Sources for Client {
    fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
        let id = plain(id).ok_or("That message can't be read.")?;
        let results = self.call(json!([["Email/get", {
            "accountId": self.mail_account, "ids": [id],
            "properties": ["id", "headers", "htmlBody", "bodyValues", "attachments"], "bodyProperties": ["partId", "type", "name"],
            "fetchHTMLBodyValues": true, "maxBodyValueBytes": phishing::MAX_BODY_BYTES,
        }, "s"]]))?;
        let m = &results[0]["list"][0];
        if m.is_null() {
            return Ok(None);
        }
        let (html, plain) = texts(m);
        let headers = m["headers"].as_array().into_iter().flatten();
        Ok(Some(Source::new(headers.filter_map(|h| Some((h["name"].as_str()?, h["value"].as_str()?))), &html, &plain)
            .with_attachments(m["attachments"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()))))
    }
}

/// The only changes this app can ask Fastmail for. `Email/set` and `Mailbox/set`
/// can also delete, so what is sent is built here and never passed in.
enum Change<'a> {
    Relocate { message: &'a str, add: &'a [String], remove: &'a [String] },
    SetRead { message: &'a str, read: bool },
    #[cfg(feature = "phone")]
    SetStar { message: &'a str, on: bool },
    MakeFolder { parent: &'a str, name: &'a str },
}

/// What a new folder is called within one request.
const NEW_FOLDER: &str = "new";

impl Change<'_> {
    /// The method and its arguments. An unusual id is refused, because ids become
    /// part of the names of what gets changed.
    fn request(&self, account: &str) -> Result<(&'static str, Value), Problem> {
        let checked = |id: &str| plain(id).map(str::to_string).ok_or("Fastmail sent an unexpected id, so nothing was changed.");
        let update = |message: &str, patch: serde_json::Map<String, Value>| -> Result<_, Problem> {
            Ok(("Email/set", json!({ "accountId": account, "update": { checked(message)?: patch } })))
        };
        match self {
            Change::Relocate { message, add, remove } => {
                let mut patch = serde_json::Map::new();
                for (ids, value) in [(add, json!(true)), (remove, Value::Null)] {
                    for id in *ids {
                        patch.insert(format!("mailboxIds/{}", checked(id)?), value.clone());
                    }
                }
                update(message, patch)
            }
            Change::SetRead { message, read } => {
                let value = if *read { json!(true) } else { Value::Null };
                update(message, [("keywords/$seen".to_string(), value)].into_iter().collect())
            }
            #[cfg(feature = "phone")]
            Change::SetStar { message, on } => {
                let value = if *on { json!(true) } else { Value::Null };
                update(message, [("keywords/$flagged".to_string(), value)].into_iter().collect())
            }
            Change::MakeFolder { parent, name } => {
                Ok(("Mailbox/set", json!({ "accountId": account, "create": { NEW_FOLDER: { "name": name, "parentId": checked(parent)?, "isSubscribed": true } } })))
            }
        }
    }

    /// The answer has to name what was changed. Anything else counts as not done.
    fn confirm(&self, answer: &Value) -> Result<(), Problem> {
        // Fastmail answers null for a message it changed exactly as asked.
        let updated = |message: &str| (answer["updated"].as_object().is_some_and(|all| all.contains_key(message)), &answer["notUpdated"][message]);
        let (done, refused) = match self {
            Change::Relocate { message, .. } | Change::SetRead { message, .. } => updated(message),
            #[cfg(feature = "phone")]
            Change::SetStar { message, .. } => updated(message),
            Change::MakeFolder { .. } => (answer["created"][NEW_FOLDER]["id"].is_string(), &answer["notCreated"][NEW_FOLDER]),
        };
        if done {
            return Ok(());
        }
        Err(match refused["type"].as_str() {
            Some("notFound") => Problem::new(Kind::Gone, "That message or folder isn't in Fastmail any more. Check mail again."),
            Some("forbidden") => "Fastmail doesn't allow that change. The folder may be shared with you by someone else.".into(),
            Some(kind) if kind.chars().all(|c| c.is_ascii_alphanumeric()) => format!("Fastmail didn't make the change ({kind}).").into(),
            _ => "Fastmail didn't confirm the change. Look for the message in Fastmail before trying again.".into(),
        })
    }
}

/// Makes the changes in `filing`, with a token that can change mail.
pub struct Changer(Client);

impl Changer {
    /// `address` is the account the token has to be for.
    pub fn connect(token: &str, address: &str) -> Result<Self, String> {
        Self::check(Client::connect(token)?, address)
    }

    fn check(client: Client, address: &str) -> Result<Self, String> {
        if client.username.to_lowercase() != address {
            return Err("That token is for a different Fastmail account.".into());
        }
        if client.read_only == Some(true) {
            return Err("That token can only read mail. Create one that isn't read-only.".into());
        }
        Ok(Changer(client))
    }

    fn change(&self, change: Change) -> Result<Value, Problem> {
        let (method, arguments) = change.request(&self.0.mail_account)?;
        let answer = self.0.send(json!([[method, arguments, "c"]]))?.swap_remove(0);
        change.confirm(&answer)?;
        Ok(answer)
    }
}

const FOLDER_PROPERTIES: [&str; 4] = ["id", "name", "parentId", "role"];

/// What Fastmail answered about its folders.
fn folders(answer: &Value) -> Folders {
    let folder = |b: &Value| {
        let role = match b["role"].as_str() {
            None => Role::Folder,
            Some("inbox") => Role::Inbox,
            Some("archive") => Role::Archive,
            Some("trash") => Role::Trash,
            Some("junk") => Role::Spam,
            Some(_) => Role::Other,
        };
        Some(Folder { id: b["id"].as_str()?.into(), parent: b["parentId"].as_str().map(str::to_string), name: b["name"].as_str()?.into(), role })
    };
    Folders(answer["list"].as_array().into_iter().flatten().filter_map(folder).collect())
}

impl Service for Changer {
    fn folders(&mut self) -> Result<Folders, Problem> {
        let boxes = self.0.call(json!([["Mailbox/get", {
            "accountId": self.0.mail_account, "ids": null, "properties": FOLDER_PROPERTIES
        }, "m"]]))?;
        Ok(folders(&boxes[0]))
    }

    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem> {
        let found = self.0.call(json!([["Email/get", { "accountId": self.0.mail_account, "ids": [message], "properties": ["mailboxIds"] }, "e"]]))?;
        let folders = found[0]["list"][0]["mailboxIds"].as_object().ok_or_else(|| Problem::new(Kind::Gone, "That message isn't in Fastmail any more. Check mail again."))?;
        Ok(folders.keys().cloned().collect())
    }

    fn make_folder(&mut self, _: &Folders, parent: &str, name: &str) -> Result<String, Problem> {
        let answer = self.change(Change::MakeFolder { parent, name })?;
        Ok(answer["created"][NEW_FOLDER]["id"].as_str().unwrap_or_default().to_string())
    }

    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
        self.change(Change::Relocate { message, add, remove }).map(|_| None)
    }

    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem> {
        self.change(Change::SetRead { message, read }).map(drop)
    }
}

/// The folders that Fastmail says a message is in.
/// What a scan asks about each message.
const SUMMARY: [&str; 12] = [
    "id", "threadId", "from", "replyTo", "subject", "preview", "receivedAt", "keywords", "mailboxIds",
    "header:Authentication-Results:asRaw:all", "header:List-Unsubscribe:asRaw", "header:List-Id:asRaw",
];

/// Which list of `Mailbox.messages` a message belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Trash,
    Spam,
    Kept,
}

/// The account's folders, and those with a purpose by the name Fastmail has for it.
struct Boxes {
    folders: Folders,
    roles: HashMap<String, String>,
}

impl Boxes {
    fn read(answer: &Value) -> Self {
        let mut roles = HashMap::new();
        for b in answer["list"].as_array().into_iter().flatten() {
            if let (Some(role), Some(id)) = (b["role"].as_str(), b["id"].as_str()) {
                roles.entry(role.to_string()).or_insert(id.to_string());
            }
        }
        Boxes { folders: folders(answer), roles }
    }

    fn role(&self, wanted: &str) -> Option<String> {
        self.roles.get(wanted).cloned()
    }

    fn having(&self, roles: &[&str]) -> Vec<String> {
        roles.iter().filter_map(|r| self.role(r)).collect()
    }

    /// Folders whose mail isn't read as mail she kept.
    fn skipped(&self) -> Vec<String> {
        self.having(&["trash", "junk", "drafts", "sent"])
    }

    fn message(&self, v: &Value, group: Group) -> Option<Message> {
        let mut m = message(v)?;
        m.trashed = group == Group::Trash;
        m.spam = group == Group::Spam;
        m.places = self.folders.places(ids_of(v));
        if group == Group::Kept {
            let not_filed = [self.having(&["inbox", "archive"]), self.skipped()].concat();
            m.filed = ids_of(v).any(|id| !not_filed.iter().any(|other| other == id));
            m.folders = self.folders.topics(ids_of(v));
        }
        Some(m)
    }

    /// The same choice that a scan makes with its searches. None for mail that is only in
    /// Sent or Drafts.
    fn group(&self, v: &Value) -> Option<Group> {
        let within = |role: &str| self.roles.get(role).is_some_and(|wanted| ids_of(v).any(|id| id == wanted));
        let skipped = self.skipped();
        match () {
            () if within("trash") => Some(Group::Trash),
            () if within("junk") => Some(Group::Spam),
            () if ids_of(v).any(|id| !skipped.iter().any(|other| other == id)) => Some(Group::Kept),
            () => None,
        }
    }
}

/// Everyone a message was sent to.
fn written_to(m: &Value) -> impl Iterator<Item = String> + '_ {
    let all = ["to", "cc", "bcc"].into_iter().filter_map(|field| m[field].as_array()).flatten();
    all.filter_map(|a| Some(a["email"].as_str()?.trim().to_lowercase()))
}

fn ids_of(v: &Value) -> impl Iterator<Item = &str> {
    v["mailboxIds"].as_object().into_iter().flatten().map(|(id, _)| id.as_str())
}

fn message(v: &Value) -> Option<Message> {
    let keyword = |k: &str| v["keywords"][k].as_bool().unwrap_or(false);
    let text = |v: &Value, max| clean_text(v.as_str().unwrap_or(""), max);
    let from = &v["from"][0];
    let from_email = from["email"].as_str().unwrap_or("").trim().to_lowercase();
    // Fastmail adds several, each with some of its results. Asked for with
    // ":all", because without it only the last copy comes back, which the sender
    // may have written.
    let checks = v["header:Authentication-Results:asRaw:all"].as_array().into_iter().flatten().filter_map(Value::as_str);
    Some(Message {
        id: v["id"].as_str()?.to_string(),
        thread_id: v["threadId"].as_str().unwrap_or("").to_string(),
        from_name: text(&from["name"], MAX_NAME),
        subject: text(&v["subject"], MAX_SUBJECT),
        preview: text(&v["preview"], MAX_PREVIEW),
        received_at: v["receivedAt"].as_str()?.parse().ok()?,
        unread: !keyword("$seen"),
        pinned: keyword("$flagged"),
        answered: keyword("$answered"),
        padded: v["preview"].as_str().is_some_and(has_padding),
        bulk: v["header:List-Unsubscribe:asRaw"].is_string() || v["header:List-Id:asRaw"].is_string(),
        can_unsubscribe: v["header:List-Unsubscribe:asRaw"].is_string(),
        auth: phishing::read_auth(checks, Provider::Fastmail, &from_email),
        reply_to: clean_address(v["replyTo"][0]["email"].as_str().unwrap_or("")),
        hidden_text: [&from["name"], &v["subject"]].iter().any(|t| t.as_str().is_some_and(has_hidden_text)),
        from_email,
        ..Default::default()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const MARKED: &str = "club@marked.example";

    /// A small stand-in for Fastmail: 450 promos, one contact, one sent message.
    fn fake_fastmail(contacts: bool, status: u16) -> (String, Arc<Mutex<Vec<Value>>>) {
        fake_fastmail_with(contacts, status, json!(true))
    }

    fn fake_fastmail_with(contacts: bool, status: u16, read_only: Value) -> (String, Arc<Mutex<Vec<Value>>>) {
        fake_fastmail_that(contacts, status, read_only, "fmu1-test", respond)
    }

    pub(super) fn fake_fastmail_that(contacts: bool, status: u16, read_only: Value, token: &'static str, respond: impl Fn(&Value) -> Value + Send + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let (url, seen) = (base.clone(), log.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut length, mut auth, mut first) = (0, false, String::new());
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let l = line.to_lowercase();
                    if let Some(n) = l.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    auth |= line.trim().ends_with(&format!("Bearer {token}"));
                    if line.trim().is_empty() {
                        break;
                    }
                }
                assert!(auth, "token missing");
                let mut buf = vec![0; length];
                reader.read_exact(&mut buf).unwrap();
                if let Some(rest) = first.strip_prefix("GET /download/") {
                    assert_eq!(rest.split(' ').next(), Some("acc/G1/picture?type=application/octet-stream"));
                    let code = crate::qr::tests::code_as_png();
                    write!(stream, "HTTP/1.1 200 X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", code.len()).unwrap();
                    stream.write_all(&code).unwrap();
                    continue;
                }
                let answer = if first.starts_with("GET") {
                    let mut primary = json!({ MAIL: "acc" });
                    if contacts {
                        primary[CONTACTS] = json!("acc");
                    }
                    json!({
                        "username": "Pat@fastmail.example", "apiUrl": format!("{url}/api"), "downloadUrl": format!("{url}/download/{{accountId}}/{{blobId}}/{{name}}?type={{type}}"),
                        "primaryAccounts": primary, "accounts": { "acc": { "isReadOnly": read_only } },
                        "capabilities": { CORE: { "maxObjectsInGet": 500 } }
                    })
                } else {
                    let request: Value = serde_json::from_slice(&buf).unwrap();
                    seen.lock().unwrap().push(request.clone());
                    respond(&request)
                };
                let text = answer.to_string();
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
            }
        });
        (format!("{base}/session"), log)
    }

    /// A stand-in that asks `answer` about each method. An `error` in what it says
    /// becomes one of Fastmail's.
    #[cfg(feature = "phone")]
    pub(crate) fn serve(answer: impl Fn(&str, &Value) -> Value + Send + 'static) -> String {
        fake_fastmail_that(true, 200, json!(false), "token", move |request| {
            let responses = request["methodCalls"].as_array().unwrap().iter().fold(Vec::<Value>::new(), |mut done, call| {
                let mut arguments = call[1].clone();
                if arguments["#ids"].is_object() {
                    arguments["ids"] = done[0][1]["ids"].clone();
                }
                let said = answer(call[0].as_str().unwrap(), &arguments);
                done.push(if said["error"].is_string() { json!(["error", { "type": said["error"] }, "x"]) } else { json!([call[0], said, "x"]) });
                done
            });
            json!({ "methodResponses": responses })
        }).0
    }

    fn respond(request: &Value) -> Value {
        let calls = request["methodCalls"].as_array().unwrap();
        let name = calls[0][0].as_str().unwrap();
        if name == "Mailbox/get" {
            return json!({ "methodResponses": [["Mailbox/get", { "list": [
                { "id": "in", "role": "inbox", "name": "Inbox" }, { "id": "se", "role": "sent", "name": "Sent" }, { "id": "tr", "role": "trash", "name": "Trash" },
                { "id": "sp", "role": "junk", "name": "Spam" },
                { "id": "cu", "role": null, "name": "Bills" }, { "id": "cu26", "role": null, "name": "2026", "parentId": "cu" }
            ]}, "m"]] });
        }
        let args = &calls[0][1];
        if name == "Mailbox/set" {
            let made = if args["create"]["new"]["name"] == "refused" { json!({ "notCreated": { "new": { "type": "forbidden" } } }) } else { json!({ "created": { "new": { "id": "made" } } }) };
            return json!({ "methodResponses": [[name, made, "c"]] });
        }
        if name == "Email/set" {
            let id = args["update"].as_object().unwrap().keys().next().unwrap();
            let answer = match id.as_str() {
                "gone" => json!({ "notUpdated": { id: { "type": "notFound" } } }),
                "silent" => json!({ "updated": {} }),
                _ => json!({ "updated": { id: null } }),
            };
            return json!({ "methodResponses": [[name, answer, "c"]] });
        }
        if name == "Email/get" && args["properties"] == json!(["mailboxIds"]) {
            let list = if args["ids"][0] == "gone" { json!([]) } else { json!([{ "id": args["ids"][0], "mailboxIds": { "in": true } }]) };
            return json!({ "methodResponses": [[name, { "list": list }, "e"]] });
        }
        if name == "Email/get" && args["properties"][1] == "headers" {
            let list = if args["ids"][0] == "gone" { json!([]) } else { json!([{
                "id": args["ids"][0], "headers": [{ "name": "Received", "value": " from a.example" }, { "name": "Subject", "value": " Hello" }],
                "attachments": [{ "name": "Bill.pdf" }], "htmlBody": [{ "partId": "1", "type": "text/html" }], "bodyValues": { "1": { "value": "<p>Seen</p><p hidden>Unseen</p>" } }
            }]) };
            return json!({ "methodResponses": [[name, { "list": list }, "s"]] });
        }
        if name == "Email/get" {
            // Only recent unread mail may have its text read, which is m2, and mail
            // in Spam from someone known, which j1 is once its sender is marked.
            let ids = args["ids"].as_array().unwrap();
            assert!(ids.iter().all(|id| id == "m2" || id == "j1"), "{ids:?}");
            let texts: Vec<Value> = ids.iter().map(|id| json!({
                "id": id, "attachments": [{ "partId": "2", "type": "image/svg+xml", "name": "Private name.svg", "blobId": "G2", "size": 9 }],
                "htmlBody": [{ "partId": "1", "type": "text/html" }, { "partId": "3", "type": "image/png", "name": "Private code.png", "blobId": "G1", "size": 900 }],
                "bodyValues": { "1": { "value": "Private words <a href='https://evil.example/token'>https://bank.example</a>" } }
            })).collect();
            return json!({ "methodResponses": [["Email/get", { "list": texts }, "b"]] });
        }
        let all: Vec<Value> = if name == "ContactCard/query" {
            vec![json!({ "id": "c1", "emails": { "a": { "address": "Nora@Family.example" } } })]
        } else if args["filter"]["inMailbox"] == "se" {
            vec![json!({ "id": "s1", "to": [{ "email": "Friend@x.example" }], "cc": null, "bcc": null })]
        } else if args["filter"]["inMailbox"] == "tr" {
            (0..12).map(|i| json!({
                // m0 is also labeled, so it turns up in the main scan too.
                "id": if i == 0 { "m0".to_string() } else { format!("t{i}") }, "mailboxIds": { "tr": true },
                "from": [{ "email": "news@shop.example" }], "receivedAt": "2026-10-02T10:00:00Z", "keywords": {}
            })).collect()
        } else if args["filter"]["inMailbox"] == "sp" {
            vec![json!({ "id": "j1", "from": [{ "email": MARKED }], "receivedAt": "2026-10-02T10:00:00Z",
                "header:Authentication-Results:asRaw:all": [" mx2.messagingengine.com; dmarc=pass"] })]
        } else {
            assert_eq!(args["filter"]["inMailboxOtherThan"], json!(["tr", "sp", "se"]));
            (0..450).map(|i| if i == 2 { json!({
                "id": "m2", "threadId": "T2", "from": [{ "name": "Bank\u{202e}", "email": "a@stranger.example" }], "subject": "Hello\r\nthere",
                "replyTo": [{ "email": "B@Elsewhere.example" }],
                "preview": "", "receivedAt": Utc::now().to_rfc3339(), "keywords": {}, "mailboxIds": { "in": true },
                "header:Authentication-Results:asRaw:all": [" mx2.messagingengine.com;\r\n x-csa=none; x-ptr=pass smtp.helo=a.example",
                    " mx2.messagingengine.com; bimi=skipped (DMARC did not pass)", " mx2.messagingengine.com; arc=none (no signatures found)",
                    " mx2.messagingengine.com;\r\n dkim=none; dmarc=fail; spf=none", " mx2.messagingengine.com; dmarc=pass"]
            }) } else { json!({
                "id": format!("m{i}"), "from": [{ "name": "Shop", "email": "News@Shop.example" }], "subject": "Sale",
                "preview": "Hi", "receivedAt": "2026-10-01T10:00:00Z", "keywords": {},
                "mailboxIds": if i == 1 { json!({ "in": true, "cu": true }) } else { json!({ "in": true }) },
                "header:List-Unsubscribe:asRaw": " <https://x>", "header:List-Id:asRaw": null
            }) }).collect()
        };
        let (start, limit) = (args["position"].as_u64().unwrap() as usize, args["limit"].as_u64().unwrap() as usize);
        let page: Vec<_> = all.iter().skip(start).take(limit).cloned().collect();
        let ids: Vec<_> = page.iter().map(|p| p["id"].clone()).collect();
        json!({ "methodResponses": [
            [name, { "ids": ids, "total": all.len() }, "q"], [calls[1][0], { "list": page }, "g"]
        ]})
    }

    #[test]
    fn padding_is_noticed_before_it_is_removed() {
        let m = message(&json!({ "id": "1", "receivedAt": "2026-10-01T10:00:00Z", "preview": "Sale\u{34F}\u{200C} \u{34F}\u{200C}" })).unwrap();
        assert!(m.padded);
        assert_eq!(m.preview, "Sale");
    }

    #[test]
    fn scans_every_page_and_learns_people() {
        let (url, log) = fake_fastmail(true, 200);
        let c = Client::connect_to(&url, " fmu1-test \n").unwrap();
        assert_eq!(c.read_only, Some(true));
        let mb = c.scan(10_000, &People::default(), |_, _, _| {}).unwrap();
        let count = |f: fn(&&Message) -> bool| mb.messages.iter().filter(f).count();
        assert_eq!((count(|m| !m.trashed && !m.spam), count(|m| m.trashed), count(|m| m.filed), mb.total), (449, 12, 1, 450));
        assert_eq!(count(|m| m.spam), 1);
        assert_eq!(mb.folders, [KnownFolder { id: "cu".into(), path: "Bills".into() }], "a folder for a year counts as the one it is in");
        assert!(mb.messages.iter().all(|m| m.folders == if m.filed { vec!["cu".to_string()] } else { vec![] }));
        assert!(mb.messages.iter().filter(|m| !m.trashed && !m.spam).all(|m| m.places == if m.filed { vec!["Inbox", "Bills"] } else { vec!["Inbox"] }));
        assert!(mb.messages.iter().filter(|m| m.trashed).all(|m| m.places == ["Trash"]));
        assert_eq!(mb.web_account, "acc");
        assert!(mb.people.contacts.contains("nora@family.example"));
        assert!(mb.people.written_to.contains("friend@x.example"));
        assert!(mb.people.written_to.contains("pat@fastmail.example"));
        let first = mb.messages.iter().find(|m| !m.trashed && !m.spam).unwrap();
        assert!(first.bulk && first.unread);
        assert_eq!(first.from_email, "news@shop.example");
        for request in log.lock().unwrap().iter() {
            for c in request["methodCalls"].as_array().unwrap() {
                assert!(READ_METHODS.contains(&c[0].as_str().unwrap()));
            }
        }
    }

    /// The stand-in account, checked once.
    pub(crate) fn scanned(others: &People) -> Mailbox {
        let (url, _) = fake_fastmail(true, 200);
        Client::connect_to(&url, "fmu1-test").unwrap().scan(10_000, others, |_, _, _| {}).unwrap()
    }

    #[test]
    fn mail_in_spam_from_a_marked_sender_is_read_before_it_counts_as_real() {
        let was_read = |mb: &Mailbox| mb.messages.iter().find(|m| m.id == "j1").unwrap().body.is_some();
        assert!(!was_read(&scanned(&People::default())));
        let marked = scanned(&People { marked: BTreeSet::from([MARKED.into()]), ..Default::default() });
        assert!(was_read(&marked));
        assert!(!marked.people.know(MARKED), "others' people aren't saved with this account");
    }

    #[test]
    fn an_unread_message_is_read_but_its_text_is_not_kept() {
        let mb = scanned(&People::default());
        let m = mb.messages.iter().find(|m| m.id == "m2").unwrap();
        assert_eq!((m.from_name.as_str(), m.subject.as_str(), m.reply_to.as_str()), ("Bank", "Hello there", "b@elsewhere.example"));
        assert_eq!(m.auth, phishing::Auth::Fail, "the sender's own copy below must not count");
        assert!(m.hidden_text);
        let link = phishing::Link { host: "evil.example".into(), shown: Some("bank.example".into()), asks: false };
        let body = m.body.as_ref().unwrap();
        assert!(body.links == [link] && body.page_or_macro_attached && body.qr_sites == ["evil.example"], "{body:?}");
        assert_eq!(mb.messages.iter().filter(|m| m.body.is_some()).count(), 1);
        assert!(!format!("{mb:?}").contains("Private") && !format!("{mb:?}").contains("token"));
        assert!(mb.notices.is_empty() && mb.text_notices.len() == 2);
        assert!(mb.text_notices[0].contains("read the text of 1 message.") && mb.text_notices[1].contains("1 picture"), "{:?}", mb.text_notices);
    }

    #[test]
    fn pictures_are_only_downloaded_from_fastmail() {
        let trusts = |url: &str| trusted_for_downloads(&Url::parse(url).unwrap());
        for good in ["https://www.fastmailusercontent.com/jmap/download/a/b/c", "https://phl-www.fastmailusercontent.com/jmap/download/a/b/c", "https://api.fastmail.com/x"] {
            assert!(trusts(good), "{good}");
        }
        for bad in ["http://www.fastmailusercontent.com/x", "http://phl-www.fastmailusercontent.com/x", "https://evilwww.fastmailusercontent.com/x", "https://-www.fastmailusercontent.com/x",
            "https://a.phl-www.fastmailusercontent.com/x", "https://evil.fastmailusercontent.com/x", "https://fastmailusercontent.com.evil.example/x", "https://evil.example/x"] {
            assert!(!trusts(bad), "{bad}");
        }
        assert!(!trusted(&Url::parse("https://www.fastmailusercontent.com/x").unwrap()), "mail itself never comes from there");

    }

    #[test]
    fn limit_and_missing_contacts_are_reported() {
        let (url, _) = fake_fastmail(false, 200);
        let mb = Client::connect_to(&url, "fmu1-test").unwrap().scan(250, &People::default(), |_, _, _| {}).unwrap();
        assert_eq!((mb.messages.iter().filter(|m| !m.trashed && !m.spam).count(), mb.total, mb.notices.len(), mb.text_notices.len()), (249, 450, 2, 2));
    }

    #[test]
    fn writes_are_refused_before_they_are_sent() {
        let (url, log) = fake_fastmail(true, 200);
        let c = Client::connect_to(&url, "fmu1-test").unwrap();
        for method in ["Email/set", "Email/import", "EmailSubmission/set", "Mailbox/set"] {
            assert!(c.call(json!([[method, {}, "x"]])).unwrap_err().text.starts_with("Blocked"));
        }
        assert!(log.lock().unwrap().is_empty());
    }

    const PAT: &str = "pat@fastmail.example";

    fn changer() -> (Changer, Arc<Mutex<Vec<Value>>>) {
        let (url, log) = fake_fastmail_with(false, 200, json!(false));
        (Changer::check(Client::connect_to(&url, "fmu1-test").unwrap(), PAT).unwrap(), log)
    }

    #[test]
    fn a_change_is_sent_in_full_and_nothing_more() {
        let (mut c, log) = changer();
        let folders = c.folders().unwrap();
        assert_eq!(folders.names("cu26"), ["Bills", "2026"]);
        assert_eq!(c.folders_of("M1").unwrap(), ["in"]);
        log.lock().unwrap().clear();

        c.relocate("M1", &["cu26".into()], &["in".into()]).unwrap();
        c.relocate("M1", &["tr".into()], &["in".into(), "cu".into()]).unwrap();
        c.set_read("M1", true).unwrap();
        c.set_read("M1", false).unwrap();
        assert_eq!(c.make_folder(&folders, "cu26", "12").unwrap(), "made");
        let sent: Vec<Value> = log.lock().unwrap().iter().map(|r| r["methodCalls"].clone()).collect();
        assert_eq!(sent, [
            json!([["Email/set", { "accountId": "acc", "update": { "M1": { "mailboxIds/cu26": true, "mailboxIds/in": null } } }, "c"]]),
            json!([["Email/set", { "accountId": "acc", "update": { "M1": { "mailboxIds/tr": true, "mailboxIds/in": null, "mailboxIds/cu": null } } }, "c"]]),
            json!([["Email/set", { "accountId": "acc", "update": { "M1": { "keywords/$seen": true } } }, "c"]]),
            json!([["Email/set", { "accountId": "acc", "update": { "M1": { "keywords/$seen": null } } }, "c"]]),
            json!([["Mailbox/set", { "accountId": "acc", "create": { "new": { "name": "12", "parentId": "cu26", "isSubscribed": true } } }, "c"]]),
        ]);
    }

    #[test]
    fn a_change_that_isnt_confirmed_is_an_error() {
        let (mut c, _) = changer();
        let folders = c.folders().unwrap();
        assert!(c.set_read("gone", true).unwrap_err().text.contains("isn't in Fastmail any more"));
        assert!(c.folders_of("gone").unwrap_err().text.contains("isn't in Fastmail any more"));
        assert!(c.set_read("silent", true).unwrap_err().text.contains("didn't confirm"));
        assert!(c.make_folder(&folders, "cu", "refused").unwrap_err().text.contains("doesn't allow"));
    }

    #[test]
    fn an_unusual_id_is_never_sent() {
        let (mut c, log) = changer();
        let folders = c.folders().unwrap();
        log.lock().unwrap().clear();
        for bad in ["", "a/b", "in\"", "a~1b"] {
            assert!(c.set_read(bad, true).is_err() && c.relocate("M1", &[bad.into()], &[]).is_err());
            assert!(c.relocate("M1", &[], &[bad.into()]).is_err() && c.make_folder(&folders, bad, "12").is_err());
        }
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn a_token_for_changes_must_be_the_same_accounts_and_able_to() {
        let connect = |read_only: Value, address| Changer::check(Client::connect_to(&fake_fastmail_with(false, 200, read_only).0, "fmu1-test").unwrap(), address);
        assert!(connect(json!(false), "someone@fastmail.example").err().unwrap().contains("different Fastmail account"));
        assert!(connect(json!(true), PAT).err().unwrap().contains("only read"));
        assert!(connect(Value::Null, PAT).is_ok());
    }

    #[test]
    fn bad_tokens_and_untrusted_hosts_are_refused() {
        let (url, _) = fake_fastmail(true, 401);
        assert!(Client::connect_to(&url, "fmu1-test").err().unwrap().contains("didn't accept"));
        assert!(Client::connect_to(&url, "  ").is_err());
        for bad in ["http://api.fastmail.com/", "https://fastmail.com.evil.example/", "https://evilfastmail.com/"] {
            assert!(!trusted(&Url::parse(bad).unwrap()), "{bad}");
        }
        assert!(trusted(&Url::parse("https://api.fastmail.com/jmap/api/").unwrap()));
    }

    #[test]
    fn one_message_is_read_with_its_headers() {
        let (url, _) = fake_fastmail(true, 200);
        let mut c = Client::connect_to(&url, "fmu1-test").unwrap();
        let source = c.source("m1").unwrap().unwrap();
        assert_eq!((source.text.as_str(), source.headers.len(), source.headers[1].value.as_str()), ("Seen", 2, "Hello"));
        assert_eq!(source.attachments, ["Bill.pdf"]);
        assert!(c.source("gone").unwrap().is_none());
        assert!(c.source("m1/../x").is_err());
    }

    /// A stand-in whose mail changes. Each change has a number, and the state is the last one.
    type Changing = Arc<Mutex<(Vec<Value>, Vec<(&'static str, String)>)>>;

    fn changing_fastmail(mail: &Changing) -> (String, Arc<Mutex<Vec<Value>>>) {
        let mail = mail.clone();
        let one = move |name: &str, args: &Value| {
            let (all, changes) = &*mail.lock().unwrap();
            let state = changes.len().to_string();
            match name {
                "Mailbox/get" => json!({ "list": [
                    { "id": "in", "role": "inbox", "name": "Inbox" }, { "id": "se", "role": "sent", "name": "Sent" }, { "id": "tr", "role": "trash", "name": "Trash" },
                    { "id": "sp", "role": "junk", "name": "Spam" }, { "id": "dr", "role": "drafts", "name": "Drafts" }, { "id": "cu", "role": null, "name": "Bills" }
                ]}),
                "Email/query" => {
                    let has = |m: &Value, id: &Value| m["mailboxIds"][id.as_str().unwrap()] == true;
                    let filter = &args["filter"];
                    let fits = |m: &&Value| match filter["inMailboxOtherThan"].as_array() {
                        Some(skip) => m["mailboxIds"].as_object().unwrap().keys().any(|id| !skip.contains(&json!(id))),
                        None => has(m, &filter["inMailbox"]),
                    };
                    let ids: Vec<_> = all.iter().filter(fits).map(|m| m["id"].clone()).collect();
                    json!({ "total": ids.len(), "ids": ids })
                }
                "Email/get" => json!({ "state": state, "list": args["ids"].as_array().unwrap().iter().filter_map(|id| all.iter().find(|m| m["id"] == *id)).collect::<Vec<_>>() }),
                "Email/changes" => {
                    // Two at a time, to see that all are asked for.
                    let since: usize = args["sinceState"].as_str().unwrap().parse().unwrap();
                    let to = (since + 2).min(changes.len());
                    let of = |kind: &str| changes[since..to].iter().filter(|(k, _)| *k == kind).map(|(_, id)| id.clone()).collect::<Vec<_>>();
                    json!({ "newState": to.to_string(), "hasMoreChanges": to < changes.len(), "created": of("created"), "updated": of("updated"), "destroyed": of("destroyed") })
                }
                "ContactCard/query" => json!({ "ids": ["c1"], "total": 1 }),
                _ => json!({ "list": [{ "id": "c1", "emails": { "a": { "address": "nora@family.example" } } }] }),
            }
        };
        fake_fastmail_that(true, 200, json!(true), "fmu1-test", move |request| {
            let mut done: Vec<Value> = Vec::new();
            for call in request["methodCalls"].as_array().unwrap() {
                let mut args = call[1].clone();
                if args["#ids"].is_object() {
                    args["ids"] = done[0][1]["ids"].clone();
                }
                done.push(json!([call[0], one(call[0].as_str().unwrap(), &args), "x"]));
            }
            json!({ "methodResponses": done })
        })
    }

    #[test]
    fn an_update_finds_what_a_whole_check_would() {
        let start = Utc::now();
        let mail = |id: &str, hours: i64, from: &str, places: Value| json!({
            "id": id, "threadId": "T", "from": [{ "email": from }], "to": [{ "email": format!("to-{id}@x.example") }], "subject": "Hello", "preview": "Hi",
            "receivedAt": (start - chrono::Duration::hours(hours)).to_rfc3339(), "keywords": {}, "mailboxIds": places,
            "htmlBody": [{ "partId": "1", "type": "text/html" }], "bodyValues": { "1": { "value": "<a href='https://evil.example/a'>https://bank.example</a>" } }
        });
        let stranger = "a@stranger.example";
        let all: Changing = Arc::new(Mutex::new((vec![
            mail("m1", 1, stranger, json!({ "in": true })), mail("m2", 2, stranger, json!({ "in": true })), mail("m3", 3, stranger, json!({ "in": true })),
            mail("m4", 4, stranger, json!({ "in": true })), mail("m5", 5, "b@stranger.example", json!({ "in": true })), mail("s1", 5, "pat@fastmail.example", json!({ "se": true })),
        ], Vec::new())));
        let (url, log) = changing_fastmail(&all);
        let connect = || Box::new(Client::connect_to(&url, "fmu1-test").unwrap()) as Box<dyn Updates>;
        let asked_from = std::cell::Cell::new(0);
        let (checked, saved) = crate::update::tests::updated_like_new("update-fastmail", Provider::Fastmail, "pat@fastmail.example", connect, || {
            let (all, changes) = &mut *all.lock().unwrap();
            let mut place = |id: &str, places: Value| all.iter_mut().find(|m| m["id"] == id).unwrap()["mailboxIds"] = places;
            place("m2", json!({ "cu": true }));
            place("m3", json!({ "tr": true }));
            place("m5", json!({ "sp": true }));
            all.iter_mut().find(|m| m["id"] == "m1").unwrap()["keywords"] = json!({ "$seen": true });
            all.retain(|m| m["id"] != "m4");
            all.push(mail("n1", 0, stranger, json!({ "in": true })));
            all.push(mail("n2", 0, "c@stranger.example", json!({ "in": true })));
            all.push(mail("s2", 0, "pat@fastmail.example", json!({ "se": true })));
            all.push(mail("d1", 0, "pat@fastmail.example", json!({ "dr": true })));
            changes.extend(["m2", "m3", "m5", "m1"].map(|id| ("updated", id.to_string())));
            changes.push(("destroyed", "m4".into()));
            changes.extend(["n1", "n2", "s2", "d1", "vanished"].map(|id| ("created", id.to_string())));
            asked_from.set(log.lock().unwrap().len());
        });
        let mut new = checked.new;
        new.sort();
        assert_eq!((new, checked.cursor.as_deref()), (vec!["n1".to_string(), "n2".into()], Some("10")));
        assert!(saved.people.written_to.contains("to-s2@x.example") && !saved.people.written_to.contains("to-d1@x.example"));
        assert!(saved.messages.iter().find(|m| m.id == "n2").unwrap().body.is_some());
        // Until the whole check that follows, nothing is searched, and only new texts are read.
        let log = log.lock().unwrap();
        let calls: Vec<&Value> = log[asked_from.get()..].iter().flat_map(|r| r["methodCalls"].as_array().unwrap()).take_while(|c| c[0] != "Email/query").collect();
        let texts: Vec<&Value> = calls.iter().filter(|c| c[1]["fetchHTMLBodyValues"] == true).map(|c| &c[1]["ids"]).collect();
        assert!(texts.len() == 1 && texts[0].as_array().unwrap().iter().all(|id| id == "n1" || id == "n2"), "{texts:?}");
        assert!(log.iter().flat_map(|r| r["methodCalls"].as_array().unwrap()).all(|c| READ_METHODS.contains(&c[0].as_str().unwrap())));
    }

    #[test]
    fn a_state_that_fastmail_forgot_needs_a_whole_check() {
        let (url, _) = fake_fastmail_that(true, 200, json!(true), "fmu1-test", |request| match request["methodCalls"][0][0].as_str() {
            Some("Email/changes") => json!({ "methodResponses": [["error", { "type": "cannotCalculateChanges" }, "c"]] }),
            _ => respond(request),
        });
        let mut client = Client::connect_to(&url, "fmu1-test").unwrap();
        assert_eq!(client.changes(&mut Mailbox::default(), "1", 10, Reach::Near, &|_, _, _| {}).unwrap(), None);
    }
}
