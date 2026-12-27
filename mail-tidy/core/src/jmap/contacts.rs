//! Fastmail's contacts (RFC 9610, 9553): reading them for `contacts::secrets`, and
//! changing one.

use super::*;
use crate::contacts::secrets::{Card, Field, Place};
use crate::contacts::{holds, Cards, Change, ContactChanger, Edit, CHANGED_SINCE, NOT_CONFIRMED};

const PROPERTIES: &[&str] = &["id", "name", "nicknames", "organizations", "notes", "phones", "vCardProps"];

impl Client {
    /// Names, notes, phone numbers and custom fields of every contact.
    pub fn contact_cards(&self) -> Result<Cards, Problem> {
        let account = self.contacts_account.as_ref().ok_or("This token doesn't include Contacts. Create a new one that does, then choose Sign in again in Settings.")?;
        let (found, total) = self.fetch("ContactCard", account, json!({}), json!(PROPERTIES), MAX_CONTACTS, |_, _| {})?;
        Ok(Cards { cards: found.iter().filter_map(card).collect(), cut: total > found.len() })
    }
}

fn card(v: &Value) -> Option<Card> {
    let string = |v: &Value| v.as_str().unwrap_or("").to_string();
    let each = |name: &str| v[name].as_object().into_iter().flatten();
    let parts = v["name"]["components"].as_array().into_iter().flatten().filter(|c| c["kind"] != "separator").filter_map(|c| c["value"].as_str());
    let names = [string(&v["name"]["full"]), parts.collect::<Vec<_>>().join(" ")].into_iter()
        .chain(each("nicknames").map(|(_, n)| string(&n["name"])))
        .chain(each("organizations").map(|(_, o)| string(&o["name"])));
    let mut fields = Vec::new();
    let mut name = |key: String, label: &str, text: &Value, editable: bool| {
        if !string(text).trim().is_empty() {
            fields.push(Field { place: Place::Name, key, label: label.into(), text: string(text), editable });
        }
    };
    // These repeat the name in a form that the app can't keep in step.
    let is_plain = |v: &Value| ["sortAs", "phoneticSystem", "phoneticScript"].iter().all(|k| v[k].is_null());
    let components = v["name"]["components"].as_array().map_or(&[][..], Vec::as_slice);
    let can_change = is_plain(&v["name"]) && components.iter().all(|c| c["phonetic"].is_null());
    for (i, part) in components.iter().enumerate().filter(|(_, c)| c["kind"] != "separator") {
        name(format!("part:{i}"), label(&part["kind"]), &part["value"], can_change);
    }
    if components.is_empty() {
        name("full".into(), "Name", &v["name"]["full"], can_change);
    }
    for (key, nickname) in each("nicknames") {
        name(format!("nicknames:{key}"), "Nickname", &nickname["name"], true);
    }
    for (key, company) in each("organizations") {
        name(format!("organizations:{key}"), "Company", &company["name"], is_plain(company));
    }
    for (key, note) in each("notes") {
        fields.push(Field { place: Place::Note, key: key.clone(), label: String::new(), text: string(&note["note"]), editable: true });
    }
    for (key, phone) in each("phones") {
        fields.push(Field { place: Place::Phone, key: key.clone(), label: string(&phone["label"]), text: string(&phone["number"]), editable: true });
    }
    // Written as [name, parameters, type, value]. The app doesn't know them well enough to change one.
    for (i, custom) in v["vCardProps"].as_array().into_iter().flatten().enumerate() {
        let label = string(&custom[0]).trim_start_matches("x-").replace('-', " ");
        fields.push(Field { place: Place::Custom, key: i.to_string(), label, text: string(&custom[3]), editable: false });
    }
    Some(Card { id: v["id"].as_str()?.into(), name: names.into_iter().find(|n| !n.trim().is_empty()).unwrap_or_default(), fields })
}

fn label(kind: &Value) -> &'static str {
    match kind.as_str() {
        Some("title") => "Title",
        Some("given") => "First name",
        Some("given2") => "Middle name",
        Some("surname") => "Last name",
        Some("surname2") => "Second last name",
        Some("credential" | "generation") => "Suffix",
        _ => "Name",
    }
}

