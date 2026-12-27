//! The phone's copy of the mail, in the app's private storage: see S-6 in docs/closed.
//! What the person said about messages isn't here but in the core's `Store`, in the
//! same files as on the desktop.
//!
//! One connection writes and one reads, so that the screens never wait for a sync.
//! Each write stands by itself. What a sync remembers for the next time is written
//! last, so being cut off anywhere only means that some of it is done again.

use mail_tidy_core::inbox::Group;
use mail_tidy_core::phone::{File, Folder, Marks, Role};
use mail_tidy_core::problem::Problem;
use mail_tidy_core::{DateTime, Message, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row as SqlRow};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Raise this when the tables change. Older copies are deleted and read again from
/// the mail service, which has everything that is in here.
const VERSION: i64 = 1;

const TABLES: &str = "
CREATE TABLE messages (
    n INTEGER PRIMARY KEY, account TEXT NOT NULL, id TEXT NOT NULL, message TEXT NOT NULL, received_at INTEGER NOT NULL,
    unread INTEGER NOT NULL, starred INTEGER NOT NULL, answered INTEGER NOT NULL, deleted INTEGER NOT NULL,
    -- Where the person just sent it, until the mail service has done that.
    going TEXT,
    -- What the rules said: the group, and what is shown with it.
    grp INTEGER, shown TEXT, UNIQUE (account, id));
CREATE INDEX by_date ON messages (received_at);
CREATE TABLE places (account TEXT NOT NULL, folder TEXT NOT NULL, number INTEGER NOT NULL, id TEXT NOT NULL, PRIMARY KEY (account, folder, id)) WITHOUT ROWID;
CREATE INDEX places_by_id ON places (account, id);
CREATE INDEX places_by_number ON places (account, folder, number);
CREATE TABLE folders (account TEXT NOT NULL, id TEXT NOT NULL, parent TEXT, name TEXT NOT NULL, role TEXT NOT NULL, holds_all INTEGER NOT NULL, place INTEGER NOT NULL, PRIMARY KEY (account, id));
CREATE TABLE texts (account TEXT NOT NULL, id TEXT NOT NULL, html TEXT NOT NULL, plain TEXT NOT NULL, files TEXT NOT NULL, opened INTEGER NOT NULL, PRIMARY KEY (account, id));
CREATE TABLE people (account TEXT NOT NULL, address TEXT NOT NULL, contact INTEGER NOT NULL, PRIMARY KEY (account, address, contact)) WITHOUT ROWID;
CREATE TABLE state (account TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (account, name));
CREATE TABLE notices (account TEXT NOT NULL, text TEXT NOT NULL);
-- What the person asked for, in order. `state` is waiting, done or failed.
CREATE TABLE changes (n INTEGER PRIMARY KEY AUTOINCREMENT, account TEXT NOT NULL, id TEXT NOT NULL, what TEXT NOT NULL, state TEXT NOT NULL, result TEXT, made_at INTEGER NOT NULL);
CREATE VIRTUAL TABLE words USING fts5 (subject, sender, body, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER no_message AFTER DELETE ON messages BEGIN
    DELETE FROM words WHERE rowid = old.n;
    DELETE FROM texts WHERE account = old.account AND id = old.id;
    DELETE FROM places WHERE account = old.account AND id = old.id;
END;
";

/// Whose contacts the phone's own address book are.
pub const PHONE: &str = "phone";

pub struct Db {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
}

/// What the rules said about a message, as the screens need it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub reasons: Vec<String>,
    pub confirmed: bool,
    pub contact: bool,
    pub can_mark: bool,
    pub can_clear: bool,
    pub clears_sender: bool,
    pub cleared: bool,
    pub can_say_not_spam: bool,
    /// Hidden from its group until then, in seconds since 1970.
    pub later: Option<i64>,
    /// What an AI model wrote about it.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub cautions: Vec<String>,
    /// The model says that the person has to do something, and nothing speaks against it.
    #[serde(default)]
    pub needs_you: bool,
    /// What the sender of list mail writes about. The screens call it a topic.
    #[serde(default)]
    pub theme: Option<String>,
}

