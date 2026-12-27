//! iCloud's contacts: reading them for `contacts::secrets`, and taking a secret
//! out of one.
//!
//! CardDAV has no way to change a part of a contact, so `Editor` reads the whole
//! one, cuts the secret out and sends it back, on the condition that nobody
//! changed it since. Nothing else in the app sends a contact.

use super::*;
use crate::contacts::secrets::{Card, Find};
use crate::contacts::{cut_from_vcard, read_vcard, vcard_field, Cards, ContactChanger, CHANGED_SINCE, NOT_CONFIRMED};
use crate::problem::{Kind, Problem};
use reqwest::blocking::Response;

const UNREACHED: &str = "iCloud's contacts couldn't be reached. Check the internet connection, then try again.";

/// Names, notes and phone numbers of every contact. `address` and `password` are
/// those that mail is read with.
pub fn contact_cards(address: &str, password: &str) -> Result<Cards, Problem> {
    Client { http: http()?, user: address, password }.contact_cards(ICLOUD).map_err(|why| format!("{why}.").into())
}

impl Client<'_> {
    fn contact_cards(&self, start: &str) -> Result<Cards, String> {
        let (cards, cut) = self.cards(start)?;
        let mut all = Cards { cards: Vec::new(), cut };
        for in_one_book in cards.chunk_by(|a, b| a.0 == b.0) {
            for some in in_one_book.chunks(CARDS_PER_CALL) {
                let names: Vec<String> = some.iter().map(|(_, name)| name.clone()).collect();
                for entry in self.ask(&some[0].0, Ask::Details(&names))? {
                    let url = some[0].0.join(&entry.address).map_err(|_| UNREADABLE)?;
                    // The address is the contact's id, and the password would go there later.
                    all.cards.extend(trusted(&url).then(|| read_card(&url, &entry.card)));
                }
            }
        }
        Ok(all)
    }
}

fn read_card(url: &Url, card: &str) -> Card {
    read_vcard(url.to_string(), card)
}

/// Takes secrets out of contacts, once the person allowed it for the account.
/// iCloud's password can also make and delete contacts, so this has only `look`
/// and `put`.
pub struct Editor {
    http: Http,
    user: String,
    password: String,
}

impl Editor {
    pub fn new(address: &str, password: &str) -> Result<Self, String> {
        Ok(Editor { http: http()?, user: address.into(), password: password.into() })
    }

    /// The whole contact as it is now, and the mark that any change to it moves on.
    fn look(&self, url: &Url) -> Result<(String, String), Problem> {
        let answer = self.http.get(url.clone()).basic_auth(&self.user, Some(&self.password)).header(header::ACCEPT, "text/vcard").send();
        let answer = accepted(answer)?;
        let etag = answer.headers().get(header::ETAG).and_then(|e| e.to_str().ok()).map(str::to_string);
        let mut card = String::new();
        answer.take(MAX_ANSWER_BYTES + 1).read_to_string(&mut card).map_err(|_| "This contact can't be read exactly, so nothing was changed.")?;
        // Sending back a part of it would lose the rest.
        if card.len() as u64 > MAX_ANSWER_BYTES || !card.trim_end().ends_with("END:VCARD") {
            return Err("iCloud didn't send the whole contact, so nothing was changed.".into());
        }
        // A weak mark (W/) doesn't promise that nothing changed.
        let etag = etag.filter(|e| !e.is_empty() && !e.starts_with("W/")).ok_or("iCloud didn't say which version of the contact this is, so nothing was changed.")?;
        Ok((card, etag))
    }

    /// Replaces the contact, unless it changed since `etag`.
    fn put(&self, url: &Url, card: String, etag: &str) -> Result<(), Problem> {
        let request = self.http.put(url.clone()).basic_auth(&self.user, Some(&self.password));
        accepted(request.header(header::IF_MATCH, etag).header(header::CONTENT_TYPE, "text/vcard; charset=utf-8").body(card).send()).map(drop)
    }
}

fn accepted(answer: Result<Response, reqwest::Error>) -> Result<Response, Problem> {
    let answer = answer.map_err(|_| Problem::new(Kind::Offline, UNREACHED))?;
    match answer.status() {
        s if s.is_success() => Ok(answer),
        StatusCode::UNAUTHORIZED => Err(Problem::new(Kind::SignIn, "iCloud didn't accept the password. In Settings, choose Sign in again.")),
        StatusCode::NOT_FOUND | StatusCode::GONE => Err(Problem::new(Kind::Gone, CHANGED_SINCE)),
        StatusCode::PRECONDITION_FAILED => Err(CHANGED_SINCE.into()),
        s => Err(format!("iCloud returned an error ({}) for contacts, and didn't make the change.", s.as_u16()).into()),
    }
}

