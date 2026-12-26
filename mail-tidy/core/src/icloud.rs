//! Reads mail from iCloud over IMAP, and the person's contacts over CardDAV.
//!
//! Apple has no sign-in that can only read, so this code is the only thing that
//! keeps mail as it is: `imap::Reader` and `carddav` can't ask for a change.
//! `Changer` can, and is only made once the person allowed it.
//!
//! iCloud says little about itself. What it was found to do is under FR-6 in
//! docs/ROADMAP.md, and `describe` shows whether it still does.

use crate::carddav;
use crate::imap::{self, Question, Reader, Trouble};
use crate::phishing;
use crate::qr::{Allowance, Picture, MAX_PICTURE_BYTES};
use crate::source::{unseen_text, visible_text, Source, Sources};
use crate::*;
use async_imap::imap_proto::{AttributeValue, BodyStructure, MailboxDatum, MessageSection, NameAttribute, Response, SectionPath};
use mail_parser::{Message as Parsed, MessageParser};
use sha2::{Digest, Sha256};

mod change;
pub use change::Changer;

const PORT: u16 = 993;
/// Everyone with iCloud Mail has an address at one of these, also with a domain of their own.
const DOMAINS: &[&str] = &["icloud.com", "me.com", "mac.com"];
const MAX_SENT: usize = 5_000;
const MAX_TRASH: usize = 5_000;
const MAX_SPAM: usize = 500;
/// Keeps each command short, and each answer small enough to show progress.
const PAGE: usize = 200;
/// Enough for the first lines when a message starts with plain text, as most do.
const START_BYTES: usize = 2 * 1024;
/// For messages that start with a long description of how they look.
const LONGER_START_BYTES: usize = 32 * 1024;
/// Text can take twice its size on the way.
const TEXT_BYTES: usize = 2 * phishing::MAX_BODY_BYTES;
const HEADER_BYTES: usize = 256 * 1024;
/// A message has one or two. The rest would only cost time.
const MAX_TEXTS: usize = 10;
const MAX_ATTACHMENTS: usize = 100;
/// How often a check goes on after the connection was cut.
const MAX_LOST: usize = 3;
/// For `describe`.
const SAMPLE: usize = 50;

/// Where to reach iCloud. Tests put stand-ins here.
#[derive(Clone)]
struct Servers {
    mail: String,
    port: u16,
    contacts: String,
}

pub struct Client {
    servers: Servers,
    pub address: String,
    /// The name that worked: the address, or the part before the @.
    user: String,
    password: String,
    reader: Reader,
    /// The folder that is open now.
    open: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Inbox,
    Archive,
    Sent,
    Drafts,
    Trash,
    Spam,
    /// One of the person's own.
    Other,
}

#[derive(Clone, Debug)]
struct Folder {
    /// As iCloud sends it. `imap::readable` makes it fit to show.
    name: String,
    role: Role,
    /// What stands between a folder's name and that of one inside it.
    divider: Option<String>,
    /// False for one that only holds other folders.
    opens: bool,
}

/// A message as the first pass over its folder shows it.
#[derive(Clone, Debug)]
struct Entry {
    /// Which of the folders it is in.
    folder: usize,
    /// Tells whether the folder still numbers its messages the same way.
    validity: u32,
    uid: u32,
    received_at: DateTime<Utc>,
    unread: bool,
    pinned: bool,
    answered: bool,
    /// Marked for deletion, though it is still in its folder.
    deleted: bool,
}

/// What a message holds, before the rules reduce it to a `Body`.
#[derive(Default)]
struct Contents {
    html: String,
    plain: String,
    attachments: Vec<String>,
    pictures: Vec<Picture>,
}

/// One part of a message, as its structure lists it.
#[derive(Clone, Debug)]
struct Part {
    number: String,
    kind: String,
    attached: bool,
    size: u64,
}

fn explain(trouble: Trouble) -> String {
    match trouble {
        Trouble::SignIn => "iCloud didn't accept the address or the password. Use an app-specific password, not the one for your Apple Account. If you changed your Apple Account password, make a new one. If this address is an extra one, an alias, type your main iCloud address.",
        Trouble::Refused => "iCloud didn't answer a request to read mail. Try again in a few minutes.",
        Trouble::Lost => "Couldn't reach iCloud, or it took too long to answer. Check the internet connection, then try again.",
        Trouble::Unreadable => "iCloud sent an answer this app couldn't read.",
        #[cfg(target_os = "android")]
        Trouble::Unsupported => "This version can't connect to iCloud Mail on a phone.",
    }
    .into()
}

/// The address if it is one of iCloud's own.
fn icloud_address(typed: &str) -> Result<String, String> {
    let address = clean_address(typed);
    let ours = address.rsplit_once('@').is_some_and(|(_, domain)| DOMAINS.contains(&domain));
    if ours { Ok(address) } else { Err("Type your iCloud Mail address. It ends in icloud.com, me.com or mac.com.".into()) }
}

impl Client {
    pub fn connect(address: &str, password: &str) -> Result<Self, String> {
        Self::connect_to(Servers { mail: "imap.mail.me.com".into(), port: PORT, contacts: carddav::ICLOUD.into() }, address, password)
    }

    fn connect_to(servers: Servers, address: &str, password: &str) -> Result<Self, String> {
        let address = icloud_address(address)?;
        let password = password.trim().to_string();
        if password.is_empty() || !password.chars().all(|c| c.is_ascii_graphic()) {
            return Err("That doesn't look like an app-specific password. Copy it again from your Apple Account.".into());
        }
        let sign_in = |user: &str| Reader::connect(&servers.mail, servers.port, user, &password).map(|reader| (user.to_string(), reader));
        // Apple says that most accounts use only the name, and some the whole address.
        let name = address.split('@').next().unwrap_or_default();
        let (user, reader) = match sign_in(&address) {
            Err(Trouble::SignIn) => sign_in(name),
            done => done,
        }
        .map_err(explain)?;
        Ok(Client { servers, address, user, password, reader, open: None })
    }

    fn reconnect(&mut self) -> Result<(), Trouble> {
        self.open = None;
        self.reader = Reader::connect(&self.servers.mail, self.servers.port, &self.user, &self.password)?;
        Ok(())
    }

    /// Every folder that can be opened.
    fn folders(&mut self) -> Result<Vec<Folder>, Trouble> {
        let mut all = every_folder(&mut self.reader)?;
        all.retain(|f| f.opens);
        Ok(all)
    }

    /// The newest messages of a folder and how many it has. Numbers grow as mail
    /// comes in, but a message that was moved here is new only to the folder.
    fn list(&mut self, folders: &[Folder], folder: usize) -> Result<Vec<Entry>, Trouble> {
        let name = &folders[folder].name;
        self.open = None;
        let (validity, count) = self.reader.open(name)?;
        self.open = Some(name.clone());
        let mut entries = Vec::new();
        if count > 0 {
            self.reader.ask(Question::Everything, |part| entries.extend(entry(part, folder, validity)))?;
        }
        entries.sort_by_key(|e| std::cmp::Reverse((e.received_at, e.uid)));
        Ok(entries)
    }