/// One message in a list.
#[derive(Clone, Debug)]
pub struct Listed {
    pub account: String,
    pub message: Message,
    pub marks: Marks,
    pub group: Option<u8>,
    pub shown: Shown,
    /// Its text was looked at by the rules.
    pub checked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub html: String,
    pub plain: String,
    pub files: Vec<File>,
}

pub struct Change {
    pub n: i64,
    pub account: String,
    pub id: String,
    pub what: String,
    pub state: String,
    pub result: Option<String>,
}

fn storage(e: rusqlite::Error) -> Problem {
    // Only the kind: the rest can quote what was being saved.
    let full = matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull));
    Problem::from(if full { "The phone's storage is full." } else { "The app couldn't use its saved mail. Close it and open it again." })
}
fn json<T: Serialize>(value: &T) -> Result<String, Problem> {
    serde_json::to_string(value).map_err(|e| Problem::from(e.to_string()))
}

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Inbox => "inbox",
        Role::Archive => "archive",
        Role::Sent => "sent",
        Role::Drafts => "drafts",
        Role::Trash => "trash",
        Role::Spam => "spam",
        Role::Other => "own",
    }
}
fn role(name: &str) -> Role {
    [Role::Inbox, Role::Archive, Role::Sent, Role::Drafts, Role::Trash, Role::Spam].into_iter().find(|r| role_name(*r) == name).unwrap_or(Role::Other)
}

/// Everything about a message that a list needs, in this order for `listed`.
const LISTED: &str = "SELECT m.account, m.message, m.unread, m.starred, m.answered, m.deleted, m.grp, m.shown, json_extract(m.message, '$.body') IS NOT NULL FROM messages m";
/// In the inbox, unless the person just moved it away.
const IN_INBOX: &str = "m.deleted = 0 AND CASE WHEN m.going IS NULL
    THEN EXISTS (SELECT 1 FROM places p JOIN folders f ON f.account = p.account AND f.id = p.folder WHERE p.account = m.account AND p.id = m.id AND f.role = 'inbox')
    ELSE m.going = (SELECT id FROM folders WHERE account = m.account AND role = 'inbox') END";

fn listed(row: &SqlRow) -> rusqlite::Result<Listed> {
    let (message, shown): (String, Option<String>) = (row.get(1)?, row.get(7)?);
    let marks = Marks { unread: row.get(2)?, starred: row.get(3)?, answered: row.get(4)?, deleted: row.get(5)? };
    let message: Message = serde_json::from_str(&message).unwrap_or_default();
    Ok(Listed {
        account: row.get(0)?,
        message: Message { unread: marks.unread, pinned: marks.starred, answered: marks.answered, ..message },
        marks,
        group: row.get(6)?,
        shown: shown.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        checked: row.get(8)?,
    })
}

impl Db {
    pub fn open(file: &Path) -> Result<Self, Problem> {
        let mut writer = Self::connect(file).map_err(storage)?;
        let version: i64 = writer.pragma_query_value(None, "user_version", |r| r.get(0)).map_err(storage)?;
        if version != VERSION {
            if version != 0 {
                drop(writer);
                for end in ["", "-wal", "-shm"] {
                    let mut name = file.as_os_str().to_owned();
                    name.push(end);
                    let _ = std::fs::remove_file(name);
                }
                writer = Self::connect(file).map_err(storage)?;
            }
            let made = writer.transaction().and_then(|t| {
                t.execute_batch(TABLES)?;
                t.pragma_update(None, "user_version", VERSION)?;
                t.commit()
            });
            made.map_err(storage)?;
        }
        Ok(Db { writer: Mutex::new(writer), reader: Mutex::new(Self::connect(file).map_err(storage)?) })
    }

    fn connect(file: &Path) -> rusqlite::Result<Connection> {
        let db = Connection::open(file)?;
        // With a write-ahead log, a crash loses the last writes at most, never the order.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        // Overwrites what is deleted, so that mail doesn't stay in the file.
        db.pragma_update(None, "secure_delete", "ON")?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.set_prepared_statement_cache_capacity(64);
        Ok(db)
    }

