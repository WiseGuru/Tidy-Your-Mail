use super::*;
use crate::views::{AiForm, AiService};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

/// What the stand-in service was asked, as text.
type Asked = Arc<Mutex<Vec<String>>>;

/// An AI service on this computer. It answers with what `answer` makes of the question.
fn service(answer: impl Fn(&str) -> Value + Send + 'static) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head += &line;
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let question = String::from_utf8(body).unwrap();
            let reply = json!({ "choices": [{ "finish_reason": "stop", "message": { "content": answer(&question).to_string() } }], "usage": { "prompt_tokens": 50, "completion_tokens": 7 } }).to_string();
            locked(&log).push(head + &question);
            let _ = write!(stream, "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}", reply.len());
        }
    });
    (address, asked)
}

fn says(summary: &str, importance: &str) -> Value {
    json!({ "ai_instructions": "", "summary": summary, "category": "personal", "importance": importance, "folder": "none", "caution": "none", "caution_quote": "" })
}

fn ai_form(address: &str) -> AiForm {
    AiForm { service: AiService::Other, address: address.into(), model: "m".into(), key: "key-1".into(), agreed: true }
}

/// Connected, checked, and with a model that finds "hello" the most important.
fn with_ai() -> (App, Asked) {
    let app = App::synced(ordinary);
    let (address, asked) = service(|question| if question.contains("Text of hello") { says("Answer Ann", "act") } else { says("About dinner", "look") });
    app.engine.save_ai(ai_form(&address)).unwrap();
    locked(&asked).clear();
    (app, asked)
}

fn about(asked: &Asked, words: &str) -> usize {
    locked(asked).iter().filter(|q| q.contains(words)).count()
}

#[test]
fn new_mail_is_read_once_and_a_possible_scam_never() {
    let (app, asked) = with_ai();
    app.engine.read_with_ai().unwrap();
    assert_eq!((about(&asked, "Text of hello"), about(&asked, "Text of dinner"), about(&asked, "Your password")), (1, 1, 0));
    let inbox = app.engine.inbox(9).unwrap();
    let needs = inbox.sections.iter().find(|s| s.group == GroupName::NeedsYou).unwrap();
    let hello = &needs.rows[0];
    assert_eq!((needs.total, hello.summary.as_deref(), hello.group), (1, Some("Answer Ann"), Some(GroupName::NotSure)), "it keeps its group, and so its warning");
    assert_eq!(app.row("dinner").summary.as_deref(), Some("About dinner"));
    app.engine.read_with_ai().unwrap();
    assert_eq!(locked(&asked).len(), 2, "each message costs once");
    assert_eq!(app.engine.ai_usage().unwrap().today.messages, 2);
}

#[test]
fn an_older_message_is_read_when_it_is_opened() {
    let (app, asked) = with_ai();
    locked(&app.mail).folders.get_mut("inbox").unwrap().values_mut().for_each(|l| l.message.unread = false);
    app.sync();
    app.engine.read_with_ai().unwrap();
    assert!(locked(&asked).is_empty(), "nothing is new");
    let read = |subject: &str| app.engine.read_opened_with_ai(app.id.clone(), app.row(subject).id).unwrap();
    assert_eq!(read("hello").unwrap().summary.as_deref(), Some("Answer Ann"));
    assert_eq!(read("hello").unwrap().summary.as_deref(), Some("Answer Ann"));
    assert_eq!((read("trick"), locked(&asked).len()), (None, 1));
}

#[test]
fn a_message_that_becomes_suspect_loses_what_the_ai_said() {
    let (app, _) = with_ai();
    app.engine.read_with_ai().unwrap();
    app.engine.store.flag(&app.id, &app.row("hello").id, mail_tidy_core::flags::Flag::Scam, None).unwrap();
    app.engine.sort().unwrap();
    let hello = app.row("hello");
    assert_eq!((hello.group, hello.summary), (Some(GroupName::PossibleScams), None));
    assert!(app.engine.inbox(9).unwrap().sections.iter().all(|s| s.group != GroupName::NeedsYou));
}

#[test]
fn no_mail_goes_anywhere_before_the_person_agreed() {
    let app = App::synced(ordinary);
    let (address, asked) = service(|_| says("x", "act"));
    assert!(app.engine.save_ai(AiForm { agreed: false, ..ai_form(&address) }).is_err());
    assert!(app.engine.save_ai(AiForm { model: " ".into(), ..ai_form(&address) }).is_err());
    assert!(app.engine.save_ai(AiForm { key: String::new(), ..ai_form(&address) }).is_err());
    assert!(app.engine.save_ai(ai_form("http://ai.example/v1")).is_err(), "not without encryption");
    app.engine.read_with_ai().unwrap();
    assert!(locked(&asked).is_empty() && app.engine.ai().unwrap().service.is_none() && locked(&app.keys.0).len() == 1);
}

#[test]
fn a_model_that_cannot_answer_is_not_saved() {
    let app = App::synced(ordinary);
    let (address, asked) = service(|_| json!("no"));
    assert!(app.engine.save_ai(ai_form(&address)).is_err());
    assert!(!locked(&asked).is_empty() && app.engine.ai().unwrap().service.is_none() && locked(&app.keys.0).len() == 1);
}

#[test]
fn the_key_is_only_where_the_phone_encrypts_it_and_goes_with_the_last_account() {
    let (app, asked) = with_ai();
    app.engine.read_with_ai().unwrap();
    assert!(locked(&asked)[0].contains("Bearer key-1"));
    for file in std::fs::read_dir(&app.folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!bytes.windows(5).any(|w| w == b"key-1"));
    }
    assert_eq!(locked(&app.keys.0).len(), 2);
    app.engine.disconnect(app.id.clone()).unwrap();
    assert!(locked(&app.keys.0).is_empty() && app.engine.ai().unwrap().service.is_none());
}

#[test]
fn turning_it_off_deletes_what_it_wrote_and_a_removed_key_turns_it_off() {
    let (app, asked) = with_ai();
    app.engine.read_with_ai().unwrap();
    let place = app.engine.ai().unwrap().place.unwrap();
    app.engine.remove_ai_key(place).unwrap();
    assert!(app.row("hello").summary.is_none() && app.engine.ai().unwrap().service.is_none() && locked(&app.keys.0).len() == 1);
    let sent = locked(&asked).len();
    app.engine.read_with_ai().unwrap();
    assert_eq!((locked(&asked).len(), app.engine.read_opened_with_ai(app.id.clone(), app.row("hello").id).unwrap()), (sent, None));
}

#[test]
fn a_service_that_fails_is_in_the_alerts_until_it_works_again() {
    let (app, asked) = with_ai();
    let (place, key) = locked(&app.keys.0).iter().find(|(name, _)| name.starts_with("ai-key")).map(|(n, k)| (n.clone(), k.clone())).unwrap();
    locked(&app.keys.0).remove(&place);
    assert!(app.engine.read_with_ai().is_err());
    assert!(app.engine.alerts().unwrap().notes.iter().any(|n| n.starts_with("AI reading stopped. ")));
    assert!(locked(&asked).is_empty() && app.row("hello").summary.is_none(), "the mail is there without it");
    locked(&app.keys.0).insert(place, key);
    app.engine.read_with_ai().unwrap();
    assert!(app.engine.alerts().unwrap().notes.iter().all(|n| !n.starts_with("AI reading")));
}