/// What to send for the changes, by the path of what each replaces.
fn patch(contact: &Value, changes: &[Change]) -> Result<serde_json::Map<String, Value>, Problem> {
    const ODD_ID: &str = "Fastmail sent an unexpected id, so nothing was changed.";
    let mut patch = serde_json::Map::new();
    let mut components = contact["name"]["components"].as_array().cloned().unwrap_or_default();
    let before = components.clone();
    for change in changes {
        let new = change.new.as_ref();
        let (all, one, key) = match (change.place, change.key.split_once(':')) {
            (Place::Note, _) => ("notes", "note", change.key.as_str()),
            (Place::Phone, _) => ("phones", "number", change.key.as_str()),
            (Place::Name, Some((all @ ("nicknames" | "organizations"), key))) => (if all == "nicknames" { "nicknames" } else { "organizations" }, "name", key),
            (Place::Name, None) => {
                patch.insert("name/full".into(), json!(new));
                continue;
            }
            (Place::Name, Some(("part", i))) => {
                let part = i.parse().ok().and_then(|i: usize| components.get_mut(i)).ok_or(CHANGED_SINCE)?;
                part["value"] = json!(new);
                continue;
            }
            _ => return Err("The app can't change this part of a contact.".into()),
        };
        let key = plain(key).ok_or(ODD_ID)?;
        // A company can have departments, which stay.
        let has_more = all == "organizations" && !contact[all][key]["units"].is_null();
        match new {
            None if !has_more => patch.insert(format!("{all}/{key}"), Value::Null),
            _ => patch.insert(format!("{all}/{key}/{one}"), json!(new)),
        };
    }
    if components != before {
        // A part that goes takes the separator before it, or else the one after it.
        while let Some(at) = components.iter().position(|c| c["value"].is_null()) {
            components.remove(at);
            let is_separator = |at: usize| components.get(at).is_some_and(|c| c["kind"] == "separator");
            if let Some(at) = [at.wrapping_sub(1), at].into_iter().find(|at| is_separator(*at)) {
                components.remove(at);
            }
        }
        // `full` says the same again, and is made from these when it isn't there.
        let mut name = contact["name"].clone();
        if let Some(name) = name.as_object_mut() {
            name.remove("full");
            name.insert("components".into(), json!(components));
        }
        patch.insert("name".into(), if components.is_empty() { Value::Null } else { name });
    }
    Ok(patch)
}

/// Changes contacts, with a token of its own. `ContactCard/set` can
/// also make and delete contacts, so what is sent is built here and never passed in.
pub struct Editor(Client);

impl Editor {
    /// `address` is the account the token has to be for.
    pub fn connect(token: &str, address: &str) -> Result<Self, String> {
        Self::check(Client::open(SESSION_URL, token, false)?, address)
    }

    fn check(client: Client, address: &str) -> Result<Self, String> {
        if client.username.to_lowercase() != address {
            return Err("That token is for a different Fastmail account.".into());
        }
        if client.contacts_account.is_none() {
            return Err("That token can't use contacts. Create one that includes Contacts.".into());
        }
        if client.contacts_read_only == Some(true) {
            return Err("That token can only read contacts. Create one that isn't read-only.".into());
        }
        Ok(Editor(client))
    }

    /// The contact as it is now, and the state of all contacts, which any change moves on.
    fn look(&self, account: &str, id: &str) -> Result<(Value, String), Problem> {
        let answer = self.0.call(json!([["ContactCard/get", { "accountId": account, "ids": [id], "properties": PROPERTIES }, "g"]]))?;
        let contact = answer[0]["list"][0].clone();
        if contact.is_null() {
            return Err(Problem::new(Kind::Gone, CHANGED_SINCE));
        }
        Ok((contact, answer[0]["state"].as_str().ok_or(CHANGED_SINCE)?.to_string()))
    }
}

