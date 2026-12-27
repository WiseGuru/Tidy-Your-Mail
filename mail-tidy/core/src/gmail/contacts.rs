//! Google's contacts: reading them for `contacts::secrets`, and taking a secret
//! out of one.

use super::*;
use crate::contacts::secrets::{Card, Field, Find, Place};
use crate::contacts::{Cards, ContactChanger, CHANGED_SINCE, NOT_CONFIRMED};
use crate::problem::Kind;

const WHOSE: &str = "https://openidconnect.googleapis.com/v1/userinfo";
/// What the person wrote themselves, and not what others say in their own profiles.
const OWN: (&str, &str) = ("sources", "READ_SOURCE_TYPE_CONTACT");

impl Client {
    /// Names, notes, phone numbers and custom fields of every contact.
    pub fn contact_cards(&mut self) -> Result<Cards, Problem> {
        let url = format!("{}/connections", self.session.endpoints.people);
        let (mut all, mut page) = (Cards::default(), String::new());
        for _ in 0..MAX_CONTACT_PAGES {
            let mut q = vec![("personFields", "names,nicknames,organizations,biographies,phoneNumbers,userDefined"), OWN, ("pageSize", "1000")];
            if !page.is_empty() {
                q.push(("pageToken", &page));
            }
            let answer = self.session.get(&url, &q)?.unwrap_or(Value::Null);
            all.cards.extend(answer["connections"].as_array().into_iter().flatten().filter_map(card));
            page = answer["nextPageToken"].as_str().unwrap_or("").to_string();
            if page.is_empty() {
                return Ok(all);
            }
        }
        all.cut = true;
        Ok(all)
    }
}

/// Google's name for a kind of field, and for the text and the label in it.
fn names(place: Place) -> Option<(&'static str, &'static str, &'static str)> {
    match place {
        Place::Note => Some(("biographies", "value", "")),
        Place::Phone => Some(("phoneNumbers", "value", "type")),
        Place::Custom => Some(("userDefined", "value", "key")),
        Place::Name => None,
    }
}

fn card(person: &Value) -> Option<Card> {
    let each = |name: &str| person[name].as_array().into_iter().flatten();
    let string = |v: &Value| v.as_str().unwrap_or("").to_string();
    let called = each("names").map(|n| string(&n["displayName"])).chain(each("nicknames").map(|n| string(&n["value"]))).chain(each("organizations").map(|o| string(&o["name"])));
    let mut fields = Vec::new();
    for place in [Place::Note, Place::Phone, Place::Custom] {
        let Some((all, text, label)) = names(place) else { continue };
        for (i, entry) in each(all).enumerate() {
            let removable = entry["contentType"] != "TEXT_HTML";
            fields.push(Field { place, key: i.to_string(), label: string(&entry[label]), text: string(&entry[text]), removable });
        }
    }
    let name = called.into_iter().find(|n| !n.trim().is_empty()).unwrap_or_default();
    Some(Card { id: person["resourceName"].as_str()?.into(), name, fields })
}

/// Takes secrets out of contacts, with a sign-in of its own. That sign-in can also
/// make and delete contacts, so what is sent is built here and never passed in.
pub struct Editor(Session);

impl Editor {
    /// `address` is the account the sign-in has to be for.
    pub fn connect(credentials: Credentials, address: &str) -> Result<Self, String> {
        Self::check(Session::open(Endpoints::google(), UNITS_PER_MINUTE, credentials)?, WHOSE, address)
    }

    fn check(mut session: Session, whose: &str, address: &str) -> Result<Self, String> {
        let owner = session.get(whose, &[])?.unwrap_or(Value::Null);
        if owner["email"].as_str().unwrap_or("").to_lowercase() != address {
            return Err(format!("That sign-in was for a different Google account. Try again and choose {address}."));
        }
        Ok(Editor(session))
    }
}