    /// Opens the folder unless it is open already.
    fn go_to(&mut self, folder: &str) -> Result<(), Trouble> {
        if self.open.as_deref() != Some(folder) {
            self.open = None;
            self.reader.open(folder)?;
            self.open = Some(folder.into());
        }
        Ok(())
    }

    /// Reads up to `limit` of the newest messages. `progress` gets
    /// (what's happening, done, out of). `others` are people known from elsewhere:
    /// her marks and her other accounts. They help choose which texts to read, and
    /// aren't added to the result.
    pub fn scan(&mut self, limit: usize, others: &People, progress: impl Fn(&str, usize, usize)) -> Result<Mailbox, String> {
        progress("Finding your folders", 0, 0);
        let folders = self.folders().map_err(explain)?;
        let with = |role| folders.iter().position(|f| f.role == role);
        let mut notices = Vec::new();

        // People first. If Sent can't be read, stop: suggesting deletions
        // without knowing who she writes to would be unsafe.
        let sent = with(Role::Sent).ok_or("Couldn't find the Sent folder, which is needed to protect people she writes to. If this address is new, open iCloud Mail once at icloud.com, then try again.")?;
        let people = self.people(&folders, sent, &mut notices, &progress)?;
        for (role, what) in [(Role::Trash, "Deleted Messages folder, so the app can't tell what you usually delete"), (Role::Spam, "Junk folder, so real mail there isn't looked for")] {
            if with(role).is_none() {
                notices.push(format!("iCloud showed no {what}."));
            }
        }

        let (mut trash, mut spam, mut kept, mut closed) = (Vec::new(), Vec::new(), Vec::new(), 0);
        for (i, folder) in folders.iter().enumerate() {
            let into = match folder.role {
                Role::Sent | Role::Drafts => continue,
                Role::Trash => &mut trash,
                Role::Spam => &mut spam,
                Role::Inbox | Role::Archive | Role::Other => &mut kept,
            };
            progress("Looking through your folders", i, folders.len());
            match self.list(&folders, i) {
                Ok(entries) => into.extend(entries),
                // Otherwise it would look as if there were no mail at all.
                Err(Trouble::Refused) if folder.role != Role::Inbox => closed += 1,
                Err(why) => return Err(explain(why)),
            }
        }
        if closed > 0 {
            notices.push(format!("iCloud didn't let the app read {closed} of your folders."));
        }
        if spam.len() > MAX_SPAM {
            notices.push(format!("Only the newest {MAX_SPAM} of {} messages in Junk were checked.", spam.len()));
        }
        let total = kept.len();
        if total > limit {
            notices.push(format!("Only the newest {limit} of {total} messages were read."));
        }
        kept.sort_by_key(|e| std::cmp::Reverse(e.received_at));
        for (entries, most) in [(&mut trash, MAX_TRASH), (&mut spam, MAX_SPAM), (&mut kept, limit)] {
            entries.truncate(most);
        }

        let all: Vec<Entry> = [trash, spam, kept].concat();
        let mut messages = self.summaries(&folders, &all, &progress)?;
        let missing = all.len() - messages.len();
        if missing > 0 {
            notices.push(format!("iCloud didn't send {missing} of your messages, so they weren't checked."));
        }

        let others_too = &people.with(others);
        let (ids, more) = phishing::to_read(&messages, others_too, Utc::now());
        if !ids.is_empty() {
            let bodies = self.bodies(&folders, &ids, &phishing::from_strangers(&messages, others_too), &progress);
            phishing::add_bodies(&mut messages, ids.len(), more, bodies, &mut notices);
        }
        Ok(Mailbox { provider: Provider::ICloud, account: self.address.clone(), web_account: self.address.clone(), messages, people, total, notices })
    }

    fn people(&mut self, folders: &[Folder], sent: usize, notices: &mut Vec<String>, progress: &impl Fn(&str, usize, usize)) -> Result<People, String> {
        let mut people = People::default();
        people.written_to.insert(self.address.clone());
        people.own.insert(self.address.clone());
        let mut entries = self.list(folders, sent).map_err(explain)?;
        if entries.len() > MAX_SENT {
            entries.truncate(MAX_SENT);
            notices.push(format!("Only the newest {MAX_SENT} sent messages were checked, so someone you wrote to long ago may not be recognized."));
        }
        let uids: Vec<u32> = entries.iter().map(|e| e.uid).collect();
        let mut missing = 0;
        for (i, some) in uids.chunks(PAGE).enumerate() {
            progress("Learning who you write to", i * PAGE, uids.len());
            let mut answered = 0;
            let ask = self.reader.ask(Question::Recipients(some), |part| {
                let Some(header) = data(part, is_header) else { return };
                answered += 1;
                people.written_to.extend(recipients(header));
            });
            ask.map_err(explain)?;
            missing += some.len() - answered.min(some.len());
        }
        if missing > 0 {
            notices.push(format!("iCloud didn't send {missing} of your sent messages, so someone you wrote to may not be recognized."));
        }
        let contacts = carddav::http().and_then(|http| {
            let client = carddav::Client { http, user: &self.address, password: &self.password };
            client.addresses(&self.servers.contacts, |done, of| progress("Reading your contacts", done, of))
        });
        match contacts {
            Ok(found) => people.contacts = found,
            Err(why) => notices.push(format!("Contacts weren't checked ({why}). Only people you've written to are protected.")),
        }
        Ok(people)
    }

    /// The messages that iCloud answered for, in the order of `all`.
    fn summaries(&mut self, folders: &[Folder], all: &[Entry], progress: &impl Fn(&str, usize, usize)) -> Result<Vec<Message>, String> {
        let mut found: HashMap<(usize, u32), Message> = HashMap::new();
        let mut done = 0;
        for (i, folder) in folders.iter().enumerate() {
            let entries: HashMap<u32, &Entry> = all.iter().filter(|e| e.folder == i).map(|e| (e.uid, e)).collect();
            let uids: Vec<u32> = all.iter().filter(|e| e.folder == i).map(|e| e.uid).collect();
            for some in uids.chunks(PAGE) {
                progress("Reading your mail", done, all.len());
                done += some.len();
                self.go_to(&folder.name).map_err(explain)?;
                let mut unclear = Vec::new();
                for (most, last) in [(START_BYTES, false), (LONGER_START_BYTES, true)] {
                    let wanted = if last { std::mem::take(&mut unclear) } else { some.to_vec() };
                    if wanted.is_empty() {
                        continue;
                    }
                    let ask = self.reader.ask(Question::Summaries(&wanted, most), |part| {
                        let Some(entry) = uid(part).and_then(|uid| entries.get(&uid)) else { return };
                        let (Some(header), start) = (data(part, is_header), data(part, is_text)) else { return };
                        let Some((message, has_words)) = message(folder, entry, header, start.unwrap_or_default()) else { return };
                        if !has_words && start.is_some_and(|s| s.len() >= most) {
                            unclear.push(entry.uid);
                        }
                        found.insert((i, entry.uid), message);
                    });
                    ask.map_err(explain)?;
                }
            }
        }
        Ok(all.iter().filter_map(|e| found.remove(&(e.folder, e.uid))).collect())
    }

