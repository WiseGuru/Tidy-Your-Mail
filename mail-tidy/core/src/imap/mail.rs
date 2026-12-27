//! What mail looks like over IMAP, the same for every service: folders, the list of
//! what is in one, and a message's headers, text and attachments.

use super::{Question, Reader, Trouble};
use crate::phishing::{self, Auth};
use crate::qr::{Picture, MAX_PICTURE_BYTES};
use crate::source::{unseen_text, visible_text};
use crate::{clean_address, clean_text, has_hidden_text, has_padding, DateTime, Message, Provider, Utc, MAX_NAME, MAX_PREVIEW, MAX_SUBJECT};
use async_imap::imap_proto::{AttributeValue, BodyStructure, MailboxDatum, MessageSection, NameAttribute, Response, SectionPath};
use mail_parser::{Message as Parsed, MessageParser};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Text can take twice its size on the way.
const TEXT_BYTES: usize = 2 * phishing::MAX_BODY_BYTES;
const HEADER_BYTES: usize = 256 * 1024;
/// Enough for the first lines when a message starts with plain text, as most do.
const START_BYTES: usize = 2 * 1024;
/// For messages that start with a long description of how they look.
const LONGER_START_BYTES: usize = 32 * 1024;
/// A message has one or two. The rest would only cost time.
const MAX_TEXTS: usize = 10;
const MAX_ATTACHMENTS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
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
pub(crate) struct Folder {
    /// As iCloud sends it. `imap::readable` makes it fit to show.
    pub name: String,
    pub role: Role,
    /// What stands between a folder's name and that of one inside it.
    pub divider: Option<String>,
    /// False for one that only holds other folders.
    pub opens: bool,
    /// It holds no mail of its own, but shows what is in others.
    #[cfg(feature = "phone")]
    pub view: Option<View>,
}

#[cfg(feature = "phone")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    /// Everything except Trash and Spam, as Gmail's "All Mail" does.
    All,
    /// Such as all starred messages.
    Some,
}

/// A message as the first pass over its folder shows it.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// Which of the folders it is in.
    pub folder: usize,
    /// Tells whether the folder still numbers its messages the same way.
    pub validity: u32,
    pub uid: u32,
    pub received_at: DateTime<Utc>,
    pub unread: bool,
    pub pinned: bool,
    pub answered: bool,
    /// Marked for deletion, though it is still in its folder.
    pub deleted: bool,
}

/// What a message holds, before the rules reduce it to a `Body`.
#[derive(Default)]
pub(crate) struct Contents {
    pub html: String,
    pub plain: String,
    pub files: Vec<File>,
    pub pictures: Vec<Picture>,
}

impl Contents {
    pub(crate) fn attachments(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|f| f.name.as_str()).filter(|name| !name.is_empty())
    }
}

/// Something in a message besides its text, which isn't downloaded with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "phone"), allow(dead_code))]
pub(crate) struct File {
    pub number: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    /// How the message's own text refers to it, if it does.
    pub content_id: String,
}

/// One part of a message, as its structure lists it.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub number: String,
    pub kind: String,
    pub attached: bool,
    pub size: u64,
}

