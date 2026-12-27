use super::*;
use crate::filing::Service;
use crate::jmap::tests::serve;
use crate::phone::tests::Held;
use crate::phone::tidy::{put_back, tidy, To};
use serde_json::Map;
use std::sync::{Arc, Mutex};

/// A stand-in for Fastmail that keeps mail and knows what changed since when.
#[derive(Default)]
struct Server {
    mail: Vec<Value>,
    /// What was created, updated and destroyed, in order. The state is how many there were.
    log: Vec<(&'static str, String)>,
    /// Changes before this one are forgotten.
    forgotten: usize,
    asked: Vec<String>,
}
type Shared = Arc<Mutex<Server>>;

impl Server {
    fn deliver(&mut self, id: &str, folder: &str, days: i64) {
        self.mail.push(json!({
            "id": id, "threadId": "T1", "from": [{ "name": "A", "email": "a@sender.example" }], "to": [{ "email": format!("{id}@friend.example") }],
            "subject": id, "preview": "Hello", "receivedAt": (Utc::now() - Duration::days(days)).to_rfc3339(), "keywords": {}, "mailboxIds": { folder: true },
            "header:Authentication-Results:asRaw:all": [], "header:List-Unsubscribe:asRaw": null, "header:List-Id:asRaw": null,
            "htmlBody": [{ "partId": "1", "type": "text/html" }], "bodyValues": { "1": { "value": "<p>Hello</p>" } },
            "attachments": [{ "partId": "2", "type": "application/pdf", "name": "bill.pdf", "blobId": "G2", "size": 5, "cid": null }],
            "headers": [{ "name": "Subject", "value": id }],
        }));
        self.log.push(("created", id.into()));
    }
    fn change(&mut self, id: &str, change: impl FnOnce(&mut Value)) {
        change(self.mail.iter_mut().find(|m| m["id"] == id).unwrap());
        self.log.push(("updated", id.into()));
    }
    fn destroy(&mut self, id: &str) {
        self.mail.retain(|m| m["id"] != id);
        self.log.push(("destroyed", id.into()));
    }