impl ContactChanger for Editor {
    fn take_out(&mut self, find: &Find) -> Result<(), Problem> {
        let url = Url::parse(&find.card).ok().filter(trusted).ok_or("iCloud sent an unexpected address, so nothing was changed.")?;
        let (place, key) = (find.place(), find.field.key.as_str());
        let (card, etag) = self.look(&url)?;
        if vcard_field(&card, place, key).as_deref() != Some(find.field.text.as_str()) {
            return Err(CHANGED_SINCE.into());
        }
        let rest = find.rest();
        let left = cut_from_vcard(&card, place, key, find.range(), rest.is_none()).ok_or("The app can't change this part of a contact.")?;
        // What is sent replaces the contact, so everything else has to read as before.
        let fields = |card: &str| read_card(&url, card).fields.into_iter().map(|f| (f.place, f.label, f.text)).collect::<Vec<_>>();
        let mut expected = fields(&card);
        let at = read_card(&url, &card).fields.iter().position(|f| f.place == place && f.key == key).ok_or(CHANGED_SINCE)?;
        match rest {
            Some(rest) => expected[at].2 = rest,
            None => _ = expected.remove(at),
        }
        if fields(&left) != expected {
            return Err("The app can't change this contact without touching the rest of it, so nothing was changed.".into());
        }
        self.put(&url, left.clone(), &etag)?;
        let (now, _) = self.look(&url).map_err(|_| NOT_CONFIRMED)?;
        if fields(&now) != expected {
            return Err(NOT_CONFIRMED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::secrets::{find, Place};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Whitfield;Nora;;;\r\nFN:Nora Whitfield\r\nPHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJ\r\n CQgKDBQNDAsLDBkSEw8U==\r\n\
        item1.TEL:4821\r\nitem1.X-ABLabel:Bank PIN\r\nTEL;type=CELL:415-555-0132\r\nX-UNKNOWN;A=\"b:c\":kept\\,\r\nNOTE:Likes tea\\, a lot\\nPass\r\n word: Sun\r\n ny24\\nCall first\r\nREV:2026-01-01T00:00:00Z\r\nEND:VCARD\r\n";

    #[derive(Default)]
    struct State {
        card: String,
        version: u32,
        log: Vec<String>,
        /// Someone else changes the contact right after it was read.
        meddle: bool,
        /// Says yes to a change and doesn't make it.
        ignore: bool,
        no_etag: bool,
        cut: bool,
    }

    /// iCloud with one contact.
    fn fake_icloud(card: &str) -> (String, Arc<Mutex<State>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let shared = Arc::new(Mutex::new(State { card: card.into(), ..Default::default() }));
        let state = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut length, mut if_match, mut signed_in) = (String::new(), 0, String::new(), false);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let lower = line.trim().to_lowercase();
                    length = lower.strip_prefix("content-length: ").map_or(length, |n| n.parse().unwrap());
                    if_match = lower.strip_prefix("if-match: ").map_or(if_match, str::to_string);
                    signed_in |= line.trim().ends_with("Basic cGF0QGljbG91ZC5jb206c2VjcmV0");
                    if lower.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let (method, path) = first.split_once(' ').map(|(m, rest)| (m, rest.split(' ').next().unwrap())).unwrap();
                let mut state = state.lock().unwrap();
                let etag = format!("\"v{}\"", state.version);
                state.log.push(format!("{method} {path} {if_match} {body}"));
                let entry = |path: &str, property: &str| format!("<response><href>{path}</href><propstat><prop>{property}</prop></propstat></response>");
                let xml = |inside: String| (207, format!("<multistatus xmlns='DAV:' xmlns:C='urn:ietf:params:xml:ns:carddav'>{inside}</multistatus>"));
                let (status, answer) = match (method, path) {
                    _ if !signed_in => (401, String::new()),
                    ("PROPFIND", "/") => xml(entry("/", "<current-user-principal><href>/7/</href></current-user-principal>")),
                    ("PROPFIND", "/7/") => xml(entry(path, "<C:addressbook-home-set><href>/7/home/</href></C:addressbook-home-set>")),
                    ("PROPFIND", "/7/home/") => xml(entry("/7/home/card/", "<resourcetype><collection/><C:addressbook/></resourcetype>")),
                    ("PROPFIND", _) => xml(entry("/7/home/card/a.vcf", "<resourcetype/>")),
                    ("REPORT", _) => xml(entry("/7/home/card/a.vcf", &format!("<C:address-data>{}</C:address-data>", escape(state.card.replace("\r\n", "\n"))))),
                    ("GET", _) => {
                        let card = if state.cut { state.card[..60].to_string() } else { state.card.clone() };
                        state.version += u32::from(state.meddle);
                        (200, card)
                    }
                    ("PUT", _) if if_match != etag => (412, String::new()),
                    ("PUT", _) => {
                        if !state.ignore {
                            state.card = body;
                            state.version += 1;
                        }
                        (204, String::new())
                    }
                    _ => (405, String::new()),
                };
                let etag = if state.no_etag { "W/\"v0\"".into() } else { etag };
                write!(stream, "HTTP/1.1 {status} X\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
            }
        });
        (base, shared)
    }
    fn finds(base: &str) -> Vec<Find> {
        let client = Client { http: http().unwrap(), user: "pat@icloud.com", password: "secret" };
        client.contact_cards(base).unwrap().cards.iter().flat_map(find).collect()
    }
    fn take_out(find: &Find) -> Result<(), Problem> {
        Editor::new("pat@icloud.com", "secret").unwrap().take_out(find)
    }