impl ContactChanger for Editor {
    fn take_out(&mut self, find: &Find) -> Result<(), Problem> {
        let (all, text, _) = names(find.place()).ok_or("The app can't change this part of a contact.")?;
        let id = find.card.strip_prefix("people/").and_then(plain).ok_or("Google sent an unexpected id, so nothing was changed.")?;
        let base = self.0.endpoints.people.trim_end_matches("/me").to_string();
        let person = self.0.get(&format!("{base}/{id}"), &[("personFields", &format!("{all},metadata")), OWN])?;
        let person = person.ok_or_else(|| Problem::new(Kind::Gone, CHANGED_SINCE))?;

        let mut entries = person[all].as_array().cloned().unwrap_or_default();
        let at: usize = find.field.key.parse().map_err(|_| CHANGED_SINCE)?;
        let entry = entries.get_mut(at).filter(|e| e[text] == find.field.text.as_str()).ok_or(CHANGED_SINCE)?;
        match find.rest() {
            Some(rest) => entry[text] = json!(rest),
            None => _ = entries.remove(at),
        }
        // Its etag is how Google notices a change made in between.
        let source = person["metadata"]["sources"].as_array().into_iter().flatten().find(|s| s["type"] == "CONTACT" && s["etag"].is_string()).ok_or(CHANGED_SINCE)?;
        // Google replaces every entry of this kind, so the others go back as they came.
        let body = json!({ "resourceName": find.card, "etag": person["etag"], "metadata": { "sources": [source] }, all: entries });
        let url = Url::parse_with_params(&format!("{base}/{id}:updateContact"), [("updatePersonFields", all), ("personFields", all), OWN]).map_err(|e| e.to_string())?;
        let answer = self.0.send(url, Some((Method::PATCH, &body))).map_err(|e| if e == OUT_OF_DATE { CHANGED_SINCE.to_string() } else { e })?;

        // The answer holds the contact as it is now. Reading it again could still give the old one.
        let texts = |entries: &[Value]| entries.iter().map(|e| e[text].clone()).collect::<Vec<_>>();
        let answer = answer.ok_or_else(|| Problem::new(Kind::Gone, CHANGED_SINCE))?;
        if !answer["resourceName"].is_string() || texts(answer[all].as_array().map_or(&[], Vec::as_slice)) != texts(&entries) {
            return Err(NOT_CONFIRMED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::secrets::find;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<(String, Value)>>>;

    fn person() -> Value {
        let mark = json!({ "primary": true, "source": { "type": "CONTACT", "id": "9" } });
        json!({
            "resourceName": "people/c9", "etag": "%E1", "metadata": { "sources": [{ "type": "PROFILE", "etag": "#p" }, { "type": "CONTACT", "id": "9", "etag": "#e1" }] },
            "names": [{ "displayName": "Nora Whitfield" }],
            "biographies": [{ "metadata": mark, "value": "Tea.\nPIN: 4821", "contentType": "TEXT_PLAIN" }],
            "phoneNumbers": [{ "metadata": mark, "value": "415-555-0132", "type": "home" }, { "value": "123-45-6789", "type": "Mom SSN" }, { "value": "+1 415 555 0133", "canonicalForm": "+14155550133" }],
            "userDefined": [{ "key": "Password", "value": "sunshine" }]
        })
    }

    /// One contact, which changes as it is told to.
    fn fake_people(contact: Value, stale: bool, keeps: bool) -> (Endpoints, String, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log: Log = Default::default();
        let (seen, mut contact) = (log.clone(), contact);
        std::thread::spawn(move || {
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
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                let sent: Value = serde_json::from_slice(&sent).unwrap_or(Value::Null);
                let asked = first.trim_end_matches(" HTTP/1.1\r\n").to_string();
                seen.lock().unwrap().push((asked.clone(), sent.clone()));
                let (status, answer) = match asked.split(['?', ' ']).nth(1).unwrap() {
                    "/token" => (200, json!({ "access_token": "a", "expires_in": 3600 })),
                    "/whose" => (200, json!({ "email": "Me@Gmail.example" })),
                    "/g/profile" => (200, json!({ "emailAddress": "Me@Gmail.example" })),
                    "/people/me/connections" => (200, json!({ "connections": [contact] })),
                    "/people/c9" => (200, contact.clone()),
                    _ if stale => (400, json!({ "error": { "status": "FAILED_PRECONDITION" } })),
                    _ => {
                        for (key, value) in sent.as_object().unwrap().iter().filter(|(_, v)| !keeps && v.is_array()) {
                            contact[key] = value.clone();
                        }
                        (200, contact.clone())
                    }
                };
                let text = answer.to_string();
                write!(stream, "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
            }
        });
        let at = |path: &str| format!("{base}{path}");
        (Endpoints { token: at("/token"), gmail: at("/g"), people: at("/people/me") }, at("/whose"), log)
    }
    fn session(e: &Endpoints) -> Session {
        let e = Endpoints { token: e.token.clone(), gmail: e.gmail.clone(), people: e.people.clone() };
        Session::open(e, 1e9, google::test_credentials()).unwrap()
    }
    fn finds(e: &Endpoints) -> Vec<Find> {
        let e = Endpoints { token: e.token.clone(), gmail: e.gmail.clone(), people: e.people.clone() };
        let mut client = Client::connect_to(e, 1e9, google::test_credentials(), |_| "/dev/null/x".into()).unwrap();
        client.contact_cards().unwrap().cards.iter().flat_map(find).collect()
    }

    #[test]
    fn a_secret_goes_and_everything_beside_it_is_sent_back() {
        let (e, whose, log) = fake_people(person(), false, false);
        let found = finds(&e);
        assert_eq!(found.iter().map(|f| (f.place(), f.value())).collect::<Vec<_>>(), [(Place::Note, "4821"), (Place::Phone, "123-45-6789"), (Place::Custom, "sunshine")]);
        let mut editor = Editor::check(session(&e), &whose, "me@gmail.example").unwrap();
        for find in &found {
            editor.take_out(find).unwrap();
        }
        let patches: Vec<_> = log.lock().unwrap().iter().filter(|(asked, _)| !asked.starts_with("GET") && !asked.contains("/token")).cloned().collect();
        let sent = |field: &str, entries: Value| {
            let address = format!("PATCH /people/c9:updateContact?updatePersonFields={field}&personFields={field}&sources=READ_SOURCE_TYPE_CONTACT");
            (address, json!({ "resourceName": "people/c9", "etag": "%E1", "metadata": { "sources": [{ "type": "CONTACT", "id": "9", "etag": "#e1" }] }, field: entries }))
        };
        let p = person();
        let mut note = p["biographies"].clone();
        note[0]["value"] = json!("Tea.\nPIN: ");
        assert_eq!(patches, [sent("biographies", note), sent("phoneNumbers", json!([p["phoneNumbers"][0], p["phoneNumbers"][2]])), sent("userDefined", json!([]))]);
        assert!(finds(&e).is_empty());
        assert_eq!(editor.take_out(&found[0]).unwrap_err().text, CHANGED_SINCE);
    }

    #[test]
    fn a_contact_that_changed_or_did_not_change_is_reported() {
        for (stale, keeps, why) in [(true, false, CHANGED_SINCE), (false, true, NOT_CONFIRMED)] {
            let (e, whose, _) = fake_people(person(), stale, keeps);
            let mut editor = Editor::check(session(&e), &whose, "me@gmail.example").unwrap();
            assert_eq!(editor.take_out(&finds(&e)[0]).unwrap_err().text, why);
        }
        let mut html = person();
        html["biographies"][0]["contentType"] = json!("TEXT_HTML");
        assert!(!finds(&fake_people(html, false, false).0)[0].shown().removable);
    }

    #[test]
    fn a_sign_in_for_another_account_is_refused() {
        let (e, whose, _) = fake_people(person(), false, false);
        assert!(Editor::check(session(&e), &whose, "other@gmail.example").err().unwrap().contains("different Google account"));
    }
}
