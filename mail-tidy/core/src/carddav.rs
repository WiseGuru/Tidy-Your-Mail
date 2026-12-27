//! Reads the addresses in the person's iCloud contacts over CardDAV (RFC 6352).
//!
//! `Client` can't change them: `Ask` has its only requests, and all of them only
//! read. Of each contact, a check of mail keeps only the email addresses. On the
//! desktop, `contacts.rs` also looks for secrets in them, when the person asks.

use reqwest::blocking::Client as Http;
use reqwest::{header, redirect, Method, StatusCode, Url};
use quick_xml::escape::escape;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

#[cfg(feature = "contact-secrets")]
mod contacts;
#[cfg(feature = "contact-secrets")]
pub use contacts::{contact_cards, Editor as ContactEditor};

pub(crate) const ICLOUD: &str = "https://contacts.icloud.com/";
const CARDS_PER_CALL: usize = 100;
const MAX_CONTACTS: usize = 10_000;
/// Some services send pictures along although only addresses were asked for.
const MAX_ANSWER_BYTES: u64 = 40 * 1024 * 1024;

const UNREADABLE: &str = "iCloud sent an answer this app couldn't read";

pub(crate) struct Client<'a> {
    pub http: Http,
    pub user: &'a str,
    pub password: &'a str,
}