    fn write(&self) -> MutexGuard<'_, Connection> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn read(&self) -> MutexGuard<'_, Connection> {
        self.reader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, sql: &str, values: impl rusqlite::Params) -> Result<usize, Problem> {
        self.write().prepare_cached(sql).and_then(|mut s| s.execute(values)).map_err(storage)
    }
    fn all<T>(&self, sql: &str, values: impl rusqlite::Params, each: impl FnMut(&SqlRow) -> rusqlite::Result<T>) -> Result<Vec<T>, Problem> {
        self.read().prepare_cached(sql).and_then(|mut s| s.query_map(values, each)?.collect()).map_err(storage)
    }
    fn one<T>(&self, sql: &str, values: impl rusqlite::Params, each: impl FnOnce(&SqlRow) -> rusqlite::Result<T>) -> Result<Option<T>, Problem> {
        self.read().prepare_cached(sql).and_then(|mut s| s.query_row(values, each).optional()).map_err(storage)
    }

    // What is remembered

    pub fn state(&self, account: &str, name: &str) -> Result<Option<String>, Problem> {
        self.one("SELECT value FROM state WHERE account = ? AND name = ?", [account, name], |r| r.get(0))
    }
    pub fn set_state(&self, account: &str, name: &str, value: &str) -> Result<(), Problem> {
        self.run("INSERT OR REPLACE INTO state VALUES (?, ?, ?)", [account, name, value]).map(drop)
    }
    pub fn clear_state(&self, account: &str, name: &str) -> Result<(), Problem> {
        self.run("DELETE FROM state WHERE account = ? AND name = ?", [account, name]).map(drop)
    }

    pub fn notices(&self, account: &str) -> Result<Vec<String>, Problem> {
        self.all("SELECT DISTINCT text FROM notices WHERE account = ?", [account], |r| r.get(0))
    }
    pub fn clear_notices(&self, account: &str) -> Result<(), Problem> {
        self.run("DELETE FROM notices WHERE account = ?", [account]).map(drop)
    }
    pub fn notice(&self, account: &str, text: &str) -> Result<(), Problem> {
        self.run("INSERT INTO notices VALUES (?, ?)", [account, text]).map(drop)
    }