    fn answer(&mut self, method: &str, a: &Value) -> Value {
        self.asked.push(method.into());
        match method {
            "Mailbox/get" => {
                let all = [["in", "Inbox", "inbox"], ["ar", "Archive", "archive"], ["se", "Sent", "sent"], ["tr", "Trash", "trash"], ["sp", "Spam", "junk"], ["b", "Bills", ""]];
                let all = all.map(|[id, name, role]| json!({ "id": id, "name": name, "parentId": null, "role": Some(role).filter(|r| !r.is_empty()) }));
                json!({ "list": all })
            }
            "Email/query" => {
                let inside = |m: &Value, folder: &Value| !m["mailboxIds"][folder.as_str().unwrap()].is_null();
                let f = &a["filter"];
                let mut found: Vec<&Value> = self.mail.iter().filter(|m| {
                    f["inMailbox"].is_null() || inside(m, &f["inMailbox"])
                }).filter(|m| {
                    let skip = f["inMailboxOtherThan"].as_array().cloned().unwrap_or_default();
                    skip.is_empty() || m["mailboxIds"].as_object().unwrap().keys().any(|id| !skip.iter().any(|s| s == id))
                }).filter(|m| f["text"].is_null() || m["subject"].as_str().unwrap().contains(f["text"].as_str().unwrap())).collect();
                found.sort_by_key(|m| std::cmp::Reverse(m["receivedAt"].as_str().unwrap().to_string()));
                let (from, most) = (a["position"].as_u64().unwrap() as usize, a["limit"].as_u64().unwrap() as usize);
                json!({ "ids": found.iter().skip(from).take(most).map(|m| m["id"].clone()).collect::<Vec<_>>(), "total": found.len() })
            }
            "Email/get" => {
                let ids = a["ids"].as_array().cloned().unwrap_or_default();
                let wanted = |m: &&Value| ids.contains(&m["id"]);
                let gone: Vec<&Value> = ids.iter().filter(|id| !self.mail.iter().any(|m| m["id"] == **id)).collect();
                json!({ "state": self.log.len().to_string(), "list": self.mail.iter().filter(wanted).collect::<Vec<_>>(), "notFound": gone })
            }
            "Email/changes" => {
                let since: usize = a["sinceState"].as_str().unwrap().parse().unwrap();
                if since < self.forgotten {
                    return json!({ "error": "cannotCalculateChanges" });
                }
                let some: Vec<_> = self.log[since..].iter().take(2).collect();
                let of = |kind: &str| some.iter().filter(|(k, _)| *k == kind).map(|(_, id)| id.clone()).collect::<Vec<_>>();
                let now = since + some.len();
                json!({ "created": of("created"), "updated": of("updated"), "destroyed": of("destroyed"), "newState": now.to_string(), "hasMoreChanges": now < self.log.len() })
            }
            "ContactCard/query" => json!({ "ids": ["c"], "total": 1 }),
            "ContactCard/get" => json!({ "list": [{ "id": "c", "emails": { "e": { "address": "Nora@family.example" } } }] }),
            "Email/set" => {
                let (id, patch) = a["update"].as_object().unwrap().iter().next().unwrap();
                let (id, patch): (String, Map<String, Value>) = (id.clone(), patch.as_object().unwrap().clone());
                self.change(&id, |m| {
                    for (path, value) in patch {
                        let (field, key) = path.split_once('/').unwrap();
                        let field = m[field].as_object_mut().unwrap();
                        if value.is_null() { _ = field.remove(key) } else { _ = field.insert(key.into(), value) }
                    }
                });
                json!({ "updated": { id: null } })
            }
            _ => panic!("{method}"),
        }
    }
}

fn service(server: Server) -> (Shared, String) {
    let shared: Shared = Arc::new(Mutex::new(server));
    let held = shared.clone();
    let address = serve(move |method, arguments| held.lock().unwrap().answer(method, arguments));
    (shared, address)
}
fn ordinary() -> Server {
    let mut server = Server::default();
    for (id, folder, days) in [("one", "in", 3), ("two", "in", 2), ("old", "ar", 40), ("gone", "tr", 1), ("prize", "sp", 1), ("bill", "b", 9), ("ann", "se", 5)] {
        server.deliver(id, folder, days);
    }
    server
}
fn connect(address: &str) -> Mail {
    Mail(Client::connect_to(address, "token").unwrap())
}
fn synced(mail: &mut Mail) -> Held {
    let mut held = Held::default();
    mail.sync(&mut held).unwrap();
    held
}

#[test]
fn the_first_sync_reads_everything() {
    let (server, address) = service(ordinary());
    let held = synced(&mut connect(&address));
    for (folder, inside) in [("Inbox", &["one", "two"][..]), ("Archive", &["old"]), ("Trash", &["gone"]), ("Spam", &["prize"]), ("Bills", &["bill"]), ("Sent", &[])] {
        assert_eq!(held.inside(folder), inside, "{folder}");
    }
    assert!(held.written_to.contains(&"ann@friend.example".to_string()) && !held.written_to.contains(&"one@friend.example".to_string()));
    assert_eq!(held.contacts, ["nora@family.example"]);
    assert!(server.lock().unwrap().asked.iter().all(|m| m != "Email/set"));
}

#[test]
fn later_syncs_follow_the_changes() {
    let (server, address) = service(ordinary());
    let mut mail = connect(&address);
    let mut held = synced(&mut mail);
    {
        let mut server = server.lock().unwrap();
        server.deliver("three", "in", 0);
        server.deliver("bob", "se", 0);
        server.change("one", |m| m["keywords"] = json!({ "$seen": true, "$flagged": true }));
        server.change("two", |m| m["mailboxIds"] = json!({ "b": true }));
        server.destroy("old");
        server.asked.clear();
    }
    mail.sync(&mut held).unwrap();
    assert_eq!((held.inside("Inbox"), held.inside("Bills")), (vec!["one".into(), "three".to_string()], vec!["bill".into(), "two".to_string()]));
    assert!(held.inside("Archive").is_empty() && held.written_to.contains(&"bob@friend.example".to_string()));
    let marks = held.messages["one"].1;
    assert!(!marks.unread && marks.starred);
    assert!(!server.lock().unwrap().asked.contains(&"Email/query".to_string()), "nothing was searched again");
}

#[test]
fn after_too_long_the_mailbox_is_compared_again() {
    let (server, address) = service(ordinary());
    let mut mail = connect(&address);
    let mut held = synced(&mut mail);
    {
        let mut server = server.lock().unwrap();
        server.destroy("one");
        server.deliver("three", "in", 0);
        server.change("two", |m| m["keywords"] = json!({ "$seen": true }));
        server.forgotten = server.log.len();
    }
    mail.sync(&mut held).unwrap();
    assert_eq!(held.inside("Inbox"), ["three", "two"]);
    assert!(!held.messages["two"].1.unread);
    mail.sync(&mut held).unwrap();
}

#[test]
fn a_message_is_moved_marked_and_put_back() {
    let (server, address) = service(ordinary());
    let mut hands = Changer(Client::connect_to(&address, "token").unwrap());
    let places = |id: &str| server.lock().unwrap().mail.iter().find(|m| m["id"] == id).unwrap()["mailboxIds"].clone();
    for (to, there) in [(To::Archive, "ar"), (To::Trash, "tr"), (To::Folder("b".into()), "b")] {
        let done = tidy(&mut hands, "one", &to).unwrap();
        assert_eq!((places("one"), done.now.clone()), (json!({ there: true }), None));
        put_back(&mut hands, "one", &done.change).unwrap().unwrap();
        assert_eq!(places("one"), json!({ "in": true }));
    }
    tidy(&mut hands, "prize", &To::Inbox).unwrap();
    assert_eq!(places("prize"), json!({ "in": true }));
    hands.set_star("one", true).unwrap();
    hands.set_read("one", true).unwrap();
    hands.set_star("one", false).unwrap();
    assert_eq!(server.lock().unwrap().mail[0]["keywords"], json!({ "$seen": true }));
}

#[test]
fn every_change_of_the_phone_is_one_it_offers() {
    let request = |on| Change::SetStar { message: "M1", on }.request("acc").unwrap();
    assert_eq!(request(true), ("Email/set", json!({ "accountId": "acc", "update": { "M1": { "keywords/$flagged": true } } })));
    assert_eq!(request(false), ("Email/set", json!({ "accountId": "acc", "update": { "M1": { "keywords/$flagged": null } } })));
    assert!(Change::SetStar { message: "M1/x", on: true }.request("acc").is_err());
}

#[test]
fn a_message_is_read_with_its_attachments_and_found_by_its_words() {
    let (_, address) = service(ordinary());
    let mut mail = connect(&address);
    let mut held = synced(&mut mail);
    let content = mail.read("one", false).unwrap().unwrap();
    assert_eq!((content.html.as_str(), content.files.len(), content.files[0].part.as_str()), ("<p>Hello</p>", 1, "G2"));
    assert_eq!(mail.headers("one").unwrap().unwrap()[0].value, "one");
    assert_eq!(mail.file("one", "G9").unwrap_err().kind, Kind::Gone, "only what belongs to the message");
    assert!(mail.read("nothing", false).unwrap().is_none() && mail.read("a/b", false).unwrap().is_none());
    assert_eq!(mail.search("ol", &mut held).unwrap(), ["old"]);
}