    /// Reads the text and attachment names of these messages, and any QR codes in
    /// the pictures of those from strangers. Keeps only what `Body` holds. One
    /// message that can't be read doesn't stop the others, or its sender could
    /// keep them all from being checked. `add_bodies` says how many are missing.
    fn bodies(&mut self, folders: &[Folder], ids: &[String], strangers: &HashSet<String>, progress: &impl Fn(&str, usize, usize)) -> phishing::Bodies {
        let mut found = HashMap::new();
        let mut allowance = Allowance::default();
        let mut lost = 0;
        for (i, id) in ids.iter().enumerate() {
            progress("Checking for scams", i, ids.len());
            let Some((folder, _, uid)) = place(folders, id) else { continue };
            let read = self.go_to(&folder.name).and_then(|()| self.contents(uid));
            match read {
                Ok(Some(contents)) => {
                    let mut body = phishing::read_body(&contents.html, &contents.plain, contents.attachments.iter().map(String::as_str));
                    if strangers.contains(id) {
                        body.qr_sites = allowance.read(&contents.pictures, |p| self.picture(uid, p)).sites;
                    }
                    found.insert(id.clone(), body);
                }
                Ok(None) | Err(Trouble::Refused) => {}
                Err(why) => {
                    lost += usize::from(why == Trouble::Lost);
                    if lost > MAX_LOST || self.reconnect().is_err() {
                        break;
                    }
                }
            }
        }
        phishing::Bodies { downloaded: found.len(), found, pictures: allowance.count }
    }

    /// The text and the names of the attachments of a message in the open folder.
    /// None if it is gone. No attachment is downloaded.
    fn contents(&mut self, uid: u32) -> Result<Option<Contents>, Trouble> {
        let mut parts = None;
        self.reader.ask(Question::Structure(uid), |answer| {
            let Response::Fetch(_, values) = answer else { return };
            let structure = values.iter().find_map(|v| if let AttributeValue::BodyStructure(s) = v { Some(s) } else { None });
            parts = structure.map(|s| {
                let mut found = Vec::new();
                list_parts(s, "", &mut found);
                found
            });
        })?;
        let Some(parts) = parts else { return Ok(None) };
        let is_text = |p: &&Part| !p.attached && matches!(p.kind.as_str(), "text/html" | "text/plain");
        let (texts, others): (Vec<&Part>, Vec<&Part>) = parts.iter().partition(is_text);
        let (texts, others) = (&texts[..texts.len().min(MAX_TEXTS)], &others[..others.len().min(MAX_ATTACHMENTS)]);
        let headers = self.part_headers(uid, &texts.iter().chain(others).map(|p| p.number.clone()).collect::<Vec<_>>())?;

        let mut contents = Contents::default();
        for part in texts {
            let so_far = if part.kind == "text/html" { &mut contents.html } else { &mut contents.plain };
            if so_far.len() >= phishing::MAX_BODY_BYTES {
                continue;
            }
            let (Some(header), Some(encoded)) = (headers.get(&part.number), self.download(uid, &part.number, TEXT_BYTES)?) else { continue };
            let raw = [header.as_slice(), &encoded].concat();
            so_far.push_str(&parse(&raw).and_then(|p| p.root_part().text().map(String::from)).unwrap_or_default());
            so_far.push('\n');
        }
        for part in others {
            let name = headers.get(&part.number).and_then(|h| parse(h)?.root_part().attachment_name().map(String::from)).unwrap_or_default();
            contents.pictures.extend(Picture::new(&part.kind, &name, &part.number, part.size));
            if !name.is_empty() {
                contents.attachments.push(name);
            }
        }
        Ok(Some(contents))
    }

    /// The headers of some parts, by number. They name a part and say how it is encoded.
    fn part_headers(&mut self, uid: u32, numbers: &[String]) -> Result<HashMap<String, Vec<u8>>, Trouble> {
        let mut found = HashMap::new();
        if !numbers.is_empty() {
            self.reader.ask(Question::PartHeaders(uid, numbers), |answer| {
                let Response::Fetch(_, values) = answer else { return };
                for value in values {
                    if let AttributeValue::BodySection { section: Some(SectionPath::Part(path, Some(MessageSection::Mime))), data: Some(data), .. } = value {
                        found.insert(numbered(path), data.to_vec());
                    }
                }
            })?;
        }
        // The only part of a message without others has no headers of its own, so
        // services differ in what they send. The message's say the same.
        if let [only] = numbers {
            if only == "1" && found.get(only).is_none_or(|h| h.trim_ascii().is_empty()) {
                found.extend(self.header(uid)?.map(|h| (only.clone(), h)));
            }
        }
        Ok(found)
    }

    /// The whole header of a message in the open folder.
    fn header(&mut self, uid: u32) -> Result<Option<Vec<u8>>, Trouble> {
        self.section(Question::Header(uid, HEADER_BYTES), is_header)
    }

    /// The first `most` bytes of a part, as it was sent.
    fn download(&mut self, uid: u32, number: &str, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
        self.section(Question::Part(uid, number, most), |s| matches!(s, SectionPath::Part(_, None)))
    }

    fn section(&mut self, question: Question, wanted: impl Fn(&SectionPath) -> bool) -> Result<Option<Vec<u8>>, Trouble> {
        let mut found = None;
        self.reader.ask(question, |answer| found = found.take().or_else(|| data(answer, &wanted).map(<[u8]>::to_vec)))?;
        Ok(found)
    }

    fn picture(&mut self, uid: u32, picture: &Picture) -> Option<Vec<u8>> {
        let mut raw = self.part_headers(uid, std::slice::from_ref(&picture.id)).ok()?.remove(&picture.id)?;
        // Base64 takes a third more, and has line breaks.
        raw.extend(self.download(uid, &picture.id, MAX_PICTURE_BYTES * 3 / 2).ok()??);
        Some(parse(&raw)?.root_part().decoded().into_owned())
    }