impl Reader {
    /// The text and the names of the attachments of a message in the open folder.
    /// None if it is gone. No attachment is downloaded.
    pub(crate) fn contents(&mut self, uid: u32) -> Result<Option<Contents>, Trouble> {
        let mut parts = None;
        self.ask(Question::Structure(uid), |answer| {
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
            let parsed = headers.get(&part.number).and_then(|h| parse(h));
            let header = parsed.as_ref().map(|p| p.root_part());
            let name = header.and_then(|h| h.attachment_name()).unwrap_or_default().to_string();
            let content_id = header.and_then(|h| h.content_id()).unwrap_or_default().to_string();
            contents.pictures.extend(Picture::new(&part.kind, &name, &part.number, part.size));
            contents.files.push(File { number: part.number.clone(), name, kind: part.kind.clone(), size: part.size, content_id });
        }
        Ok(Some(contents))
    }

    /// The messages with these numbers in the open folder, as far as the service answers.
    pub(crate) fn summaries(&mut self, provider: Provider, folder: &Folder, entries: &HashMap<u32, &Entry>, uids: &[u32]) -> Result<HashMap<u32, Message>, Trouble> {
        let mut found = HashMap::new();
        let mut unclear = Vec::new();
        for (most, last) in [(START_BYTES, false), (LONGER_START_BYTES, true)] {
            let wanted = if last { std::mem::take(&mut unclear) } else { uids.to_vec() };
            if wanted.is_empty() {
                continue;
            }
            self.ask(Question::Summaries(&wanted, most), |part| {
                let Some(entry) = uid(part).and_then(|uid| entries.get(&uid)) else { return };
                let (Some(header), start) = (data(part, is_header), data(part, is_text)) else { return };
                let Some((message, has_words)) = message(provider, folder, entry, header, start.unwrap_or_default()) else { return };
                if !has_words && start.is_some_and(|s| s.len() >= most) {
                    unclear.push(entry.uid);
                }
                found.insert(entry.uid, message);
            })?;
        }
        Ok(found)
    }

    /// The headers of some parts, by number. They name a part and say how it is encoded.
    pub(crate) fn part_headers(&mut self, uid: u32, numbers: &[String]) -> Result<HashMap<String, Vec<u8>>, Trouble> {
        let mut found = HashMap::new();
        if !numbers.is_empty() {
            self.ask(Question::PartHeaders(uid, numbers), |answer| {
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
    pub(crate) fn header(&mut self, uid: u32) -> Result<Option<Vec<u8>>, Trouble> {
        self.section(Question::Header(uid, HEADER_BYTES), is_header)
    }

    /// The first `most` bytes of a part, as it was sent.
    fn download(&mut self, uid: u32, number: &str, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
        self.section(Question::Part(uid, number, most), |s| matches!(s, SectionPath::Part(_, None)))
    }

    fn section(&mut self, question: Question, wanted: impl Fn(&SectionPath) -> bool) -> Result<Option<Vec<u8>>, Trouble> {
        let mut found = None;
        self.ask(question, |answer| found = found.take().or_else(|| data(answer, &wanted).map(<[u8]>::to_vec)))?;
        Ok(found)
    }

    pub(crate) fn picture(&mut self, uid: u32, picture: &Picture) -> Option<Vec<u8>> {
        let mut raw = self.part_headers(uid, std::slice::from_ref(&picture.id)).ok()?.remove(&picture.id)?;
        // Base64 takes a third more, and has line breaks.
        raw.extend(self.download(uid, &picture.id, MAX_PICTURE_BYTES * 3 / 2).ok()??);
        Some(parse(&raw)?.root_part().decoded().into_owned())
    }
}

pub(crate) fn every_folder(reader: &mut Reader) -> Result<Vec<Folder>, Trouble> {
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
                #[cfg(feature = "phone")]
                view: list.name_attributes.iter().find_map(view),
            });
        }
    })?;
    Ok(found)
}

#[cfg(feature = "phone")]
fn view(mark: &NameAttribute) -> Option<View> {
    match mark {
        NameAttribute::All => Some(View::All),
        NameAttribute::Flagged => Some(View::Some),
        NameAttribute::Extension(name) if name.eq_ignore_ascii_case("\\Important") => Some(View::Some),
        _ => None,
    }
}

/// The folder this one is in, and its own name without that one's.
pub(crate) fn parent<'a>(all: &'a [Folder], folder: &'a Folder) -> (Option<&'a Folder>, &'a str) {
    let Some(divider) = &folder.divider else { return (None, &folder.name) };
    let outer = folder.name.rmatch_indices(divider.as_str()).find_map(|(at, _)| all.iter().find(|f| f.name == folder.name[..at]));
    (outer, outer.map_or(&folder.name, |f| &folder.name[f.name.len() + divider.len()..]))
}

pub(crate) fn parse(raw: &[u8]) -> Option<Parsed<'_>> {
    MessageParser::new().parse(raw)
}

/// Some services don't mark which folder is which, so the names iCloud gives them
/// count too. A folder of the person's own inside another one never has these names.
pub(crate) fn role(name: &str, marks: &[NameAttribute]) -> Role {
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

pub(crate) fn entry(part: &Response, folder: usize, validity: u32) -> Option<Entry> {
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

pub(crate) fn uid(part: &Response) -> Option<u32> {
    let Response::Fetch(_, values) = part else { return None };
    values.iter().find_map(|v| if let AttributeValue::Uid(uid) = v { Some(*uid) } else { None })
}

/// The first section of the kind that is wanted.
pub(crate) fn data<'a>(part: &'a Response, wanted: impl Fn(&SectionPath) -> bool) -> Option<&'a [u8]> {
    let Response::Fetch(_, values) = part else { return None };
    values.iter().find_map(|v| match v {
        AttributeValue::BodySection { section: Some(section), data, .. } if wanted(section) => data.as_deref(),
        _ => None,
    })
}
pub(crate) fn is_header(section: &SectionPath) -> bool {
    *section == SectionPath::Full(MessageSection::Header)
}
pub(crate) fn is_text(section: &SectionPath) -> bool {
    *section == SectionPath::Full(MessageSection::Text)
}

