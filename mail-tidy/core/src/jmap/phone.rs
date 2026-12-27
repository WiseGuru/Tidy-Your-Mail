//! Keeps the phone's copy of a Fastmail mailbox up to date. Fastmail says what
//! changed since a state it gave out earlier, so after the first time little is asked.

use super::{message, texts, Change, Changer, Client, Value, MAX_CONTACTS};
use crate::phishing;
use crate::phone::{Changing, Content, File, Folder, Marks, Mirror, Reading, Role};
use crate::phone::{FIRST, KEEP, KEEP_SPAM, KEEP_TRASH, MAX_ATTACHMENT, MAX_FOUND, MAX_SENT, PAGE, PEOPLE_READ};
use crate::problem::{Kind, Problem};
use crate::qr::Allowance;
use crate::source::{Header, Source};
use crate::web::plain;
use crate::{clean_text, DateTime, Utc, MAX_NAME};
use chrono::Duration;
use serde_json::json;

/// Where the changes start that haven't been looked at.
const STATE: &str = "email";
/// Set once all the mail that is kept was read.
const WHOLE: &str = "whole";
const YES: &str = "yes";
const CONTACTS_AGE: i64 = 24;
const MAX_CHANGES: usize = 500;

pub(crate) struct Mail(Client);

struct Boxes(Vec<Folder>);

impl Boxes {
    fn with_role(&self, role: Role) -> Option<&str> {
        self.0.iter().find(|f| f.role == role).map(|f| f.id.as_str())
    }
}

fn places(v: &Value) -> Vec<String> {
    v["mailboxIds"].as_object().into_iter().flat_map(|all| all.keys().cloned()).collect()
}

impl Mail {
    pub(crate) fn connect(token: &str) -> Result<Self, Problem> {
        // The token is wrong, unless Fastmail wasn't reached at all.
        Client::connect(token).map(Mail).map_err(|why| {
            let kind = if why.contains("Couldn't reach") || why.contains("too long") || why.contains("Try again") { Kind::Offline } else { Kind::SignIn };
            Problem::new(kind, why)
        })
    }

    pub(crate) fn address(&self) -> &str {
        &self.0.username
    }

    fn one(&self, method: &str, mut arguments: Value) -> Result<Value, Problem> {
        arguments["accountId"] = json!(self.0.mail_account);
        Ok(self.0.call(json!([[method, arguments, "p"]]))?.swap_remove(0))
    }

    fn boxes(&self) -> Result<Boxes, Problem> {
        let answer = self.one("Mailbox/get", json!({ "ids": null, "properties": ["id", "name", "parentId", "role"] }))?;
        let all = answer["list"].as_array().into_iter().flatten().filter_map(|b| {
            let role = match b["role"].as_str() {
                Some("inbox") => Role::Inbox,
                Some("archive") => Role::Archive,
                Some("sent") => Role::Sent,
                Some("drafts") => Role::Drafts,
                Some("trash") => Role::Trash,
                Some("junk") => Role::Spam,
                _ => Role::Other,
            };
            Some(Folder {
                id: plain(b["id"].as_str()?)?.into(),
                parent: b["parentId"].as_str().and_then(plain).map(String::from),
                name: clean_text(b["name"].as_str()?, MAX_NAME),
                role,
                holds_all: false,
            })
        });
        Ok(Boxes(all.collect()))
    }

    /// The ids of the newest messages, from one place in the list on, and how many there are.
    fn ids(&self, filter: &Value, from: usize, most: usize) -> Result<(Vec<String>, usize), Problem> {
        let answer = self.one("Email/query", json!({
            "filter": filter, "sort": [{ "property": "receivedAt", "isAscending": false }], "position": from, "limit": most, "calculateTotal": true,
        }))?;
        let ids = answer["ids"].as_array().ok_or("Fastmail sent an answer this app couldn't read.")?;
        Ok((ids.iter().filter_map(|id| Some(plain(id.as_str()?)?.to_string())).collect(), answer["total"].as_u64().unwrap_or(0) as usize))
    }

