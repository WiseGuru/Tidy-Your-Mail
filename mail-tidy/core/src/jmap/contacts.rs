//! Fastmail's contacts (RFC 9610, 9553): reading them for `contacts::secrets`, and
//! taking a secret out of one.

use super::*;
use crate::contacts::secrets::{Card, Field, Find, Place};
use crate::contacts::{Cards, ContactChanger, CHANGED_SINCE, NOT_CONFIRMED};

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
    for (key, note) in each("notes") {
        fields.push(Field { place: Place::Note, key: key.clone(), label: String::new(), text: string(&note["note"]), removable: true });
    }
    for (key, phone) in each("phones") {
        fields.push(Field { place: Place::Phone, key: key.clone(), label: string(&phone["label"]), text: string(&phone["number"]), removable: true });
    }
    // Written as [name, parameters, type, value]. The app doesn't know them well enough to change one.
    for (i, custom) in v["vCardProps"].as_array().into_iter().flatten().enumerate() {
        let label = string(&custom[0]).trim_start_matches("x-").replace('-', " ");
        fields.push(Field { place: Place::Custom, key: i.to_string(), label, text: string(&custom[3]), removable: false });
    }
    Some(Card { id: v["id"].as_str()?.into(), name: names.into_iter().find(|n| !n.trim().is_empty()).unwrap_or_default(), fields })
}

/// Takes secrets out of contacts, with a token of its own. `ContactCard/set` can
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
        let answer = self.0.call(json!([["ContactCard/get", { "accountId": account, "ids": [id], "properties": ["id", "notes", "phones"] }, "g"]]))?;
        let contact = answer[0]["list"][0].clone();
        if contact.is_null() {
            return Err(Problem::new(Kind::Gone, CHANGED_SINCE));
        }
        Ok((contact, answer[0]["state"].as_str().ok_or(CHANGED_SINCE)?.to_string()))
    }
}

impl ContactChanger for Editor {
    fn take_out(&mut self, find: &Find) -> Result<(), Problem> {
        let (all, one) = match find.place() {
            Place::Note => ("notes", "note"),
            Place::Phone => ("phones", "number"),
            _ => return Err("The app can't change this part of a contact.".into()),
        };
        let account = self.0.contacts_account.clone().ok_or("That token can't use contacts.")?;
        let checked = |id: &str| plain(id).map(str::to_string).ok_or("Fastmail sent an unexpected id, so nothing was changed.");
        let (id, key) = (checked(&find.card)?, checked(&find.field.key)?);
        let (contact, state) = self.look(&account, &id)?;
        if contact[all][&key][one] != find.field.text.as_str() {
            return Err(CHANGED_SINCE.into());
        }
        let rest = find.rest();
        let patch = match &rest {
            Some(rest) => json!({ format!("{all}/{key}/{one}"): rest }),
            None => json!({ format!("{all}/{key}"): null }),
        };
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
        if contact[all][&key][one].as_str() != rest.as_deref() {
            return Err(NOT_CONFIRMED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fake_fastmail_that;
    use super::*;
    use crate::contacts::secrets::find;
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
                        let (parent, last) = path.rsplit_once('/').unwrap();
                        let parent = contact.pointer_mut(&format!("/{parent}")).unwrap().as_object_mut().unwrap();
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
    fn finds(url: &str) -> Vec<Find> {
        Client::connect_to(url, "fmu1-test").unwrap().contact_cards().unwrap().cards.iter().flat_map(find).collect()
    }

    #[test]
    fn secrets_are_found_and_taken_out_one_at_a_time() {
        let (url, log) = fake_contacts(false, |_, _| {});
        let found = finds(&url);
        let places: Vec<_> = found.iter().map(|f| (f.place(), f.value(), f.shown().contact, f.shown().removable)).collect();
        assert_eq!(places, [
            (Place::Note, "Sunny24", "Bank PIN".to_string(), true), (Place::Phone, "4821", "Bank PIN".into(), true), (Place::Custom, "123-45-6789", "Bank PIN".into(), false),
        ]);
        log.lock().unwrap().clear();
        editor(&url).take_out(&found[0]).unwrap();
        editor(&url).take_out(&found[1]).unwrap();
        assert!(editor(&url).take_out(&found[2]).is_err());
        let sets: Vec<Value> = log.lock().unwrap().iter().filter(|r| r["methodCalls"][0][0] == "ContactCard/set").cloned().collect();
        let set = |patch: Value| json!({ "using": [CORE, MAIL, CONTACTS], "methodCalls": [["ContactCard/set", { "accountId": "acc", "ifInState": "s1", "update": { "c1": patch } }, "c"]] });
        assert_eq!(sets, [set(json!({ "notes/n1/note": "Likes tea\nPassword: " })), set(json!({ "phones/p1": null }))]);
        assert!(finds(&url).iter().all(|f| f.place() == Place::Custom));
        // It is gone, so there is nothing left to do.
        assert_eq!(editor(&url).take_out(&found[0]).unwrap_err().text, CHANGED_SINCE);
    }

    #[test]
    fn a_contact_that_changed_stays_as_it_is() {
        let (url, _) = fake_contacts(false, |name, contact| if name == "ContactCard/set" { contact["state"] = json!("s2") });
        let found = finds(&url);
        assert_eq!(editor(&url).take_out(&found[0]).unwrap_err().text, CHANGED_SINCE);
        assert_eq!(finds(&url).len(), 3);
        // A change that isn't there afterwards doesn't count as made.
        let (url, _) = fake_contacts(false, |_, contact| contact["notes"]["n1"]["note"] = json!("Likes tea\nPassword: Sunny24"));
        assert_eq!(editor(&url).take_out(&finds(&url)[0]).unwrap_err().text, NOT_CONFIRMED);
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