pub(crate) fn recipients(header: &[u8]) -> Vec<String> {
    let Some(parsed) = parse(header) else { return Vec::new() };
    let lists = parsed.root_part().headers();
    let all = lists.iter().filter_map(|h| h.value().as_address()).flat_map(|list| list.mailboxes().filter_map(|m| m.address().map(|a| a.trim().to_lowercase())).collect::<Vec<_>>());
    all.filter(|a| a.contains('@')).collect()
}

/// The headers that `phishing::read_icloud_auth` goes by, from the top.
pub(crate) fn checks<'a>(parsed: &'a Parsed) -> Vec<(&'a str, String)> {
    let wanted = |name: &str| ["Authentication-Results", "Received"].iter().any(|w| w.eq_ignore_ascii_case(name));
    parsed.root_part().headers().iter().filter(|h| wanted(h.raw_name())).map(|h| (h.raw_name(), String::from_utf8_lossy(h.raw_value()).into_owned())).collect()
}

/// The mail service's own check of the sender, as far as the app can read it there.
fn sender_check(provider: Provider, parsed: &Parsed, from_email: &str) -> Auth {
    let checks = checks(parsed);
    match provider {
        Provider::ICloud => phishing::read_icloud_auth(checks.iter().map(|(name, value)| (*name, value.as_str())), from_email),
        // A pass that the app can't tell from a forged one must not count.
        #[cfg(feature = "phone")]
        Provider::Yahoo | Provider::Other => Auth::Untrusted,
        Provider::Fastmail | Provider::Gmail => {
            let results = checks.iter().filter(|(name, _)| name.eq_ignore_ascii_case("Authentication-Results"));
            // Gmail adds one, on top. It can lack a result, and a forged one below must not fill that gap.
            phishing::read_auth(results.take(1).map(|(_, value)| value.as_str()), provider, from_email)
        }
    }
}

/// The message, and whether the start of its text had any words to show.
pub(crate) fn message(provider: Provider, folder: &Folder, entry: &Entry, header: &[u8], start: &[u8]) -> Option<(Message, bool)> {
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
    let mut message = Message {
        id: id(&folder.name, entry.validity, entry.uid),
        from_name: clean_text(name, MAX_NAME),
        subject: clean_text(subject, MAX_SUBJECT),
        preview: clean_text(&preview, MAX_PREVIEW),
        received_at: entry.received_at,
        padded: has_padding(&preview) || has_padding(&hidden),
        bulk: can_unsubscribe || has("List-Id"),
        can_unsubscribe,
        auth: sender_check(provider, &parsed, &from_email),
        reply_to: clean_address(root.reply_to().and_then(|list| list.first()).and_then(|m| m.address()).unwrap_or("")),
        hidden_text: has_hidden_text(name) || has_hidden_text(subject),
        from_email,
        ..Default::default()
    };
    settle(&mut message, folder, entry);
    let has_words = !message.preview.is_empty();
    Some((message, has_words))
}

/// Sets what can change about a message: its marks, and what its folder means.
pub(crate) fn settle(message: &mut Message, folder: &Folder, entry: &Entry) {
    message.unread = entry.unread;
    message.pinned = entry.pinned;
    message.answered = entry.answered;
    message.trashed = folder.role == Role::Trash || entry.deleted;
    message.spam = folder.role == Role::Spam && !entry.deleted;
    message.filed = folder.role == Role::Other && !entry.deleted;
}

/// Names a message by its folder, what the folder's numbers mean, and its number.
/// The folder's name is only hashed, because an id has to be plain letters and digits.
pub(crate) fn id(folder: &str, validity: u32, uid: u32) -> String {
    format!("{}-{validity}-{uid}", folder_key(folder))
}

pub(crate) fn folder_key(name: &str) -> String {
    Sha256::digest(name).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The key of the folder that the message with this id is in.
pub(crate) fn folder_of(id: &str) -> Option<&str> {
    id.split('-').next()
}

/// Where the message with this id is.
pub(crate) fn place<'a>(folders: &'a [Folder], id: &str) -> Option<(&'a Folder, u32, u32)> {
    let mut pieces = id.split('-');
    let (key, validity, uid) = (pieces.next()?, pieces.next()?.parse().ok()?, pieces.next()?.parse().ok()?);
    Some((folders.iter().find(|f| folder_key(&f.name) == key)?, validity, uid))
}

pub(crate) fn numbered(path: &[u32]) -> String {
    path.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
}

/// Every part that isn't only a container, in order. `imap.rs` limits how deep
/// they go. A message inside the message counts as one attachment.
pub(crate) fn list_parts(structure: &BodyStructure, at: &str, found: &mut Vec<Part>) {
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