    /// Reads these messages, except those the phone has.
    fn add(&self, ids: &[String], boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<usize, Problem> {
        let mut new = Vec::new();
        for id in ids {
            if !mirror.has(id)? {
                new.push(id);
            }
        }
        for some in new.chunks(self.0.page) {
            let answer = self.one("Email/get", json!({ "ids": some, "properties": [
                "id", "threadId", "from", "replyTo", "to", "cc", "bcc", "subject", "preview", "receivedAt", "keywords", "mailboxIds",
                "header:Authentication-Results:asRaw:all", "header:List-Unsubscribe:asRaw", "header:List-Id:asRaw"
            ] }))?;
            for v in answer["list"].as_array().into_iter().flatten() {
                let Some(m) = message(v).filter(|m| plain(&m.id).is_some()) else { continue };
                let (id, marks, places) = (m.id.clone(), Marks::of(&m), places(v));
                if boxes.with_role(Role::Sent).is_some_and(|sent| places.iter().any(|p| p == sent)) {
                    mirror.add_written_to(&recipients(v))?;
                }
                mirror.add(m, marks)?;
                mirror.set_places(&id, &places)?;
            }
            mirror.keep()?;
        }
        Ok(new.len())
    }

    /// Up to `most` of the newest messages that fit.
    fn newest(&self, filter: Value, most: usize, what: &str, boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        let mut from = 0;
        loop {
            let (ids, total) = self.ids(&filter, from, PAGE.min(most - from))?;
            self.add(&ids, boxes, mirror)?;
            from += ids.len();
            mirror.progress(what, from, total.min(most));
            if ids.is_empty() || from >= total || from >= most {
                return Ok(());
            }
        }
    }

    fn learn_people(&self, boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        mirror.add_written_to(&[self.0.username.to_lowercase()])?;
        match boxes.with_role(Role::Sent) {
            // Later ones come with the changes.
            Some(sent) if mirror.state(PEOPLE_READ)?.is_none() => {
                let (all, _) = self.0.fetch(
                    "Email", &self.0.mail_account,
                    json!({ "filter": { "inMailbox": sent }, "sort": [{ "property": "receivedAt", "isAscending": false }] }),
                    json!(["id", "to", "cc", "bcc"]), MAX_SENT, |done, of| mirror.progress("Learning who you write to", done, of),
                )?;
                mirror.add_written_to(&all.iter().flat_map(recipients).collect::<Vec<_>>())?;
            }
            Some(_) => {}
            None => mirror.notice("Couldn't find the Sent folder, so people you've written to may look like strangers.".into())?,
        }
        let read_at = mirror.state("contacts")?.and_then(|at| at.parse::<DateTime<Utc>>().ok());
        if let Some(account) = self.0.contacts_account.as_ref().filter(|_| read_at.is_none_or(|at| Utc::now() - at > Duration::hours(CONTACTS_AGE))) {
            match self.0.fetch("ContactCard", account, json!({}), json!(["id", "emails"]), MAX_CONTACTS, |_, _| {}) {
                Ok((cards, _)) => {
                    let emails = cards.iter().filter_map(|c| c["emails"].as_object()).flat_map(|all| all.values());
                    mirror.set_contacts(&emails.filter_map(|e| Some(e["address"].as_str()?.trim().to_lowercase())).collect::<Vec<_>>())?;
                    mirror.set_state("contacts", &Utc::now().to_rfc3339())?;
                }
                Err(why) => mirror.notice(format!("Your Fastmail contacts weren't read ({}).", why.text.trim_end_matches('.')))?,
            }
        }
        mirror.set_state(PEOPLE_READ, "yes")?;
        mirror.keep()
    }

    fn state(&self) -> Result<String, Problem> {
        let answer = self.one("Email/get", json!({ "ids": [], "properties": ["id"] }))?;
        Ok(answer["state"].as_str().ok_or("Fastmail sent an answer this app couldn't read.")?.into())
    }

    /// The first time, or after too long. If it is interrupted, it goes on with what is missing.
    fn read_all(&self, boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        if mirror.state(STATE)?.is_none() {
            // From before anything is read, so that nothing is missed in between.
            mirror.set_state(STATE, &self.state()?)?;
        }
        self.refresh(&mirror.ids()?, boxes, mirror)?;
        let inbox = json!({ "inMailbox": boxes.with_role(Role::Inbox).ok_or("Couldn't find the inbox.")? });
        self.newest(inbox.clone(), FIRST, "Reading your inbox", boxes, mirror)?;
        self.learn_people(boxes, mirror)?;
        let skip: Vec<&str> = [Role::Trash, Role::Spam, Role::Drafts, Role::Sent].into_iter().filter_map(|role| boxes.with_role(role)).collect();
        self.newest(json!({ "inMailboxOtherThan": skip }), KEEP, "Reading your mail", boxes, mirror)?;
        for (role, most, what) in [(Role::Trash, KEEP_TRASH, "Seeing what you usually delete"), (Role::Spam, KEEP_SPAM, "Looking for real mail in Spam")] {
            if let Some(id) = boxes.with_role(role) {
                self.newest(json!({ "inMailbox": id }), most, what, boxes, mirror)?;
            }
        }
        // To its end, so that no message in the inbox is left out.
        self.newest(inbox, usize::MAX, "Reading older mail", boxes, mirror)?;
        mirror.set_state(WHOLE, YES)?;
        mirror.keep()
    }

    /// False if Fastmail can't say what changed since then.
    fn read_changes(&self, boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<bool, Problem> {
        while let Some(since) = mirror.state(STATE)? {
            let answer = match self.one("Email/changes", json!({ "sinceState": since, "maxChanges": MAX_CHANGES })) {
                Err(why) if why.text.contains("cannotCalculateChanges") => return Ok(false),
                answer => answer?,
            };
            let ids = |what: &str| -> Vec<String> { answer[what].as_array().into_iter().flatten().filter_map(|id| Some(plain(id.as_str()?)?.to_string())).collect() };
            let (created, updated) = (ids("created"), ids("updated"));
            for id in ids("destroyed") {
                mirror.remove(&id)?;
            }
            self.refresh(&updated, boxes, mirror)?;
            self.add(&created, boxes, mirror)?;
            mirror.set_state(STATE, answer["newState"].as_str().ok_or("Fastmail sent an answer this app couldn't read.")?)?;
            mirror.keep()?;
            if answer["hasMoreChanges"] != true {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Marks and folders of messages that changed.
    fn refresh(&self, ids: &[String], boxes: &Boxes, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        for some in ids.chunks(self.0.page) {
            let answer = self.one("Email/get", json!({ "ids": some, "properties": ["id", "keywords", "mailboxIds"] }))?;
            let mut older = Vec::new();
            for v in answer["list"].as_array().into_iter().flatten() {
                let (Some(id), places) = (v["id"].as_str().and_then(plain), places(v)) else { continue };
                if mirror.has(id)? {
                    let has = |word: &str| v["keywords"][word] == true;
                    mirror.set_marks(id, Marks { unread: !has("$seen"), starred: has("$flagged"), answered: has("$answered"), deleted: false })?;
                    mirror.set_places(id, &places)?;
                } else if boxes.with_role(Role::Inbox).is_some_and(|inbox| places.iter().any(|p| p == inbox)) {
                    older.push(id.to_string());
                }
            }
            for id in answer["notFound"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                mirror.remove(id)?;
            }
            self.add(&older, boxes, mirror)?;
        }
        Ok(())
    }

    fn whole(&self, id: &str, properties: Value) -> Result<Option<Value>, Problem> {
        let Some(id) = plain(id) else { return Ok(None) };
        let mut answer = self.one("Email/get", json!({
            "ids": [id], "properties": properties, "bodyProperties": ["partId", "type", "name", "blobId", "size", "cid"],
            "fetchHTMLBodyValues": true, "maxBodyValueBytes": phishing::MAX_BODY_BYTES,
        }))?;
        Ok(answer["list"].as_array_mut().and_then(Vec::pop))
    }
}

fn recipients(v: &Value) -> Vec<String> {
    let all = ["to", "cc", "bcc"].into_iter().flat_map(|field| v[field].as_array().into_iter().flatten());
    all.filter_map(|a| Some(a["email"].as_str()?.trim().to_lowercase())).filter(|a| a.contains('@')).collect()
}

fn files(m: &Value) -> Vec<File> {
    let parts = [&m["attachments"], &m["htmlBody"]].into_iter().filter_map(Value::as_array).flatten();
    let text = |part: &Value, name: &str| part[name].as_str().unwrap_or("").to_string();
    let mut found: Vec<File> = Vec::new();
    for part in parts.filter(|p| !matches!(p["type"].as_str(), Some("text/html" | "text/plain")) || !p["name"].is_null()) {
        let file = File {
            part: text(part, "blobId"),
            name: clean_text(&text(part, "name"), MAX_NAME),
            kind: text(part, "type").to_lowercase(),
            size: part["size"].as_u64().unwrap_or(0),
            content_id: text(part, "cid"),
        };
        if plain(&file.part).is_some() && !found.iter().any(|f| f.part == file.part) {
            found.push(file);
        }
    }
    found
}

impl Reading for Mail {
    fn sync(&mut self, mirror: &mut dyn Mirror) -> Result<(), Problem> {
        let boxes = self.boxes()?;
        mirror.set_folders(&boxes.0)?;
        if mirror.state(WHOLE)?.as_deref() == Some(YES) {
            if self.read_changes(&boxes, mirror)? {
                return self.learn_people(&boxes, mirror);
            }
            // The last time was too long ago, so everything is compared.
            mirror.set_state(WHOLE, "no")?;
            mirror.set_state(STATE, &self.state()?)?;
            mirror.keep()?;
        }
        self.read_all(&boxes, mirror)
    }

    fn older(&mut self, folder: &str, mirror: &mut dyn Mirror) -> Result<bool, Problem> {
        let boxes = self.boxes()?;
        let Some(folder) = boxes.0.iter().find(|f| f.id == folder) else { return Ok(false) };
        let mut from = 0;
        loop {
            let (ids, total) = self.ids(&json!({ "inMailbox": folder.id }), from, PAGE)?;
            from += ids.len();
            if ids.is_empty() || self.add(&ids, &boxes, mirror)? > 0 || from >= total {
                return Ok(from < total);
            }
        }
    }

    fn read(&mut self, id: &str, look_for_codes: bool) -> Result<Option<Content>, Problem> {
        let Some(m) = self.whole(id, json!(["id", "htmlBody", "bodyValues", "attachments"]))? else { return Ok(None) };
        let (html, plain_text) = texts(&m);
        let files = files(&m);
        let mut body = phishing::read_body(&html, &plain_text, files.iter().map(|f| f.name.as_str()));
        if look_for_codes {
            body.qr_sites = Allowance::default().read(&super::pictures(&m), |p| self.0.picture(p)).sites;
        }
        Ok(Some(Content { html, plain: plain_text, files, body }))
    }

    fn headers(&mut self, id: &str) -> Result<Option<Vec<Header>>, Problem> {
        let Some(m) = self.whole(id, json!(["id", "headers"]))? else { return Ok(None) };
        let all = m["headers"].as_array().into_iter().flatten().filter_map(|h| Some((h["name"].as_str()?, h["value"].as_str()?)));
        Ok(Some(Source::new(all, "", "").headers))
    }

    fn file(&mut self, id: &str, part: &str) -> Result<Vec<u8>, Problem> {
        let gone = || Problem::new(Kind::Gone, "That attachment isn't in Fastmail any more.");
        let m = self.whole(id, json!(["id", "htmlBody", "attachments"]))?.ok_or_else(gone)?;
        let file = files(&m).into_iter().find(|f| f.part == part).ok_or_else(gone)?;
        let bytes = self.0.download(&file.part, MAX_ATTACHMENT).ok_or_else(|| Problem::new(Kind::Offline, "The attachment couldn't be downloaded. Try again."))?;
        if bytes.len() > MAX_ATTACHMENT { Err("That attachment is too large for this app.".into()) } else { Ok(bytes) }
    }

    fn search(&mut self, words: &str, mirror: &mut dyn Mirror) -> Result<Vec<String>, Problem> {
        let boxes = self.boxes()?;
        let skip: Vec<&str> = [Role::Trash, Role::Spam].into_iter().filter_map(|role| boxes.with_role(role)).collect();
        let (ids, _) = self.ids(&json!({ "text": words, "inMailboxOtherThan": skip }), 0, MAX_FOUND)?;
        self.add(&ids, &boxes, mirror)?;
        Ok(ids)
    }
}

impl Changing for Changer {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem> {
        self.change(Change::SetStar { message, on }).map(drop)
    }
    fn one_folder_only(&self) -> bool {
        false
    }
    fn make_archive(&mut self) -> Result<String, Problem> {
        Err("Couldn't find the Archive folder. Make one in Fastmail's settings, then try again.".into())
    }
}

#[cfg(test)]
mod tests;