    /// Deletes everything from an account.
    pub fn forget(&self, account: &str) -> Result<(), Problem> {
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            for table in ["messages", "places", "folders", "texts", "people", "state", "notices", "changes"] {
                t.execute(&format!("DELETE FROM {table} WHERE account = ?"), [account])?;
            }
            t.commit()
        });
        work.map_err(storage)?;
        // The search keeps the words of deleted messages until it is written anew, and
        // the log keeps what was in the file before.
        let clean = db.execute("INSERT INTO words (words) VALUES ('optimize')", []).and_then(|_| db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())));
        clean.map_err(storage)
    }

    // Folders and people

    pub fn set_folders(&self, account: &str, folders: &[Folder]) -> Result<(), Problem> {
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            t.execute("DELETE FROM folders WHERE account = ?", [account])?;
            for (place, f) in folders.iter().enumerate() {
                t.execute("INSERT OR REPLACE INTO folders VALUES (?, ?, ?, ?, ?, ?, ?)", params![account, f.id, f.parent, f.name, role_name(f.role), f.holds_all, place as i64])?;
            }
            // A folder that was deleted takes its mail along.
            t.execute("DELETE FROM places WHERE account = ?1 AND folder NOT IN (SELECT id FROM folders WHERE account = ?1)", [account])?;
            Self::drop_homeless(&t, account)?;
            t.commit()
        });
        work.map_err(storage)
    }
    pub fn folders(&self, account: &str) -> Result<Vec<Folder>, Problem> {
        self.all("SELECT id, parent, name, role, holds_all FROM folders WHERE account = ? ORDER BY place", [account], |r| {
            Ok(Folder { id: r.get(0)?, parent: r.get(1)?, name: r.get(2)?, role: role(&r.get::<_, String>(3)?), holds_all: r.get(4)? })
        })
    }
    pub fn unread_by_folder(&self, account: &str) -> Result<HashMap<String, u32>, Problem> {
        let sql = "SELECT p.folder, count(*) FROM places p JOIN messages m ON m.account = p.account AND m.id = p.id WHERE p.account = ? AND m.unread = 1 AND m.going IS NULL GROUP BY p.folder";
        Ok(self.all(sql, [account], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
    }

    pub fn add_people(&self, account: &str, addresses: &[String], contact: bool) -> Result<(), Problem> {
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            for address in addresses {
                t.prepare_cached("INSERT OR IGNORE INTO people VALUES (?, ?, ?)")?.execute(params![account, address.trim().to_lowercase(), contact])?;
            }
            t.commit()
        });
        work.map_err(storage)
    }
    pub fn set_contacts(&self, account: &str, addresses: &[String]) -> Result<(), Problem> {
        self.run("DELETE FROM people WHERE account = ? AND contact = 1", [account])?;
        self.add_people(account, addresses, true)
    }
    /// Address, and whether it is a contact, from every account.
    pub fn people(&self) -> Result<Vec<(String, bool)>, Problem> {
        self.all("SELECT address, contact FROM people", [], |r| Ok((r.get(0)?, r.get(1)?)))
    }

    // Messages

    pub fn has(&self, account: &str, id: &str) -> Result<bool, Problem> {
        Ok(self.one("SELECT 1 FROM messages WHERE account = ? AND id = ?", [account, id], |_| Ok(()))?.is_some())
    }
    pub fn ids(&self, account: &str) -> Result<Vec<String>, Problem> {
        self.all("SELECT id FROM messages WHERE account = ?", [account], |r| r.get(0))
    }

    pub fn add(&self, account: &str, message: &Message, marks: Marks) -> Result<(), Problem> {
        let mut db = self.write();
        let text = json(message)?;
        let work = db.transaction().and_then(|t| {
            let new = t.prepare_cached("INSERT OR IGNORE INTO messages (account, id, message, received_at, unread, starred, answered, deleted) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?
                .execute(params![account, message.id, text, message.received_at.timestamp(), marks.unread, marks.starred, marks.answered, marks.deleted])?;
            if new > 0 {
                let sender = format!("{} {}", message.from_name, message.from_email);
                t.prepare_cached("INSERT INTO words (rowid, subject, sender, body) VALUES (last_insert_rowid(), ?, ?, ?)")?.execute([&message.subject, &sender, &message.preview])?;
            }
            t.commit()
        });
        work.map_err(storage)
    }

    pub fn put_in(&self, account: &str, id: &str, folder: &str, number: u32) -> Result<(), Problem> {
        self.run("INSERT OR REPLACE INTO places VALUES (?, ?, ?, ?)", params![account, folder, number, id]).map(drop)
    }
    pub fn set_places(&self, account: &str, id: &str, folders: &[String]) -> Result<(), Problem> {
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            t.execute("DELETE FROM places WHERE account = ? AND id = ?", [account, id])?;
            for folder in folders {
                t.execute("INSERT OR REPLACE INTO places VALUES (?, ?, 0, ?)", [account, folder, id])?;
            }
            t.commit()
        });
        work.map_err(storage)
    }
    pub fn numbers(&self, account: &str, folder: &str) -> Result<BTreeMap<u32, String>, Problem> {
        Ok(self.all("SELECT number, id FROM places WHERE account = ? AND folder = ?", [account, folder], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
    }
    /// Marks the person just set count for more than what the service says, until it has them.
    pub fn sync_marks(&self, account: &str, id: &str, marks: Marks) -> Result<(), Problem> {
        let sql = "UPDATE messages SET unread = ?3, starred = ?4, answered = ?5, deleted = ?6 WHERE account = ?1 AND id = ?2
            AND NOT EXISTS (SELECT 1 FROM changes c WHERE c.account = ?1 AND c.id = ?2 AND c.state = 'waiting')";
        self.run(sql, params![account, id, marks.unread, marks.starred, marks.answered, marks.deleted]).map(drop)
    }
    pub fn set_unread(&self, account: &str, id: &str, unread: bool) -> Result<(), Problem> {
        self.run("UPDATE messages SET unread = ?3 WHERE account = ?1 AND id = ?2", params![account, id, unread]).map(drop)
    }
    pub fn set_star(&self, account: &str, id: &str, on: bool) -> Result<(), Problem> {
        self.run("UPDATE messages SET starred = ?3 WHERE account = ?1 AND id = ?2", params![account, id, on]).map(drop)
    }
    pub fn set_going(&self, account: &str, id: &str, folder: Option<&str>) -> Result<(), Problem> {
        self.run("UPDATE messages SET going = ?3 WHERE account = ?1 AND id = ?2", params![account, id, folder]).map(drop)
    }

    fn drop_homeless(db: &Connection, account: &str) -> rusqlite::Result<()> {
        db.prepare_cached("DELETE FROM messages WHERE account = ?1 AND going IS NULL AND NOT EXISTS (SELECT 1 FROM places p WHERE p.account = ?1 AND p.id = messages.id)")?.execute([account]).map(drop)
    }
    pub fn take_out(&self, account: &str, folder: &str, number: u32) -> Result<(), Problem> {
        let db = self.write();
        let work = || {
            let id: Option<String> = db.prepare_cached("SELECT id FROM places WHERE account = ? AND folder = ? AND number = ?")?.query_row(params![account, folder, number], |r| r.get(0)).optional()?;
            let Some(id) = id else { return Ok(()) };
            db.prepare_cached("DELETE FROM places WHERE account = ? AND folder = ? AND number = ?")?.execute(params![account, folder, number])?;
            db.prepare_cached("DELETE FROM messages WHERE account = ?1 AND id = ?2 AND going IS NULL AND NOT EXISTS (SELECT 1 FROM places p WHERE p.account = ?1 AND p.id = ?2)")?.execute([account, &id]).map(drop)
        };
        work().map_err(storage)
    }
    pub fn remove(&self, account: &str, id: &str) -> Result<(), Problem> {
        self.run("DELETE FROM messages WHERE account = ? AND id = ?", [account, id]).map(drop)
    }
    pub fn forget_folder(&self, account: &str, folder: &str) -> Result<(), Problem> {
        let db = self.write();
        let work = db.execute("DELETE FROM places WHERE account = ? AND folder = ?", [account, folder]).and_then(|_| Self::drop_homeless(&db, account));
        work.map_err(storage)
    }

    /// After the service moved a message: where it is now, by folder and number.
    /// `twin` is the same message under its new id, if a sync has found it meanwhile.
    pub fn moved(&self, account: &str, id: &str, from: &[String], to: &[(String, u32)], twin: Option<&str>) -> Result<(), Problem> {
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            if let Some(twin) = twin.filter(|twin| *twin != id) {
                t.execute("DELETE FROM messages WHERE account = ? AND id = ?", [account, twin])?;
            }
            for folder in from {
                t.execute("DELETE FROM places WHERE account = ? AND folder = ? AND id = ?", [account, folder, id])?;
            }
            for (folder, number) in to {
                t.execute("INSERT OR REPLACE INTO places VALUES (?, ?, ?, ?)", params![account, folder, number, id])?;
            }
            t.execute("UPDATE messages SET going = NULL WHERE account = ? AND id = ?", [account, id])?;
            t.commit()
        });
        work.map_err(storage)
    }

    pub fn message(&self, account: &str, id: &str) -> Result<Option<Listed>, Problem> {
        self.one(&format!("{LISTED} WHERE m.account = ? AND m.id = ?"), [account, id], listed)
    }

    /// Everything the rules look at: all mail except what is only in Sent or Drafts.
    pub fn for_rules(&self, account: &str) -> Result<Vec<Message>, Problem> {
        let mut roles: HashMap<String, Vec<Role>> = HashMap::new();
        let places = "SELECT p.id, f.role FROM places p JOIN folders f ON f.account = p.account AND f.id = p.folder WHERE p.account = ?";
        for (id, name) in self.all(places, [account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            roles.entry(id).or_default().push(role(&name));
        }
        let all = self.all(&format!("{LISTED} WHERE m.account = ?"), [account], listed)?;
        Ok(all.into_iter().filter_map(|l| {
            let roles = roles.get(&l.message.id)?;
            let is = |role: Role| roles.contains(&role);
            if roles.iter().all(|r| matches!(r, Role::Sent | Role::Drafts)) {
                return None;
            }
            let trashed = is(Role::Trash) || l.marks.deleted;
            Some(Message { trashed, spam: is(Role::Spam) && !trashed, filed: is(Role::Other) && !trashed, ..l.message })
        }).collect())
    }

    pub fn inbox_ids(&self, account: &str) -> Result<Vec<String>, Problem> {
        self.all(&format!("SELECT m.id FROM messages m WHERE m.account = ? AND {IN_INBOX}"), [account], |r| r.get(0))
    }

    /// The group of every message that has one, and nothing for the others.
    pub fn set_groups(&self, account: &str, groups: &HashMap<String, (u8, Shown)>) -> Result<bool, Problem> {
        type Old = (Option<u8>, Option<String>);
        let old: Vec<(String, Old)> = self.all("SELECT id, grp, shown FROM messages WHERE account = ?", [account], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
        let mut db = self.write();
        let t = db.transaction().map_err(storage)?;
        let mut changed = false;
        for (id, old) in old {
            let new: Old = match groups.get(&id) {
                Some((group, shown)) => (Some(*group), Some(json(shown)?)),
                None => (None, None),
            };
            if new != old {
                changed = true;
                t.prepare_cached("UPDATE messages SET grp = ?3, shown = ?4 WHERE account = ?1 AND id = ?2").and_then(|mut s| s.execute(params![account, id, new.0, new.1])).map_err(storage)?;
            }
        }
        t.commit().map_err(storage)?;
        Ok(changed)
    }

    // Lists

    pub fn inbox(&self) -> Result<Vec<Listed>, Problem> {
        self.all(&format!("{LISTED} WHERE ({IN_INBOX}) OR (m.grp = ? AND m.going IS NULL) ORDER BY m.received_at DESC, m.n"), [Group::FoundInSpam as u8], listed)
    }
    pub fn folder(&self, account: &str, folder: &str, most: u32) -> Result<Vec<Listed>, Problem> {
        let sql = format!("{LISTED} WHERE m.account = ?1 AND CASE WHEN m.going IS NULL THEN EXISTS (SELECT 1 FROM places p WHERE p.account = ?1 AND p.folder = ?2 AND p.id = m.id) ELSE m.going = ?2 END ORDER BY m.received_at DESC, m.n LIMIT ?3");
        self.all(&sql, params![account, folder, most], listed)
    }

    /// Messages with all of these words, or words that start with them.
    pub fn search(&self, typed: &str, most: u32) -> Result<Vec<Listed>, Problem> {
        // Each word is quoted, so that none is taken for an operator.
        let words: Vec<String> = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!("{LISTED} WHERE m.n IN (SELECT rowid FROM words WHERE words MATCH ?1) AND m.deleted = 0
            AND NOT EXISTS (SELECT 1 FROM places p JOIN folders f ON f.account = p.account AND f.id = p.folder WHERE p.account = m.account AND p.id = m.id AND f.role IN ('trash', 'spam'))
            ORDER BY m.received_at DESC LIMIT ?2");
        self.all(&sql, params![words.join(" "), most], listed)
    }

    // Texts

    pub fn text(&self, account: &str, id: &str) -> Result<Option<Text>, Problem> {
        self.one("SELECT html, plain, files FROM texts WHERE account = ? AND id = ?", [account, id], |r| {
            Ok(Text { html: r.get(0)?, plain: r.get(1)?, files: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default() })
        })
    }

    /// Saves a message's text, what the rules found in it, and its words for the search.
    pub fn save_text(&self, account: &str, id: &str, text: &Text, message: &Message, words: &str) -> Result<(), Problem> {
        let (files, message_text) = (json(&text.files)?, json(message)?);
        let mut db = self.write();
        let work = db.transaction().and_then(|t| {
            let n: Option<i64> = t.query_row("SELECT n FROM messages WHERE account = ? AND id = ?", [account, id], |r| r.get(0)).optional()?;
            let Some(n) = n else { return Ok(()) };
            t.execute("INSERT INTO texts VALUES (?1, ?2, ?3, ?4, ?5, 0) ON CONFLICT DO UPDATE SET html = ?3, plain = ?4, files = ?5", [account, id, &text.html, &text.plain, &files])?;
            t.execute("UPDATE messages SET message = ? WHERE n = ?", params![message_text, n])?;
            t.execute("DELETE FROM words WHERE rowid = ?", [n])?;
            t.execute("INSERT INTO words (rowid, subject, sender, body) VALUES (?, ?, ?, ?)", params![n, message.subject, format!("{} {}", message.from_name, message.from_email), words])?;
            t.commit()
        });
        work.map_err(storage)
    }
    pub fn without_text(&self, account: &str, since: DateTime<Utc>) -> Result<Vec<String>, Problem> {
        let sql = format!("SELECT m.id FROM messages m WHERE m.account = ? AND m.received_at >= ? AND NOT EXISTS (SELECT 1 FROM texts t WHERE t.account = m.account AND t.id = m.id) AND {IN_INBOX} ORDER BY m.received_at DESC");
        self.all(&sql, params![account, since.timestamp()], |r| r.get(0))
    }
    pub fn note_opened(&self, account: &str, id: &str) -> Result<(), Problem> {
        self.run("UPDATE texts SET opened = 1 WHERE account = ? AND id = ?", [account, id]).map(drop)
    }
    /// Texts from before then, except of messages the person opened.
    pub fn forget_old_texts(&self, before: DateTime<Utc>) -> Result<(), Problem> {
        let sql = "DELETE FROM texts WHERE opened = 0 AND EXISTS (SELECT 1 FROM messages m WHERE m.account = texts.account AND m.id = texts.id AND m.received_at < ?)";
        self.run(sql, [before.timestamp()]).map(drop)
    }

    // What the person asked for

    pub fn add_change(&self, account: &str, id: &str, what: &str) -> Result<i64, Problem> {
        let db = self.write();
        let added = db.execute("INSERT INTO changes (account, id, what, state, made_at) VALUES (?, ?, ?, 'waiting', ?)", params![account, id, what, Utc::now().timestamp()]);
        added.map(|_| db.last_insert_rowid()).map_err(storage)
    }
    pub fn change(&self, n: i64) -> Result<Option<Change>, Problem> {
        self.one("SELECT n, account, id, what, state, result FROM changes WHERE n = ?", [n], change)
    }
    pub fn changes(&self, state: &str) -> Result<Vec<Change>, Problem> {
        self.all("SELECT n, account, id, what, state, result FROM changes WHERE state = ? ORDER BY n", [state], change)
    }
    pub fn finish_change(&self, n: i64, state: &str, result: Option<&str>) -> Result<(), Problem> {
        self.run("UPDATE changes SET state = ?2, result = ?3 WHERE n = ?1", params![n, state, result]).map(drop)
    }
    /// True if it was still waiting, and so never happens.
    pub fn cancel_change(&self, n: i64) -> Result<bool, Problem> {
        Ok(self.run("DELETE FROM changes WHERE n = ? AND state = 'waiting'", [n])? > 0)
    }
    pub fn drop_change(&self, n: i64) -> Result<(), Problem> {
        self.run("DELETE FROM changes WHERE n = ? AND state <> 'waiting'", [n]).map(drop)
    }
    /// Done ones are only kept for undoing them.
    pub fn forget_old_changes(&self, before: DateTime<Utc>) -> Result<(), Problem> {
        self.run("DELETE FROM changes WHERE state = 'done' AND made_at < ?", [before.timestamp()]).map(drop)
    }
}

fn change(r: &SqlRow) -> rusqlite::Result<Change> {
    Ok(Change { n: r.get(0)?, account: r.get(1)?, id: r.get(2)?, what: r.get(3)?, state: r.get(4)?, result: r.get(5)? })
}