    /// What iCloud does that this code relies on, without anything about the
    /// person or their mail. For the live check.
    pub fn describe(&mut self) -> Result<Vec<String>, String> {
        let abilities = self.reader.abilities().map_err(explain)?;
        let folders = self.folders().map_err(explain)?;
        let roles: Vec<_> = folders.iter().filter(|f| f.role != Role::Other).map(|f| format!("{:?}", f.role)).collect();
        let mut lines = vec![
            format!("Signed in with:       {}", if self.user == self.address { "the whole address" } else { "the part before the @" }),
            format!("Abilities:            {}", abilities.join(", ")),
            format!("Can file mail:        {}", if imap::Changer::is_possible(&abilities) { "yes" } else { "no" }),
            format!("Folders:              {}, and {} others", roles.join(", "), folders.len() - roles.len()),
        ];
        let Some(inbox) = folders.iter().position(|f| f.role == Role::Inbox) else { return Ok(lines) };
        let newest: Vec<u32> = self.list(&folders, inbox).map_err(explain)?.iter().take(SAMPLE).map(|e| e.uid).collect();
        if newest.is_empty() {
            return Ok(lines);
        }
        let mut orders: std::collections::BTreeMap<String, usize> = Default::default();
        self.reader.ask(Question::Summaries(&newest, 1), |part| {
            let names = data(part, is_header).and_then(parse).map(|m| check_order(&checks(&m)));
            *orders.entry(names.unwrap_or_else(|| "no headers".into())).or_default() += 1;
        }).map_err(explain)?;
        lines.push(format!("Order of the sender checks in the newest {} messages:", newest.len()));
        lines.extend(orders.into_iter().map(|(order, count)| format!("  {count:>4}  {order}")));
        Ok(lines)
    }
}

impl Sources for Client {
    fn source(&mut self, id: &str) -> Result<Option<Source>, String> {
        // Between messages a model may take minutes, long enough for iCloud to hang up.
        match self.read_source(id) {
            Err(Trouble::Lost | Trouble::Unreadable) => self.reconnect().and_then(|()| self.read_source(id)),
            done => done,
        }
        .map_err(explain)
    }
}

impl Client {
    fn read_source(&mut self, id: &str) -> Result<Option<Source>, Trouble> {
        let folders = self.folders()?;
        let Some((folder, validity, uid)) = place(&folders, id) else { return Ok(None) };
        self.open = None;
        if self.reader.open(&folder.name)?.0 != validity {
            return Ok(None);
        }
        self.open = Some(folder.name.clone());
        let (Some(header), Some(contents)) = (self.header(uid)?, self.contents(uid)?) else { return Ok(None) };
        let Some(parsed) = parse(&header) else { return Ok(None) };
        let headers: Vec<_> = parsed.root_part().headers().iter().map(|h| (h.raw_name().to_string(), String::from_utf8_lossy(h.raw_value()).into_owned())).collect();
        let source = Source::new(headers.iter().map(|(name, value)| (name.as_str(), value.as_str())), &contents.html, &contents.plain);
        Ok(Some(source.with_attachments(contents.attachments.iter().map(String::as_str))))
    }
}

fn every_folder(reader: &mut Reader) -> Result<Vec<Folder>, Trouble> {
    let mut found = Vec::new();
    reader.ask(Question::Folders, |part| {
        if let Response::MailboxData(MailboxDatum::List(list)) = part {
            // The library leaves these as they were sent.
            let plain = |sent: &str| sent.replace("\\\"", "\"").replace(r"\\", r"\");
            let name = plain(&list.name);
            found.push(Folder {
                role: role(&name, &list.name_attributes),
                name,
                divider: list.delimiter.as_deref().map(plain).filter(|d| !d.is_empty()),
                opens: !list.name_attributes.contains(&NameAttribute::NoSelect),
            });
        }
    })?;
    Ok(found)
}

fn parse(raw: &[u8]) -> Option<Parsed<'_>> {
    MessageParser::new().parse(raw)
}

/// iCloud doesn't mark which folder is which, so the names it gives them count
/// too. A folder of the person's own inside another one never has these names.
fn role(name: &str, marks: &[NameAttribute]) -> Role {
    let marked = marks.iter().find_map(|mark| match mark {
        NameAttribute::Archive => Some(Role::Archive),
        NameAttribute::Sent => Some(Role::Sent),
        NameAttribute::Drafts => Some(Role::Drafts),
        NameAttribute::Trash => Some(Role::Trash),
        NameAttribute::Junk => Some(Role::Spam),
        _ => None,
    });
    marked.unwrap_or(match name {
        "INBOX" => Role::Inbox,
        "Archive" => Role::Archive,
        "Sent Messages" => Role::Sent,
        "Drafts" => Role::Drafts,
        "Deleted Messages" => Role::Trash,
        "Junk" => Role::Spam,
        _ => Role::Other,
    })
}

fn entry(part: &Response, folder: usize, validity: u32) -> Option<Entry> {
    let Response::Fetch(_, values) = part else { return None };
    let (mut date, mut flags) = (None, None);
    for value in values {
        match value {
            AttributeValue::InternalDate(text) => date = DateTime::parse_from_str(text.trim(), "%d-%b-%Y %H:%M:%S %z").ok(),
            AttributeValue::Flags(all) => flags = Some(all),
            _ => {}
        }
    }
    let flags = flags?;
    let has = |flag: &str| flags.iter().any(|f| f.eq_ignore_ascii_case(flag));
    Some(Entry {
        folder,
        validity,
        uid: uid(part)?,
        received_at: date?.to_utc(),
        unread: !has("\\Seen"),
        pinned: has("\\Flagged"),
        answered: has("\\Answered"),
        deleted: has("\\Deleted"),
    })
}

fn uid(part: &Response) -> Option<u32> {
    let Response::Fetch(_, values) = part else { return None };
    values.iter().find_map(|v| if let AttributeValue::Uid(uid) = v { Some(*uid) } else { None })
}

/// The first section of the kind that is wanted.
fn data<'a>(part: &'a Response, wanted: impl Fn(&SectionPath) -> bool) -> Option<&'a [u8]> {
    let Response::Fetch(_, values) = part else { return None };
    values.iter().find_map(|v| match v {
        AttributeValue::BodySection { section: Some(section), data, .. } if wanted(section) => data.as_deref(),
        _ => None,
    })
}
fn is_header(section: &SectionPath) -> bool {
    *section == SectionPath::Full(MessageSection::Header)
}
fn is_text(section: &SectionPath) -> bool {
    *section == SectionPath::Full(MessageSection::Text)
}

fn recipients(header: &[u8]) -> Vec<String> {
    let Some(parsed) = parse(header) else { return Vec::new() };
    let lists = parsed.root_part().headers();
    let all = lists.iter().filter_map(|h| h.value().as_address()).flat_map(|list| list.mailboxes().filter_map(|m| m.address().map(|a| a.trim().to_lowercase())).collect::<Vec<_>>());
    all.filter(|a| a.contains('@')).collect()
}