    #[test]
    fn the_contact_goes_back_byte_for_byte_without_the_secret() {
        let (base, state) = fake_icloud(CARD);
        let found = finds(&base);
        assert_eq!(found.iter().map(|f| (f.place(), f.value(), f.shown().contact)).collect::<Vec<_>>(), [
            (Place::Note, "Sunny24", "Nora Whitfield".to_string()), (Place::Phone, "4821", "Nora Whitfield".into()),
        ]);
        state.lock().unwrap().log.clear();
        take_out(&found[0]).unwrap();
        let without_note = CARD.replace("Sun\r\n ny24", "");
        assert_eq!(state.lock().unwrap().log, [
            "GET /7/home/card/a.vcf  ".to_string(), format!("PUT /7/home/card/a.vcf \"v0\" {without_note}"), "GET /7/home/card/a.vcf  ".into(),
        ]);
        take_out(&found[1]).unwrap();
        assert_eq!(state.lock().unwrap().card, without_note.replace("item1.TEL:4821\r\nitem1.X-ABLabel:Bank PIN\r\n", ""));
        assert!(finds(&base).is_empty());
        assert_eq!(take_out(&found[0]).unwrap_err().text, CHANGED_SINCE);
    }

    #[test]
    fn nothing_is_sent_unless_the_contact_is_whole_and_unchanged() {
        let try_with = |set: fn(&mut State)| {
            let (base, state) = fake_icloud(CARD);
            let found = finds(&base);
            set(&mut state.lock().unwrap());
            let why = take_out(&found[0]).unwrap_err().text;
            let state = state.lock().unwrap();
            assert_eq!(state.card, CARD);
            (why, state.log.iter().any(|l| l.starts_with("PUT")))
        };
        assert_eq!(try_with(|s| s.meddle = true), (CHANGED_SINCE.into(), true));
        assert_eq!(try_with(|s| s.ignore = true), (NOT_CONFIRMED.into(), true));
        assert!(matches!(try_with(|s| s.no_etag = true), (why, false) if why.contains("which version")));
        assert!(matches!(try_with(|s| s.cut = true), (why, false) if why.contains("whole contact")));
    }

    #[test]
    fn the_password_goes_only_to_icloud() {
        let (base, state) = fake_icloud(CARD);
        let mut find = finds(&base).remove(0);
        state.lock().unwrap().log.clear();
        for address in [base.replace("127.0.0.1", "localhost"), "https://evil.example/a.vcf".into(), "nonsense".into()] {
            find.card = address;
            assert!(take_out(&find).unwrap_err().text.contains("unexpected address"));
        }
        assert!(state.lock().unwrap().log.is_empty());
        find.card = base + "7/home/card/a.vcf";
        let refused = Editor::new("pat@icloud.com", "wrong").unwrap().take_out(&find);
        assert_eq!(refused.unwrap_err().kind, Kind::SignIn);
    }
}
