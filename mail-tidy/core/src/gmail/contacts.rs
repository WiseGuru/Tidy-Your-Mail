//! Google's contacts: reading them for `contacts::secrets`, and changing one.

use super::*;
use crate::contacts::secrets::{Card, Field, Place};
use crate::contacts::{holds, Cards, Change, ContactChanger, Edit, CHANGED_SINCE, NOT_CONFIRMED};
use crate::problem::Kind;

const WHOSE: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const FIELDS: &str = "names,nicknames,organizations,biographies,phoneNumbers,userDefined";
/// What the person wrote themselves, and not what others say in their own profiles.
const OWN: (&str, &str) = ("sources", "READ_SOURCE_TYPE_CONTACT");

impl Client {
    /// Names, notes, phone numbers and custom fields of every contact.
    pub fn contact_cards(&mut self) -> Result<Cards, Problem> {
        let url = format!("{}/connections", self.session.endpoints.people);
        let (mut all, mut page) = (Cards::default(), String::new());
        for _ in 0..MAX_CONTACT_PAGES {
            let mut q = vec![("personFields", FIELDS), OWN, ("pageSize", "1000")];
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

/// The parts of a name that a person writes, in the order they are shown.
const PARTS: [(&str, &str); 5] = [("honorificPrefix", "Title"), ("givenName", "First name"), ("middleName", "Middle name"), ("familyName", "Last name"), ("honorificSuffix", "Suffix")];
/// Forms of the name that Google makes from its parts.
const MADE_BY_GOOGLE: [&str; 3] = ["displayName", "displayNameLastFirst", "unstructuredName"];

/// Everything a contact holds, with Google's name for the kind of field, which one
/// of its kind it is, and where its text is: the key is `kind:which:text`.
fn card(person: &Value) -> Option<Card> {
    let string = |v: &Value| v.as_str().unwrap_or("").to_string();
    let each = |kind: &'static str| person[kind].as_array().into_iter().flatten().enumerate();
    let mut fields = Vec::new();
    let mut add = |place, key: String, label: &str, text: &Value, editable| fields.push(Field { place, key, label: label.into(), text: string(text), editable });
    let has = |v: &Value| !string(v).trim().is_empty();
    for (i, name) in each("names") {
        let has_phonetic = name.as_object().into_iter().flatten().any(|(key, _)| key.starts_with("phonetic"));
        let parts = || PARTS.into_iter().filter(|(part, _)| has(&name[part]));
        parts().for_each(|(part, label)| add(Place::Name, format!("names:{i}:{part}"), label, &name[part], !has_phonetic));
        if parts().next().is_none() && has(&name["displayName"]) {
            add(Place::Name, format!("names:{i}:displayName"), "Name", &name["displayName"], false);
        }
    }
    for (kind, text, label) in [("nicknames", "value", "Nickname"), ("organizations", "name", "Company")] {
        each(kind).filter(|(_, v)| has(&v[text])).for_each(|(i, v)| add(Place::Name, format!("{kind}:{i}:{text}"), label, &v[text], v["phoneticName"].is_null()));
    }
    for (place, kind, label) in [(Place::Note, "biographies", ""), (Place::Phone, "phoneNumbers", "type"), (Place::Custom, "userDefined", "key")] {
        each(kind).for_each(|(i, v)| add(place, format!("{kind}:{i}:value"), &string(&v[label]), &v["value"], v["contentType"] != "TEXT_HTML"));
    }
    let called = each("names").map(|(_, n)| &n["displayName"]).chain(each("nicknames").map(|(_, n)| &n["value"])).chain(each("organizations").map(|(_, o)| &o["name"]));
    let name = called.map(string).find(|n| !n.trim().is_empty()).unwrap_or_default();
    Some(Card { id: person["resourceName"].as_str()?.into(), name, fields })
}

/// Every entry of each kind that changes, as it will be. Google replaces them all,
/// so the others go back as they came.
fn changed(person: &Value, changes: &[Change]) -> Option<BTreeMap<String, Value>> {
    let mut kinds: BTreeMap<String, Value> = BTreeMap::new();
    for change in changes {
        let mut key = change.key.split(':');
        let (kind, at, text) = (key.next()?, key.next()?.parse::<usize>().ok()?, key.next()?);
        let entry = kinds.entry(kind.into()).or_insert_with(|| person[kind].clone()).get_mut(at)?;
        let entry = entry.as_object_mut()?;
        if kind == "names" {
            MADE_BY_GOOGLE.iter().for_each(|made| _ = entry.remove(*made));
        }
        match &change.new {
            Some(new) => _ = entry.insert(text.into(), json!(new)),
            None => _ = entry.remove(text),
        }
    }
    for (kind, entries) in &mut kinds {
        // An entry goes when nothing is left that a person wrote. A company can have more than its name.
        let keeps = |entry: &Value| match kind.as_str() {
            "names" => PARTS.iter().any(|(part, _)| entry[part].is_string()),
            "organizations" => entry.as_object().is_some_and(|o| o.keys().any(|k| !["metadata", "type", "formattedType", "current"].contains(&k.as_str()))),
            _ => entry["value"].is_string(),
        };
        entries.as_array_mut()?.retain(keeps);
    }
    Some(kinds)
}

/// Changes contacts, with a sign-in of its own. That sign-in can also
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
    fn change(&mut self, edit: &Edit) -> Result<Card, Problem> {
        let id = edit.card.strip_prefix("people/").and_then(plain).ok_or("Google sent an unexpected id, so nothing was changed.")?;
        let base = self.0.endpoints.people.trim_end_matches("/me").to_string();
        let person = self.0.get(&format!("{base}/{id}"), &[("personFields", &format!("{FIELDS},metadata")), OWN])?;
        let person = person.ok_or_else(|| Problem::new(Kind::Gone, CHANGED_SINCE))?;
        let expected = edit.expected(&card(&person).ok_or(CHANGED_SINCE)?)?;
        let kinds = changed(&person, &edit.changes).ok_or("The app can't change this part of a contact.")?;

        // Its etag is how Google notices a change made in between.
        let source = person["metadata"]["sources"].as_array().into_iter().flatten().find(|s| s["type"] == "CONTACT" && s["etag"].is_string()).ok_or(CHANGED_SINCE)?;
        let mask = kinds.keys().map(String::as_str).collect::<Vec<_>>().join(",");
        let mut body = json!({ "resourceName": edit.card, "etag": person["etag"], "metadata": { "sources": [source] } });
        for (kind, entries) in kinds {
            body[kind] = entries;
        }
        let url = Url::parse_with_params(&format!("{base}/{id}:updateContact"), [("updatePersonFields", mask.as_str()), ("personFields", FIELDS), OWN]).map_err(|e| e.to_string())?;
        let answer = self.0.send(url, Some((Method::PATCH, &body))).map_err(|e| if e == OUT_OF_DATE { CHANGED_SINCE.to_string() } else { e })?;

        // The answer holds the contact as it is now. Reading it again could still give the old one.
        let answer = answer.ok_or_else(|| Problem::new(Kind::Gone, CHANGED_SINCE))?;
        card(&answer).filter(|now| holds(now, &expected)).ok_or_else(|| NOT_CONFIRMED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::secrets::find;
    use crate::contacts::tests::{edit_of, without};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<(String, Value)>>>;

    fn person() -> Value {
        let mark = json!({ "primary": true, "source": { "type": "CONTACT", "id": "9" } });
        json!({
            "resourceName": "people/c9", "etag": "%E1", "metadata": { "sources": [{ "type": "PROFILE", "etag": "#p" }, { "type": "CONTACT", "id": "9", "etag": "#e1" }] },
            "names": [{ "displayName": "Nora Whitfield", "displayNameLastFirst": "Whitfield, Nora", "unstructuredName": "Nora Whitfield", "givenName": "Nora", "familyName": "Whitfield" }],
            "organizations": [{ "name": "Tea Shop", "title": "Owner" }],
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
    fn read(e: &Endpoints) -> Card {
        let e = Endpoints { token: e.token.clone(), gmail: e.gmail.clone(), people: e.people.clone() };
        let mut client = Client::connect_to(e, 1e9, google::test_credentials(), |_| "/dev/null/x".into()).unwrap();
        client.contact_cards().unwrap().cards.remove(0)
    }

    #[test]
    fn everything_beside_what_changed_is_sent_back() {
        let (e, whose, log) = fake_people(person(), false, false);
        let card = read(&e);
        let found: Vec<_> = find(&card).iter().map(|f| (card.fields[f.field].place, f.field)).collect();
        assert_eq!((card.name.as_str(), found), ("Nora Whitfield", vec![(Place::Note, 3), (Place::Phone, 5), (Place::Custom, 7)]));
        let mut editor = Editor::check(session(&e), &whose, "me@gmail.example").unwrap();
        let sent = |fields: &str, entries: Value| {
            let all = FIELDS.replace(',', "%2C");
            let address = format!("PATCH /people/c9:updateContact?updatePersonFields={}&personFields={all}&sources=READ_SOURCE_TYPE_CONTACT", fields.replace(',', "%2C"));
            let mut body = json!({ "resourceName": "people/c9", "etag": "%E1", "metadata": { "sources": [{ "type": "CONTACT", "id": "9", "etag": "#e1" }] } });
            body.as_object_mut().unwrap().extend(entries.as_object().unwrap().clone());
            (address, body)
        };
        let p = person();
        let mut note = p["biographies"].clone();
        note[0]["value"] = json!("Tea.\nPIN: ");
        let edit = without(&card, 3, "4821");
        let now = editor.change(&edit).ok().unwrap();
        // Several fields go in one request, and one that goes doesn't move the others.
        let now = editor.change(&edit_of(&now, &[(1, ""), (2, ""), (4, ""), (5, "1"), (7, "")])).ok().unwrap();
        let patches: Vec<_> = log.lock().unwrap().iter().filter(|(asked, _)| !asked.starts_with("GET") && !asked.contains("/token")).cloned().collect();
        let mut phones = p["phoneNumbers"].clone();
        phones.as_array_mut().unwrap().remove(0);
        phones[0]["value"] = json!("1");
        assert_eq!(patches, [
            sent("biographies", json!({ "biographies": note })),
            sent("names,organizations,phoneNumbers,userDefined", json!({ "names": [{ "givenName": "Nora" }], "organizations": [{ "title": "Owner" }], "phoneNumbers": phones, "userDefined": [] })),
        ]);
        assert_eq!(now.fields.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Nora", "Tea.\nPIN: ", "1", "+1 415 555 0133"]);
        assert_eq!(editor.change(&edit).err().unwrap().text, CHANGED_SINCE);
    }

    #[test]
    fn a_contact_that_changed_or_did_not_change_is_reported() {
        for (stale, keeps, why) in [(true, false, CHANGED_SINCE), (false, true, NOT_CONFIRMED)] {
            let (e, whose, _) = fake_people(person(), stale, keeps);
            let mut editor = Editor::check(session(&e), &whose, "me@gmail.example").unwrap();
            assert_eq!(editor.change(&without(&read(&e), 3, "4821")).err().unwrap().text, why);
        }
        let mut odd = person();
        odd["biographies"][0]["contentType"] = json!("TEXT_HTML");
        odd["names"][0]["phoneticGivenName"] = json!("Nora");
        let card = read(&fake_people(odd, false, false).0);
        assert_eq!(card.fields.iter().filter(|f| !f.editable).map(|f| f.label.as_str()).collect::<Vec<_>>(), ["First name", "Last name", ""]);
    }

    #[test]
    fn a_sign_in_for_another_account_is_refused() {
        let (e, whose, _) = fake_people(person(), false, false);
        assert!(Editor::check(session(&e), &whose, "other@gmail.example").err().unwrap().contains("different Google account"));
    }
}