/// The headers that `phishing::read_icloud_auth` goes by, from the top.
fn checks<'a>(parsed: &'a Parsed) -> Vec<(&'a str, String)> {
    let wanted = |name: &str| ["Authentication-Results", "Received"].iter().any(|w| w.eq_ignore_ascii_case(name));
    parsed.root_part().headers().iter().filter(|h| wanted(h.raw_name())).map(|h| (h.raw_name(), String::from_utf8_lossy(h.raw_value()).into_owned())).collect()
}

/// Who added each header, from the top, with nothing that a sender wrote.
fn check_order(checks: &[(&str, String)]) -> String {
    let mut names: Vec<&str> = checks
        .iter()
        .map(|(header, value)| {
            let service = value.split(';').next().unwrap_or("").trim();
            match phishing::ICLOUD_CHECKS.iter().find(|check| **check == service) {
                _ if header.eq_ignore_ascii_case("Received") => "Received",
                Some(check) => check.trim_end_matches(".icloud.com"),
                None => "another service",
            }
        })
        .collect();
    names.dedup();
    if names.is_empty() { "none".into() } else { names.join(", ") }
}

/// The message, and whether the start of its text had any words to show.
fn message(folder: &Folder, entry: &Entry, header: &[u8], start: &[u8]) -> Option<(Message, bool)> {
    let raw = [header, start].concat();
    let parsed = parse(&raw)?;
    let root = parsed.root();
    let from = root.from().and_then(|list| list.first());
    let name = from.and_then(|f| f.name()).unwrap_or("");
    let from_email = from.and_then(|f| f.address()).unwrap_or("").trim().to_lowercase();
    let subject = root.subject().unwrap_or("");
    let first = root.text_body().next();
    let is_html = first.is_some_and(|part| part.is_content_type("text", "html"));
    let text = first.and_then(|part| part.text()).unwrap_or_default();
    // Advertisers often hide the padding from people too.
    let (preview, hidden) = if is_html { (visible_text(&text), unseen_text(&text)) } else { (text.into_owned(), String::new()) };
    let has = |header: &str| root.root_part().headers().iter().any(|h| h.raw_name().eq_ignore_ascii_case(header));
    let can_unsubscribe = has("List-Unsubscribe");
    let message = Message {
        id: id(&folder.name, entry.validity, entry.uid),
        from_name: clean_text(name, MAX_NAME),
        subject: clean_text(subject, MAX_SUBJECT),
        preview: clean_text(&preview, MAX_PREVIEW),
        received_at: entry.received_at,
        unread: entry.unread,
        pinned: entry.pinned,
        answered: entry.answered,
        trashed: folder.role == Role::Trash || entry.deleted,
        spam: folder.role == Role::Spam && !entry.deleted,
        filed: folder.role == Role::Other && !entry.deleted,
        padded: has_padding(&preview) || has_padding(&hidden),
        bulk: can_unsubscribe || has("List-Id"),
        can_unsubscribe,
        auth: phishing::read_icloud_auth(checks(&parsed).iter().map(|(name, value)| (*name, value.as_str())), &from_email),
        reply_to: clean_address(root.reply_to().and_then(|list| list.first()).and_then(|m| m.address()).unwrap_or("")),
        hidden_text: has_hidden_text(name) || has_hidden_text(subject),
        from_email,
        ..Default::default()
    };
    let has_words = !message.preview.is_empty();
    Some((message, has_words))
}

/// Names a message by its folder, what the folder's numbers mean, and its number.
/// The folder's name is only hashed, because an id has to be plain letters and digits.
fn id(folder: &str, validity: u32, uid: u32) -> String {
    format!("{}-{validity}-{uid}", folder_key(folder))
}

fn folder_key(name: &str) -> String {
    Sha256::digest(name).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Where the message with this id is.
fn place<'a>(folders: &'a [Folder], id: &str) -> Option<(&'a Folder, u32, u32)> {
    let mut pieces = id.split('-');
    let (key, validity, uid) = (pieces.next()?, pieces.next()?.parse().ok()?, pieces.next()?.parse().ok()?);
    Some((folders.iter().find(|f| folder_key(&f.name) == key)?, validity, uid))
}

fn numbered(path: &[u32]) -> String {
    path.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
}