/// Everything this app can ask a contacts service.
enum Ask<'a> {
    /// These properties of an address, and of what is directly in it if `inside`.
    Look { properties: &'a str, inside: bool },
    /// The email addresses of these contacts.
    Cards(&'a [String]),
    /// What a secret could be in.
    #[cfg(feature = "contact-secrets")]
    Details(&'a [String]),
}

impl Ask<'_> {
    fn request(&self) -> (&'static [u8], &'static str, String) {
        const SPACES: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav""#;
        let contacts = |properties: &[&str], cards: &[String]| {
            let cards: String = cards.iter().map(|c| format!("<d:href>{}</d:href>", escape(c.as_str()))).collect();
            let properties: String = properties.iter().map(|p| format!(r#"<c:prop name="{p}"/>"#)).collect();
            let wanted = format!("<d:prop><c:address-data>{properties}</c:address-data></d:prop>");
            (&b"REPORT"[..], "1", format!("<c:addressbook-multiget {SPACES}>{wanted}{cards}</c:addressbook-multiget>"))
        };
        match self {
            Ask::Look { properties, inside } => {
                (b"PROPFIND", if *inside { "1" } else { "0" }, format!("<d:propfind {SPACES}><d:prop>{properties}</d:prop></d:propfind>"))
            }
            Ask::Cards(cards) => contacts(&["EMAIL"], cards),
            #[cfg(feature = "contact-secrets")]
            Ask::Details(cards) => contacts(&["FN", "N", "ORG", "NOTE", "TEL", "X-ABLabel"], cards),
        }
    }
}

/// The password is only ever sent to iCloud over HTTPS.
fn trusted(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("");
    if cfg!(test) && host == "127.0.0.1" {
        return true;
    }
    url.scheme() == "https" && url.port().is_none() && (host == "icloud.com" || host.ends_with(".icloud.com"))
}

pub(crate) fn http() -> Result<Http, String> {
    Http::builder().timeout(Duration::from_secs(60)).redirect(redirect::Policy::none()).user_agent("MailTidy/0.1").build().map_err(|e| e.to_string())
}

impl Client<'_> {
    /// The addresses of everyone in the person's contacts, lowercased.
    pub(crate) fn addresses(&self, start: &str, progress: impl Fn(usize, usize)) -> Result<HashSet<String>, String> {
        let (cards, _) = self.cards(start)?;
        let mut found = HashSet::new();
        let mut done = 0;
        for in_one_book in cards.chunk_by(|a, b| a.0 == b.0) {
            for some in in_one_book.chunks(CARDS_PER_CALL) {
                progress(done, cards.len());
                let names: Vec<String> = some.iter().map(|(_, name)| name.clone()).collect();
                for entry in self.ask(&some[0].0, Ask::Cards(&names))? {
                    found.extend(emails(&entry.card));
                }
                done += some.len();
            }
        }
        Ok(found)
    }

    /// The address book and name of every contact, and whether there are more than the app reads.
    fn cards(&self, start: &str) -> Result<(Vec<(Url, String)>, bool), String> {
        let start = Url::parse(start).map_err(|e| e.to_string())?;
        let person = self.follow(&start, "current-user-principal")?;
        let home = self.follow(&person, "addressbook-home-set")?;
        let books = self.ask(&home, Ask::Look { properties: "<d:resourcetype/>", inside: true })?;
        let mut cards: Vec<(Url, String)> = Vec::new();
        for book in books.iter().filter(|entry| entry.is_book) {
            let book = home.join(&book.address).map_err(|_| UNREADABLE)?;
            let inside = self.ask(&book, Ask::Look { properties: "<d:resourcetype/>", inside: true })?;
            cards.extend(inside.into_iter().filter(|entry| !entry.is_folder).map(|entry| (book.clone(), entry.address)));
        }
        let cut = cards.len() > MAX_CONTACTS;
        cards.truncate(MAX_CONTACTS);
        Ok((cards, cut))
    }

    /// The address that a property of this one names.
    fn follow(&self, from: &Url, property: &str) -> Result<Url, String> {
        let space = if property == "addressbook-home-set" { "c" } else { "d" };
        let entries = self.ask(from, Ask::Look { properties: &format!("<{space}:{property}/>"), inside: false })?;
        let named = entries.into_iter().find_map(|e| e.names).ok_or(UNREADABLE)?;
        from.join(&named).map_err(|_| UNREADABLE.into())
    }

    fn ask(&self, url: &Url, ask: Ask) -> Result<Vec<Entry>, String> {
        // iCloud writes the usual port into its addresses, which `Url` leaves out again.
        if !trusted(url) {
            return Err("iCloud sent an unexpected address".into());
        }
        let (method, depth, body) = ask.request();
        let method = Method::from_bytes(method).map_err(|e| e.to_string())?;
        let request = self.http.request(method, url.clone()).basic_auth(self.user, Some(self.password));
        let answer = request.header("Depth", depth).header(header::CONTENT_TYPE, "application/xml; charset=utf-8").body(body).send();
        let answer = answer.map_err(|_| "iCloud's contacts couldn't be reached")?;
        match answer.status() {
            StatusCode::MULTI_STATUS => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err("iCloud didn't accept the password for contacts".into()),
            s => return Err(format!("iCloud returned an error ({}) for contacts", s.as_u16())),
        }
        let mut text = String::new();
        answer.take(MAX_ANSWER_BYTES + 1).read_to_string(&mut text).map_err(|_| UNREADABLE)?;
        if text.len() as u64 > MAX_ANSWER_BYTES {
            return Err("iCloud's answer about contacts was too large".into());
        }
        entries(&text)
    }
}

/// What an answer says about one address.
#[derive(Debug, Default, PartialEq, Eq)]
struct Entry {
    address: String,
    /// The address in the property that was asked for.
    names: Option<String>,
    is_folder: bool,
    is_book: bool,
    card: String,
}

fn entries(xml: &str) -> Result<Vec<Entry>, String> {
    let mut reader = Reader::from_str(xml);
    let mut all: Vec<Entry> = Vec::new();
    // The names of the open elements, and the text of the innermost one so far.
    let (mut open, mut text): (Vec<String>, String) = (Vec::new(), String::new());
    loop {
        match reader.read_event().map_err(|_| UNREADABLE)? {
            Event::Start(tag) => {
                open.push(tag.local_name().as_ref().to_string());
                text.clear();
                mark(&mut all, &open);
            }
            Event::Empty(tag) => {
                open.push(tag.local_name().as_ref().to_string());
                mark(&mut all, &open);
                open.pop();
            }
            Event::Text(part) => text.push_str(&part),
            Event::CData(part) => text.push_str(&part),
            // Only what XML itself defines. An answer that needs more isn't one from a contacts service.
            Event::GeneralRef(name) => match name.resolve_char_ref().map_err(|_| UNREADABLE)? {
                Some(c) => text.push(c),
                None => text.push_str(quick_xml::escape::resolve_predefined_entity(&name).ok_or(UNREADABLE)?),
            },
            Event::End(_) => {
                let element = open.pop().unwrap_or_default();
                if let Some(entry) = all.last_mut() {
                    match (element.as_str(), open.last().map(String::as_str)) {
                        ("href", Some("response")) => entry.address = text.trim().to_string(),
                        ("href", _) => entry.names = Some(text.trim().to_string()),
                        ("address-data", _) => entry.card = std::mem::take(&mut text),
                        _ => {}
                    }
                }
                text.clear();
            }
            Event::Eof => return Ok(all),
            _ => {}
        }
    }
}

/// Notes what an element says just by being there.
fn mark(all: &mut Vec<Entry>, open: &[String]) {
    match (open.last().map(String::as_str), all.last_mut()) {
        (Some("response"), _) => all.push(Entry::default()),
        (Some("collection"), Some(entry)) => entry.is_folder = true,
        (Some("addressbook"), Some(entry)) => entry.is_book = true,
        _ => {}
    }
}

/// The email addresses in a vCard (RFC 6350).
fn emails(card: &str) -> Vec<String> {
    // A long line goes on in the next one, after a space.
    let whole = card.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    whole
        .lines()
        .filter_map(|line| {
            // No address has a colon, but a label in front of one can.
            let (label, address) = line.rsplit_once(':')?;
            let name = label.split(';').next()?.rsplit('.').next()?;
            (name.eq_ignore_ascii_case("EMAIL") && address.contains('@')).then(|| address.trim().to_lowercase())
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub(crate) const CARD: &str = "BEGIN:VCARD\nVERSION:3.0\nN:Whitfield;Nora\nEMAIL;type=INTERNET;type=HOME:Nora@Whitfield.example\n\
        item1.EMAIL;X-LABEL=\"a:b\":nora.at.work@a-long-company-na\n me.example\nTEL:555\nNOTE:EMAIL me\nEND:VCARD\n";

    /// Answers every address the way iCloud's contacts service is laid out. The
    /// log has the method, address, depth and body of each request.
    pub(crate) fn fake_contacts(home: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut length, mut depth, mut signed_in) = (String::new(), 0, String::new(), false);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let lower = line.trim().to_lowercase();
                    length = lower.strip_prefix("content-length: ").map_or(length, |n| n.parse().unwrap());
                    depth = lower.strip_prefix("depth: ").map_or(depth, str::to_string);
                    signed_in |= line.trim().ends_with("Basic cGF0QGljbG91ZC5jb206c2VjcmV0");
                    if lower.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let (method, path) = first.split_once(' ').map(|(m, rest)| (m, rest.split(' ').next().unwrap())).unwrap();
                seen.lock().unwrap().push(format!("{method} {path} {depth} {body}"));
                let entry = |path: &str, property: &str| format!("<response><href>{path}</href><propstat><prop>{property}</prop></propstat></response>");
                let folder = |path: &str, more: &str| entry(path, &format!("<resourcetype><collection/>{more}</resourcetype>"));
                let inside = match path {
                    "/" => entry("/", "<current-user-principal><href>/7/principal/</href></current-user-principal>"),
                    "/7/principal/" => entry(path, &format!("<C:addressbook-home-set><href>{home}</href></C:addressbook-home-set>")),
                    "/7/home/" => folder("/7/home/", "") + &folder("/7/home/card/", "<C:addressbook/>"),
                    _ if method == "PROPFIND" => folder(path, "<C:addressbook/>") + &entry("/7/home/card/a&amp;b.vcf", "<resourcetype/>"),
                    _ => entry("/7/home/card/a&amp;b.vcf", &format!("<C:address-data>{}</C:address-data>", escape(CARD))),
                };
                let xml = format!("<?xml version='1.0'?><multistatus xmlns='DAV:' xmlns:C='urn:ietf:params:xml:ns:carddav'>{inside}</multistatus>");
                let status = if signed_in { "207 Multi-Status" } else { "401 Unauthorized" };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len()).unwrap();
            }
        });
        (base, log)
    }

    fn read(home: &'static str, password: &str) -> (Result<HashSet<String>, String>, Vec<String>) {
        let (base, log) = fake_contacts(home);
        let client = Client { http: http().unwrap(), user: "pat@icloud.com", password };
        let found = client.addresses(&base, |_, _| {});
        let log = log.lock().unwrap().clone();
        (found, log)
    }

    #[test]
    fn addresses_are_found_with_requests_that_only_read() {
        let (found, log) = read("/7/home/", "secret");
        assert_eq!(found.unwrap(), ["nora@whitfield.example", "nora.at.work@a-long-company-name.example"].map(String::from).into());
        const SPACES: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav""#;
        let look = |property: &str| format!("<d:propfind {SPACES}><d:prop>{property}</d:prop></d:propfind>");
        assert_eq!(log, [
            format!("PROPFIND / 0 {}", look("<d:current-user-principal/>")),
            format!("PROPFIND /7/principal/ 0 {}", look("<c:addressbook-home-set/>")),
            format!("PROPFIND /7/home/ 1 {}", look("<d:resourcetype/>")),
            format!("PROPFIND /7/home/card/ 1 {}", look("<d:resourcetype/>")),
            format!("REPORT /7/home/card/ 1 <c:addressbook-multiget {SPACES}><d:prop><c:address-data><c:prop name=\"EMAIL\"/></c:address-data></d:prop>\
                     <d:href>/7/home/card/a&amp;b.vcf</d:href></c:addressbook-multiget>"),
        ]);
    }

    #[test]
    fn the_password_goes_nowhere_else() {
        for elsewhere in ["https://evil.example/7/", "http://p01-contacts.icloud.com/7/", "https://icloud.com.evil.example/", "https://evilicloud.com/", "//evil.example/", "https://p01-contacts.icloud.com:8443/"] {
            let (found, log) = read(elsewhere, "secret");
            assert_eq!(found, Err("iCloud sent an unexpected address".into()), "{elsewhere}");
            assert_eq!(log.len(), 2, "{elsewhere}");
        }
        assert!(trusted(&Url::parse("https://p01-contacts.icloud.com:443/7/").unwrap()) && trusted(&Url::parse(ICLOUD).unwrap()));
    }

    #[test]
    fn a_refused_password_says_so() {
        assert_eq!(read("/7/home/", "wrong").0, Err("iCloud didn't accept the password for contacts".into()));
    }

    #[test]
    fn xml_that_defines_its_own_words_is_refused() {
        let xml = "<!DOCTYPE x [<!ENTITY a SYSTEM 'file:///etc/passwd'>]><multistatus><response><href>&a;</href></response></multistatus>";
        assert_eq!(entries(xml), Err(UNREADABLE.into()));
        assert_eq!(entries("<a><b></a>"), Err(UNREADABLE.into()));
    }
}