impl ContactChanger for Editor {
    fn change(&mut self, edit: &Edit) -> Result<Card, Problem> {
        let account = self.0.contacts_account.clone().ok_or("That token can't use contacts.")?;
        let id = plain(&edit.card).ok_or("Fastmail sent an unexpected id, so nothing was changed.")?.to_string();
        let (contact, state) = self.look(&account, &id)?;
        let expected = edit.expected(&card(&contact).ok_or(CHANGED_SINCE)?)?;
        let patch = patch(&contact, &edit.changes)?;
        let request = json!([["ContactCard/set", { "accountId": account, "ifInState": state, "update": { &id: patch } }, "c"]]);
        let answer = self.0.send(request).map_err(|e| if e.text.contains("stateMismatch") { CHANGED_SINCE.into() } else { e })?;
        if !answer[0]["updated"].as_object().is_some_and(|done| done.contains_key(&id)) {
            return Err(match answer[0]["notUpdated"][&id]["type"].as_str() {
                Some("forbidden") => "Fastmail doesn't allow that change. The contact may be shared with you by someone else.",
                Some(_) => "Fastmail didn't make the change. The contact is as it was.",
                None => NOT_CONFIRMED,
            }.into());
        }
        let (contact, _) = self.look(&account, &id).map_err(|_| NOT_CONFIRMED)?;
        card(&contact).filter(|now| holds(now, &expected)).ok_or_else(|| NOT_CONFIRMED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fake_fastmail_that;
    use super::*;
    use crate::contacts::secrets::find;
    use crate::contacts::tests::{edit_of, without};
    use std::sync::{Arc, Mutex};

    /// One contact, which changes as it is told to. `meddle` can change it before each answer.
    fn fake_contacts(read_only: bool, meddle: impl Fn(&str, &mut Value) + Send + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
        let contact = Mutex::new(json!({
            "id": "c1", "name": { "full": "", "components": [{ "kind": "given", "value": "Bank" }, { "kind": "separator", "value": " " }, { "kind": "surname", "value": "PIN" }] },
            "notes": { "n1": { "note": "Likes tea\nPassword: Sunny24" } },
            "phones": { "p1": { "number": "4821" }, "p2": { "number": "415-555-0132", "label": "home" } },
            "vCardProps": [["x-secret", {}, "text", "123-45-6789"]]
        }));
        fake_fastmail_that(true, 200, json!(read_only), "fmu1-test", move |request| {
            let (name, arguments) = (request["methodCalls"][0][0].as_str().unwrap(), &request["methodCalls"][0][1]);
            let contact = &mut *contact.lock().unwrap();
            meddle(name, contact);
            let answer = match name {
                "ContactCard/query" => return json!({ "methodResponses": [[name, { "ids": ["c1"], "total": 1 }, "q"], ["ContactCard/get", { "list": [contact] }, "g"]] }),
                "ContactCard/get" => json!({ "list": [contact], "state": contact["state"].as_str().unwrap_or("s1") }),
                _ if arguments["ifInState"] != contact["state"].as_str().unwrap_or("s1") => return json!({ "methodResponses": [["error", { "type": "stateMismatch" }, "c"]] }),
                _ => {
                    for (path, value) in arguments["update"]["c1"].as_object().unwrap() {
                        let (parent, last) = path.rsplit_once('/').map_or((String::new(), path.as_str()), |(p, l)| (format!("/{p}"), l));
                        let parent = contact.pointer_mut(&parent).unwrap().as_object_mut().unwrap();
                        if value.is_null() { parent.shift_remove(last); } else { parent.insert(last.into(), value.clone()); }
                    }
                    json!({ "updated": { "c1": null } })
                }
            };
            json!({ "methodResponses": [[name, answer, "x"]] })
        })
    }
    fn editor(url: &str) -> Editor {
        Editor::check(Client::open(url, "fmu1-test", false).unwrap(), "pat@fastmail.example").unwrap()
    }
    fn read(url: &str) -> Card {
        Client::connect_to(url, "fmu1-test").unwrap().contact_cards().unwrap().cards.remove(0)
    }
    fn change(url: &str, edit: &Edit) -> Result<Card, String> {
        editor(url).change(edit).map_err(|e| e.text)
    }
    fn sent(log: &Mutex<Vec<Value>>) -> Vec<Value> {
        std::mem::take(&mut *log.lock().unwrap()).into_iter().filter(|r| r["methodCalls"][0][0] == "ContactCard/set").collect()
    }
    fn set(patch: Value) -> Value {
        json!({ "using": [CORE, MAIL, CONTACTS], "methodCalls": [["ContactCard/set", { "accountId": "acc", "ifInState": "s1", "update": { "c1": patch } }, "c"]] })
    }

    #[test]
    fn a_contact_is_read_and_only_the_changed_fields_are_sent() {
        let (url, log) = fake_contacts(false, |_, _| {});
        let card = read(&url);
        assert_eq!(card.name, "Bank PIN");
        let fields: Vec<_> = card.fields.iter().map(|f| (f.place, f.label.as_str(), f.text.as_str(), f.editable)).collect();
        assert_eq!(fields, [
            (Place::Name, "First name", "Bank", true), (Place::Name, "Last name", "PIN", true), (Place::Note, "", "Likes tea\nPassword: Sunny24", true),
            (Place::Phone, "", "4821", true), (Place::Phone, "home", "415-555-0132", true), (Place::Custom, "secret", "123-45-6789", false),
        ]);
        assert_eq!(find(&card).iter().map(|f| f.field).collect::<Vec<_>>(), [2, 3, 5]);
        log.lock().unwrap().clear();
        let edit = without(&card, 2, "Sunny24");
        let now = change(&url, &edit).ok().unwrap();
        assert_eq!(sent(&log), [set(json!({ "notes/n1/note": "Likes tea\nPassword: " }))]);
        assert_eq!(change(&url, &edit).err().unwrap(), CHANGED_SINCE);
        assert!(change(&url, &without(&now, 5, "123-45-6789")).err().unwrap().contains("can't change"));
        assert!(sent(&log).is_empty());
        let now = change(&url, &edit_of(&now, &[(1, ""), (2, "Tea"), (3, ""), (4, "1")])).ok().unwrap();
        assert_eq!(sent(&log), [set(json!({
            "notes/n1/note": "Tea", "phones/p1": null, "phones/p2/number": "1", "name": { "components": [{ "kind": "given", "value": "Bank" }] }
        }))]);
        assert_eq!(now.fields.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Bank", "Tea", "1", "123-45-6789"]);
    }

    #[test]
    fn a_name_is_changed_whole_or_not_at_all() {
        let named = |name: Value| {
            let first = Mutex::new(true);
            fake_contacts(false, move |_, contact| if std::mem::take(&mut *first.lock().unwrap()) {
                contact["name"] = name.clone();
                contact["nicknames"] = json!({ "k1": { "name": "4821" } });
                contact["organizations"] = json!({ "o1": { "name": "Bank", "units": [{ "name": "Loans" }] } });
            })
        };
        let part = |kind: &str, value: &str| json!({ "kind": kind, "value": value });
        let (url, log) = named(json!({ "full": "Bank PIN", "isOrdered": false, "components": [part("given", "Bank"), part("surname", "PIN")] }));
        let card = read(&url);
        change(&url, &edit_of(&card, &[(1, "Card"), (2, ""), (3, "")])).ok().unwrap();
        assert_eq!(sent(&log), [set(json!({
            "name": { "isOrdered": false, "components": [part("given", "Bank"), part("surname", "Card")] }, "nicknames/k1": null, "organizations/o1/name": null
        }))]);
        let (url, log) = named(json!({ "full": "Bank PIN" }));
        change(&url, &edit_of(&read(&url), &[(0, "Bank")])).ok().unwrap();
        assert_eq!(sent(&log), [set(json!({ "name/full": "Bank" }))]);
        let (url, _) = named(json!({ "components": [part("given", "Bank")], "sortAs": { "given": "Bank" } }));
        assert!(!read(&url).fields[0].editable);
    }

    #[test]
    fn a_contact_that_changed_stays_as_it_is() {
        let (url, _) = fake_contacts(false, |name, contact| if name == "ContactCard/set" { contact["state"] = json!("s2") });
        let card = read(&url);
        assert_eq!(change(&url, &without(&card, 2, "Sunny24")).err().unwrap(), CHANGED_SINCE);
        assert_eq!(read(&url).fields[2].text, card.fields[2].text);
        // A change that isn't there afterwards doesn't count as made.
        let (url, _) = fake_contacts(false, |_, contact| contact["notes"]["n1"]["note"] = json!("Likes tea\nPassword: Sunny24"));
        assert_eq!(change(&url, &without(&read(&url), 2, "Sunny24")).err().unwrap(), NOT_CONFIRMED);
    }

    #[test]
    fn only_a_token_that_can_change_these_contacts_is_accepted() {
        let refused = |url: &str, address: &str| Editor::check(Client::open(url, "fmu1-test", false).unwrap(), address).err().unwrap();
        assert!(refused(&fake_contacts(true, |_, _| {}).0, "pat@fastmail.example").contains("only read"));
        assert!(refused(&fake_contacts(false, |_, _| {}).0, "other@fastmail.example").contains("different"));
        let (url, _) = fake_fastmail_that(false, 200, json!(false), "fmu1-test", |_| json!({}));
        assert!(refused(&url, "pat@fastmail.example").contains("includes Contacts"));
        assert!(Client::connect_to(&url, "fmu1-test").unwrap().contact_cards().is_err());
    }
}