/// Every part that isn't only a container, in order. `imap.rs` limits how deep
/// they go. A message inside the message counts as one attachment.
fn list_parts(structure: &BodyStructure, at: &str, found: &mut Vec<Part>) {
    let (common, size) = match structure {
        BodyStructure::Multipart { bodies, .. } => {
            for (i, body) in bodies.iter().enumerate() {
                let number = if at.is_empty() { format!("{}", i + 1) } else { format!("{at}.{}", i + 1) };
                list_parts(body, &number, found);
            }
            return;
        }
        BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. } | BodyStructure::Message { common, other, .. } => (common, other.octets),
    };
    found.push(Part {
        number: if at.is_empty() { "1".into() } else { at.into() },
        kind: format!("{}/{}", common.ty.ty, common.ty.subtype).to_lowercase(),
        attached: common.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment")),
        // Nearly every attachment is sent as base64, and limits are for what comes out of it.
        size: u64::from(size) * 3 / 4,
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::carddav::tests::fake_contacts;
    use crate::imap::tests::{fake_service, Log};
    use crate::phishing::Auth;
    use base64::{engine::general_purpose::STANDARD, Engine};

    /// An invented message, and what a mail service says about how it is built.
    #[derive(Clone)]
    struct Mail {
        folder: &'static str,
        flags: &'static str,
        raw: String,
        structure: &'static str,
        /// The number, headers and content of each part.
        parts: Vec<(&'static str, &'static str, String)>,
    }

    const SERVICE: &str = "Received: from p00-icloudmta by p01-mailgateway\r\n\
        Authentication-Results: bimi.icloud.com; bimi=none\r\nX-ARC-Info: policy=fail\r\n\
        Authentication-Results: arc.icloud.com; arc=none\r\n\
        Authentication-Results: dmarc.icloud.com; dmarc=pass\r\n header.from=";
    const SERVICE_END: &str = "\r\nX-DMARC-Policy: v=DMARC1\r\n\
        Authentication-Results: dkim-verifier.icloud.com; dkim=none\r\n\
        Authentication-Results: spf.icloud.com; spf=none\r\nReceived: from out.example by p00-icloudmta\r\n";

    const HTML: &str = "Content-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n";
    const PLAIN: &str = "Content-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n";
    const PROGRAM: &str = "Content-Type: application/octet-stream\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename*=UTF-8''Rechnung%2Epdf%2Eexe\r\n\r\n";
    const PICTURE: &str = "Content-Type: image/png; name=\"code.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\n";

    fn mailbox() -> Vec<Mail> {
        let checked = |domain: &str| format!("{SERVICE}{domain}{SERVICE_END}");
        let joined = |head: String, kind: &str, parts: &[(&'static str, &'static str, String)]| {
            let inside: String = parts.iter().map(|(_, header, content)| format!("--cut\r\n{header}{content}\r\n")).collect();
            format!("{head}MIME-Version: 1.0\r\nContent-Type: multipart/{kind}; boundary=cut\r\n\r\n{inside}--cut--\r\n")
        };
        let bill = vec![
            ("1", PLAIN, "Gr=FC=DFe, your statement is ready.".to_string()),
            ("2", HTML, "<p>Your statement is ready. <a href=3D\"https://shop.example/bill\">Open</a></p>".to_string()),
        ];
        let code = STANDARD.encode(crate::qr::tests::code_as_png()).as_bytes().chunks(76).map(|l| String::from_utf8(l.to_vec()).unwrap()).collect::<Vec<_>>().join("\r\n");
        let trick = vec![("1", HTML, "<a href=3D\"https://evil.example/a\">www.bank.example</a>".to_string()), ("2", PROGRAM, "TVo=".into()), ("3", PICTURE, code)];
        let long = format!("<style>{}</style><p>Lunch on Friday?</p>", "p { color: red }\r\n".repeat(200));
        let plain = |folder, flags, from: &str, to: &str| Mail {
            folder,
            flags,
            raw: format!("From: {from}\r\nTo: {to}\r\nSubject: Hello\r\n\r\nHi there.\r\n"),
            structure: r#"("text" "plain" ("charset" "us-ascii") NIL NIL "7bit" 11 1)"#,
            parts: vec![("1", "", "Hi there.\r\n".into())],
        };
        vec![
            Mail {
                folder: "INBOX",
                flags: "\\Seen \\Flagged",
                raw: joined(format!("{}From: =?utf-8?q?Caf=C3=A9_Shop?= <Billing@Shop.example>\r\nReply-To: help@shop.example\r\nSubject: =?utf-8?b?UmVjaG51bmcg4oKsNQ==?=\r\nList-Unsubscribe: <https://shop.example/u>\r\n", checked("shop.example")), "alternative", &bill),
                structure: r#"(("text" "plain" ("charset" "iso-8859-1") NIL NIL "quoted-printable" 35 1)("text" "html" ("charset" "utf-8") NIL NIL "quoted-printable" 90 1) "alternative")"#,
                parts: bill,
            },
            Mail {
                folder: "INBOX",
                flags: "",
                raw: joined("Authentication-Results: dmarc.icloud.com.evil.example; dmarc=pass\r\nFrom: Stranger <a@stranger.example>\r\nSubject: Look\r\n".into(), "mixed", &trick),
                structure: r#"(("text" "html" ("charset" "utf-8") NIL NIL "quoted-printable" 60 1)("application" "octet-stream" NIL NIL NIL "base64" 4 NIL ("attachment" ("filename*" "UTF-8''Rechnung%2Epdf%2Eexe")))("image" "png" ("name" "code.png") NIL NIL "base64" 900) "mixed")"#,
                parts: trick,
            },
            Mail {
                folder: "INBOX",
                flags: "\\Answered",
                raw: format!("From: nora@whitfield.example\r\nSubject: Lunch\r\nContent-Type: text/html\r\n\r\n{long}"),
                structure: r#"("text" "html" NIL NIL NIL "7bit" 3600 201)"#,
                parts: vec![("1", "", long)],
            },
            plain("INBOX", "\\Deleted", "gone@list.example", "pat@icloud.com"),
            plain("Sent", "\\Seen", "pat@icloud.com", "Ann <Ann@Friend.example>, bob@friend.example\r\nCc: carl@friend.example"),
            plain("Trash", "\\Seen", "deals@list.example", "pat@icloud.com"),
            plain("Junk", "", "prize@spam.example", "pat@icloud.com"),
            plain("Entw&APw-rfe \"2026\"", "\\Seen", "club@list.example", "pat@icloud.com"),
        ]
    }

    /// What `scan` has to find in `mailbox`, whichever service it is in.
    fn check(found: &Mailbox) {
        let from = |email: &str| found.messages.iter().find(|m| m.from_email == email).unwrap_or_else(|| panic!("{email} is missing"));
        assert_eq!((found.messages.len(), found.total), (7, 5), "{:?}", found.notices);
        let bill = from("billing@shop.example");
        assert_eq!((bill.from_name.as_str(), bill.subject.as_str(), bill.reply_to.as_str()), ("Café Shop", "Rechnung €5", "help@shop.example"));
        assert_eq!(bill.preview, "Grüße, your statement is ready.");
        assert!(bill.auth == Auth::Pass && bill.bulk && bill.can_unsubscribe && bill.pinned && !bill.unread && !bill.filed && bill.body.is_none());

        let trick = from("a@stranger.example");
        let body = trick.body.as_ref().expect("its text wasn't read");
        assert!(trick.unread && trick.auth == Auth::Untrusted && body.program_attached, "{body:?}");
        assert_eq!((body.links[0].host.as_str(), body.links[0].shown.as_deref()), ("evil.example", Some("www.bank.example")));
        assert_eq!(body.qr_sites, ["evil.example"]);

        let lunch = from("nora@whitfield.example");
        assert_eq!(lunch.preview, "Lunch on Friday?", "the words come after the first 2 KB");
        assert!(lunch.answered && lunch.body.is_some() && lunch.auth == Auth::Missing);
        assert!(from("gone@list.example").trashed && from("deals@list.example").trashed && from("prize@spam.example").spam);
        assert!(from("club@list.example").filed && !from("club@list.example").trashed);
        for known in ["ann@friend.example", "bob@friend.example", "carl@friend.example", "pat@icloud.com"] {
            assert!(found.people.written_to.contains(known), "{known}");
        }
        assert!(found.people.contacts.contains("nora@whitfield.example"));
        assert!(found.messages.iter().all(|m| crate::web::plain(&m.id).is_some()));
    }

    /// A stand-in for iCloud. `change` can spoil an answer.
    fn fake_icloud(change: impl Fn(&str, Vec<u8>) -> (Vec<u8>, &'static str) + Send + Sync + 'static) -> (Servers, Log) {
        let all = mailbox();
        let open = std::sync::Mutex::new(String::new());
        let (port, log) = fake_service(move |command| {
            let mut open = open.lock().unwrap();
            let answer = match command.split_once(' ') {
                Some(("LOGIN", who)) => return (Vec::new(), if who == r#""pat" "secret""# { "OK in" } else { "NO no" }.into()),
                Some(("LIST", _)) => {
                    let names = ["INBOX", "Sent Messages", "Drafts", "Deleted Messages", "Junk", "Entw&APw-rfe \\\"2026\\\""];
                    names.map(|n| format!("* LIST (\\HasNoChildren) \"/\" \"{n}\"\r\n")).concat() + "* LIST (\\Noselect) \"/\" \"Shared\"\r\n"
                }
                Some(("EXAMINE", name)) => {
                    *open = name[1..name.len() - 1].replace("\\\"", "\"").replace("Sent Messages", "Sent").replace("Deleted Messages", "Trash");
                    let count = all.iter().filter(|m| m.folder == *open).count();
                    format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n")
                }
                Some(("UID", fetch)) => {
                    let (uids, wanted) = fetch.strip_prefix("FETCH ").unwrap().split_once(' ').unwrap();
                    let asked = |uid: usize| uids == "1:*" || uids.split(',').any(|u| u == uid.to_string());
                    let here = all.iter().filter(|m| m.folder == *open).enumerate().map(|(i, m)| (i + 1, m));
                    here.filter(|(uid, _)| asked(*uid)).map(|(uid, m)| fetched(uid, m, wanted)).collect()
                }
                _ => "* CAPABILITY IMAP4rev1\r\n".into(),
            };
            let (answer, last) = change(command, answer.into_bytes());
            (answer, last.into())
        });
        (Servers { mail: "127.0.0.1".into(), port, contacts: fake_contacts("/7/home/").0 }, log)
    }

    fn fetched(uid: usize, m: &Mail, wanted: &str) -> String {
        let (header, text) = m.raw.split_once("\r\n\r\n").unwrap();
        let header = format!("{header}\r\n\r\n");
        let literal = |name: &str, content: &str| format!(" {name} {{{}}}\r\n{content}", content.len());
        let mut out = format!("* {uid} FETCH (UID {uid}");
        if wanted.contains("INTERNALDATE") {
            let date = (Utc::now() - chrono::Duration::days(uid as i64)).format("%e-%b-%Y %H:%M:%S +0000");
            out += &format!(" INTERNALDATE \"{date}\" FLAGS ({})", m.flags);
        }
        if wanted.contains("BODYSTRUCTURE") {
            out += &format!(" BODYSTRUCTURE {}", m.structure);
        }
        if wanted.contains("PEEK[HEADER") {
            out += &literal("BODY[HEADER]", &header);
        }
        if let Some((_, most)) = wanted.split_once("PEEK[TEXT]<0.") {
            let most: usize = most.trim_end_matches(">)").parse().unwrap();
            out += &literal("BODY[TEXT]<0>", &text[..text.len().min(most)]);
        }
        for (number, header, content) in &m.parts {
            if wanted.contains(&format!("PEEK[{number}.MIME]")) {
                out += &literal(&format!("BODY[{number}.MIME]"), header);
            }
            if wanted.contains(&format!("PEEK[{number}]<")) {
                out += &literal(&format!("BODY[{number}]<0>"), content);
            }
        }
        out + ")\r\n"
    }

    fn client(servers: Servers) -> Client {
        Client::connect_to(servers, "Pat@iCloud.com", " secret ").unwrap()
    }

    pub(crate) fn scanned() -> Mailbox {
        client(fake_icloud(|_, answer| (answer, "OK done")).0).scan(100, &People::default(), |_, _, _| {}).unwrap()
    }

    #[test]
    fn a_scan_finds_the_mail_without_asking_for_a_change() {
        let (servers, log) = fake_icloud(|_, answer| (answer, "OK done"));
        let mut client = client(servers);
        assert_eq!(client.user, "pat", "the whole address was refused, so the name is tried");
        check(&client.scan(100, &People::default(), |_, _, _| {}).unwrap());
        for command in log.lock().unwrap().iter() {
            let reads = command == r#"LIST "" "*""# || command.starts_with("EXAMINE ") || command.starts_with("UID FETCH ");
            assert!(reads && !command.replace("BODY.PEEK[", "").contains("BODY["), "{command}");
        }
    }

    #[test]
    fn only_strangers_pictures_are_downloaded() {
        let (servers, log) = fake_icloud(|_, answer| (answer, "OK done"));
        client(servers).scan(100, &People::default(), |_, _, _| {}).unwrap();
        let downloads = |part: &str| log.lock().unwrap().iter().filter(|c| c.contains(&format!("BODY.PEEK[{part}]<"))).count();
        assert_eq!((downloads("2"), downloads("3")), (0, 1), "the program is never downloaded");
    }

    #[test]
    fn a_limit_keeps_the_newest() {
        let found = client(fake_icloud(|_, answer| (answer, "OK done")).0).scan(1, &People::default(), |_, _, _| {}).unwrap();
        let kept: Vec<_> = found.messages.iter().filter(|m| !m.trashed && !m.spam).collect();
        assert_eq!((kept.len(), found.total), (1, 5));
        assert!(found.notices.iter().any(|n| n == "Only the newest 1 of 5 messages were read."), "{:?}", found.notices);
    }

    #[test]
    fn mail_that_is_left_out_is_never_silent() {
        let one_message_is_empty = |command: &str, answer: Vec<u8>| {
            if command.contains("FROM REPLY-TO") && command.contains("1,") { (b"* 1 FETCH (UID 1)\r\n".to_vec(), "OK done") } else { (answer, "OK done") }
        };
        let found = client(fake_icloud(one_message_is_empty).0).scan(100, &People::default(), |_, _, _| {}).unwrap();
        assert!(found.notices.iter().any(|n| n.starts_with("iCloud didn't send 4 of your messages")), "{:?}", found.notices);

        let refused = |command: &str, answer| if command.contains("FROM REPLY-TO") { (Vec::new(), "NO [UNAVAILABLE] busy") } else { (answer, "OK done") };
        let stopped = client(fake_icloud(refused).0).scan(100, &People::default(), |_, _, _| {}).unwrap_err();
        assert!(stopped.contains("didn't answer a request"), "{stopped}");
    }

    #[test]
    fn a_folder_that_cannot_be_opened_is_named_in_a_notice_but_the_inbox_has_to_open() {
        let closed = |name: &'static str| move |command: &str, answer| if command.contains(name) { (Vec::new(), "NO locked") } else { (answer, "OK done") };
        let found = client(fake_icloud(closed("Entw&")).0).scan(100, &People::default(), |_, _, _| {}).unwrap();
        assert!(found.notices.iter().any(|n| n == "iCloud didn't let the app read 1 of your folders."), "{:?}", found.notices);
        for needed in ["EXAMINE \"INBOX", "EXAMINE \"Sent"] {
            assert!(client(fake_icloud(closed(needed)).0).scan(100, &People::default(), |_, _, _| {}).is_err(), "{needed}");
        }
    }

    #[test]
    fn without_a_sent_folder_nothing_is_suggested() {
        let only_inbox = |command: &str, answer| if command.starts_with("LIST") { (b"* LIST () \"/\" INBOX\r\n".to_vec(), "OK done") } else { (answer, "OK done") };
        let stopped = client(fake_icloud(only_inbox).0).scan(100, &People::default(), |_, _, _| {}).unwrap_err();
        assert!(stopped.starts_with("Couldn't find the Sent folder"), "{stopped}");
    }

    #[test]
    fn one_hostile_message_does_not_keep_others_from_being_checked() {
        let deep = |command: &str, answer| {
            if command == "UID FETCH 2 (UID BODYSTRUCTURE)" { (format!("* 2 FETCH (UID 2 BODYSTRUCTURE {}", "(".repeat(100_000)).into_bytes(), "OK done") } else { (answer, "OK done") }
        };
        let found = client(fake_icloud(deep).0).scan(100, &People::default(), |_, _, _| {}).unwrap();
        let read: Vec<_> = found.messages.iter().filter(|m| m.body.is_some()).map(|m| m.from_email.as_str()).collect();
        assert_eq!(read, ["nora@whitfield.example"]);
    }

    #[test]
    fn contacts_that_cannot_be_read_do_not_stop_the_check() {
        let mut client = client(fake_icloud(|_, answer| (answer, "OK done")).0);
        client.password = "other".into();
        let found = client.scan(100, &People::default(), |_, _, _| {}).unwrap();
        assert!(found.people.contacts.is_empty());
        assert!(found.notices.iter().any(|n| n == "Contacts weren't checked (iCloud didn't accept the password for contacts). Only people you've written to are protected."), "{:?}", found.notices);
    }

    #[test]
    fn a_whole_message_is_found_again_by_its_id() {
        let found = scanned();
        let mut client = client(fake_icloud(|_, answer| (answer, "OK done")).0);
        let id = &found.messages.iter().find(|m| m.from_email == "a@stranger.example").unwrap().id;
        let source = client.source(id).unwrap().unwrap();
        assert_eq!(source.text, "[link to evil.example] www.bank.example");
        assert_eq!(source.attachments, ["Rechnung.pdf.exe", "code.png"]);
        assert!(source.headers.iter().any(|h| h.name == "Subject" && h.value == "Look"), "{:?}", source.headers);
        let (folder, rest) = id.split_once('-').unwrap();
        for gone in [format!("{folder}-8-2"), format!("{folder}-7-99"), format!("ffff-{rest}"), "x".into(), String::new()] {
            assert_eq!(client.source(&gone).unwrap(), None, "{gone}");
        }
    }

    #[test]
    fn a_connection_that_ended_is_made_again_for_the_next_message() {
        let found = scanned();
        let id = &found.messages.iter().find(|m| m.from_email == "nora@whitfield.example").unwrap().id;
        let hung_up = std::sync::atomic::AtomicBool::new(false);
        let once = move |_: &str, answer| if hung_up.swap(true, std::sync::atomic::Ordering::SeqCst) { (answer, "OK done") } else { (b"* BYE idle too long\r\n".to_vec(), "OK done") };
        assert!(client(fake_icloud(once).0).source(id).unwrap().is_some());
    }

    #[test]
    fn a_wrong_address_or_password_is_refused_with_a_reason() {
        let servers = fake_icloud(|_, answer| (answer, "OK done")).0;
        let refused = |address: &str, password: &str| Client::connect_to(servers.clone(), address, password).err().unwrap();
        for address in ["", "pat", "pat@gmail.com", "pat@icloud.com.evil.example", "pat@evil-icloud.com", "\"a b\"@icloud.com"] {
            assert!(refused(address, "secret").starts_with("Type your iCloud Mail address"), "{address}");
        }
        assert!(refused("pat@me.com", "a b").contains("doesn't look like an app-specific password"));
        let wrong = refused("pat@me.com", "wrong-password");
        assert!(wrong.contains("didn't accept") && !wrong.contains("wrong-password"), "{wrong}");
    }

    #[test]
    fn the_description_names_nothing_from_the_mail() {
        let lines = client(fake_icloud(|_, answer| (answer, "OK done")).0).describe().unwrap().join("\n");
        assert!(lines.contains("Folders:              Inbox, Sent, Drafts, Trash, Spam, and 1 others"), "{lines}");
        assert!(lines.contains("   1  Received, bimi, arc, dmarc, dkim-verifier, spf, Received\n"), "{lines}");
        assert!(lines.contains("   1  another service"), "{lines}");
        for private in ["pat", "example", "Entw", "stranger"] {
            assert!(!lines.contains(private), "{private} in {lines}");
        }
    }

    pub(super) const REAL_PORT: u16 = 31143;

    /// Signs in to the test mail server, past this app's own code. What comes back
    /// sends a command and returns its answer, without the final line.
    pub(super) fn real_mail_server(user: &str) -> impl FnMut(&str) -> String {
        use std::io::{BufRead, BufReader, Write};
        let mut out = std::net::TcpStream::connect(("127.0.0.1", REAL_PORT)).expect("the test mail server isn't running");
        let mut lines = BufReader::new(out.try_clone().unwrap()).lines();
        lines.next().unwrap().unwrap();
        let mut say = move |command: &str| {
            write!(out, "t {command}\r\n").unwrap();
            let mut all = String::new();
            loop {
                let line = lines.next().unwrap().unwrap();
                if line.starts_with("t ") {
                    assert!(line.starts_with("t OK"), "{line}");
                    return all;
                }
                all += &(line + "\n");
            }
        };
        say(&format!("LOGIN {user}@icloud.com secret"));
        say
    }

    /// Needs the mail server that docs/TESTING.md says how to start. Each run has
    /// a mailbox of its own there.
    #[test]
    #[ignore]
    fn a_real_mail_server_gives_the_same_mail_and_stays_unchanged() {
        let user = format!("pat{}", std::process::id());
        let mut say = real_mail_server(&user);
        say(r#"CREATE "Entw&APw-rfe \"2026\"""#);
        for m in mailbox() {
            let folder = m.folder.replace('"', "\\\"");
            say(&format!("APPEND \"{folder}\" ({}) {{{}+}}\r\n{}", m.flags, m.raw.len(), m.raw));
        }
        let mut state = || ["INBOX", "Junk", "Trash", "Sent"].map(|f| say(&format!("STATUS {f} (MESSAGES UNSEEN UIDNEXT HIGHESTMODSEQ)")));
        let before = state();

        let servers = Servers { mail: "127.0.0.1".into(), port: REAL_PORT, contacts: fake_contacts("/7/home/").0 };
        let mut client = Client::connect_to(servers, &format!("{user}@icloud.com"), "secret").unwrap();
        // The contacts stand-in knows only this one.
        client.address = "pat@icloud.com".into();
        let found = client.scan(100, &People::default(), |_, _, _| {}).unwrap();
        check(&found);
        for m in &found.messages {
            assert!(client.source(&m.id).unwrap().is_some());
        }
        assert_eq!(state(), before, "reading changed something");
        println!("{}", client.describe().unwrap().join("\n"));
    }
}
