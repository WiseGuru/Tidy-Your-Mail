//! Asks a model one question and gets its text back. Speaks two formats: the
//! chat completions that llama.cpp, Ollama, Fireworks and most others share, and
//! Claude's own.

use super::picture::Picture;
use reqwest::blocking::{Client as Http, RequestBuilder, Response};
use reqwest::{redirect, Url};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::ops::AddAssign;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub const FIREWORKS: &str = "https://api.fireworks.ai/inference/v1/";
const CLAUDE: &str = "https://api.anthropic.com/v1/";
const CLAUDE_VERSION: &str = "2026-10-21";
/// Room for the answer. Claude may think first, which counts too.
const MAX_ANSWER: u32 = 1_024;
const MAX_CLAUDE_ANSWER: u32 = 4_096;
/// How much a model may think first, from what is wanted to what every server takes.
/// Thinking makes this short task slower and several times as expensive, but some
/// models can't do without, and some servers don't know the setting.
const EFFORTS: [Option<&str>; 3] = [Some("none"), Some("low"), None];
/// A model on a slow computer can take minutes for a long message.
const TIMEOUT: Duration = Duration::from_secs(300);
const TRIES: u32 = 4;
const MAX_WAIT: u64 = 30;
const MAX_MODELS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Chat,
    Claude,
}

pub struct Client {
    http: Http,
    base: Url,
    format: Format,
    key: Option<String>,
    model: String,
    /// The place in `EFFORTS` that worked last.
    effort: AtomicUsize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    /// The part of `input` the service had kept from before, at a lower price.
    pub cached: u64,
    pub output: u64,
}

impl AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
    }
}

/// A model that a service offers.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    /// Only some services give one.
    pub name: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub usage: Usage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Only this message couldn't be read.
    Message(String),
    /// The service turned the request down, because of the message or a setting.
    Refused(String),
    /// The model stopped before its answer was complete. That is paid for too.
    Unfinished(Usage),
    /// Nothing can be read until the person does something about it.
    Service(String),
}

impl Problem {
    pub fn text(self) -> String {
        match self {
            Problem::Message(why) | Problem::Refused(why) | Problem::Service(why) => why,
            Problem::Unfinished(_) => "The model didn't finish its answer.".into(),
        }
    }
}

/// Whether an address belongs to this computer or the network it is on.
pub fn is_nearby(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => host == "localhost" || host.ends_with(".local") || (!host.is_empty() && !host.contains('.')),
    }
}

/// The address of a server the person typed. Mail only leaves the home network encrypted.
pub fn server_address(typed: &str) -> Result<Url, String> {
    let typed = typed.trim();
    let whole = if typed.contains("://") { typed.to_string() } else { format!("http://{typed}") };
    let mut url = Url::parse(&whole).map_err(|_| "That doesn't look like a server address. An example is http://localhost:11434.")?;
    if !["http", "https"].contains(&url.scheme()) || url.host_str().is_none_or(str::is_empty) {
        return Err("The address has to start with http:// or https://.".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err("Leave out any name, password or question mark. A key has its own box.".into());
    }
    if url.scheme() == "http" && !is_nearby(&url) {
        return Err("A server outside your home network needs an address that starts with https://, so that your mail is encrypted on the way.".into());
    }
    let path = match url.path().trim_end_matches('/') {
        "" => "/v1/".to_string(),
        path => format!("{}/", path.trim_end_matches("/chat/completions")),
    };
    url.set_path(&path);
    Ok(url)
}

fn clean_key(key: &str) -> Result<String, String> {
    let key = key.trim();
    let ok = !key.is_empty() && key.len() <= 500 && key.chars().all(|c| c.is_ascii_graphic());
    ok.then(|| key.to_string()).ok_or_else(|| "That doesn't look like an API key. Copy it again.".into())
}

impl Client {
    /// `base` ends with a slash. It comes from `server_address`, or is one of ours.
    pub fn chat(base: Url, key: Option<&str>, model: &str) -> Result<Self, String> {
        Self::new(base, Format::Chat, key, model)
    }

    /// The engine that comes with the app, which is started with thinking turned off.
    pub(super) fn engine(base: Url, key: &str) -> Result<Self, String> {
        let client = Self::chat(base, Some(key), "local")?;
        client.effort.store(EFFORTS.len() - 1, Ordering::Relaxed);
        Ok(client)
    }

    pub fn claude(key: &str, model: &str) -> Result<Self, String> {
        Self::new(Url::parse(CLAUDE).map_err(|e| e.to_string())?, Format::Claude, Some(key), model)
    }

    fn new(base: Url, format: Format, key: Option<&str>, model: &str) -> Result<Self, String> {
        let mut http = Http::builder().timeout(TIMEOUT).redirect(redirect::Policy::none()).user_agent("MailTidy/0.3");
        if is_nearby(&base) {
            http = http.no_proxy();
        }
        let http = http.build().map_err(|e| format!("Couldn't start a connection: {e}"))?;
        Ok(Client { http, base, format, key: key.map(clean_key).transpose()?, model: model.trim().to_string(), effort: AtomicUsize::new(0) })
    }

    fn name(&self) -> &str {
        self.base.host_str().unwrap_or("The server")
    }

    fn signed(&self, request: RequestBuilder) -> RequestBuilder {
        let request = if self.format == Format::Claude { request.header("anthropic-version", CLAUDE_VERSION) } else { request };
        match (&self.key, self.format) {
            (Some(key), Format::Claude) => request.header("x-api-key", key),
            (Some(key), Format::Chat) => request.bearer_auth(key),
            (None, _) => request,
        }
    }

    /// Asks again after a while if the service is busy.
    fn send(&self, request: impl Fn() -> RequestBuilder) -> Result<Value, Problem> {
        let name = self.name();
        let mut tried = 1;
        loop {
            let response = self.signed(request()).send().map_err(|e| {
                if e.is_timeout() {
                    Problem::Message(format!("{name} took too long to answer."))
                } else {
                    Problem::Service(format!("Couldn't reach {name}. Check that it is running and that the address is right."))
                }
            })?;
            let status = response.status().as_u16();
            match status {
                200 => return response.json().map_err(|_| Problem::Message(format!("{name} sent an answer this app couldn't read."))),
                429 | 500 | 502 | 503 | 529 if tried < TRIES => {
                    std::thread::sleep(wait(&response, tried));
                    tried += 1;
                }
                400 | 413 | 422 => return Err(Problem::Refused(format!("{name} refused the message ({status}). It may be too long for the model."))),
                401 | 403 => return Err(Problem::Service(format!("{name} didn't accept the key."))),
                402 => return Err(Problem::Service(format!("{name} says the account has no credit left."))),
                404 => return Err(Problem::Service(format!("{name} doesn't have the model \"{}\", or the address is wrong.", self.model))),
                429 => return Err(Problem::Service(format!("{name} is limiting how much you can use it. Try again later."))),
                _ => return Err(Problem::Service(format!("{name} returned an error ({status}). Try again later."))),
            }
        }
    }

    fn at(&self, path: &str) -> Result<Url, Problem> {
        self.base.join(path).map_err(|e| Problem::Service(e.to_string()))
    }

    /// The models it has that can answer a question, as far as it says.
    pub fn models(&self) -> Result<Vec<Found>, String> {
        let url = self.at("models").map_err(Problem::text)?;
        let answer = self.send(|| self.http.get(url.clone())).map_err(Problem::text)?;
        let text = |m: &Value, field: &str| m[field].as_str().map(|n| crate::clean_text(n, crate::MAX_NAME)).filter(|n| !n.is_empty());
        let can_answer = |m: &&Value| m["supports_chat"] != false && m["kind"] != "EMBEDDING_MODEL";
        let models = answer["data"].as_array().into_iter().flatten().filter(can_answer);
        Ok(models.take(MAX_MODELS).filter_map(|m| Some(Found { id: text(m, "id")?, name: text(m, "display_name") })).collect())
    }

    /// `schema` describes the JSON that the answer should be. Servers may ignore it.
    pub fn ask(&self, instructions: &str, data: &str, schema: &Value) -> Result<Said, Problem> {
        self.ask_about(instructions, None, data, schema)
    }

    /// The same about a picture. A model that can't see may refuse it, or say nothing of it.
    pub fn ask_about(&self, instructions: &str, picture: Option<&Picture>, data: &str, schema: &Value) -> Result<Said, Problem> {
        let text = json!({ "type": "text", "text": data });
        match self.format {
            Format::Chat => {
                let content = picture.map(|p| json!([{ "type": "image_url", "image_url": { "url": p.data_url() } }, text]));
                self.ask_chat(instructions, content.unwrap_or(json!(data)), schema)
            }
            Format::Claude => {
                let image = |p: &Picture| json!({ "type": "image", "source": { "type": "base64", "media_type": Picture::KIND, "data": p.base64() } });
                self.ask_claude(instructions, picture.map_or(json!(data), |p| json!([image(p), text])), schema)
            }
        }
    }

    fn ask_chat(&self, instructions: &str, content: Value, schema: &Value) -> Result<Said, Problem> {
        let url = self.at("chat/completions")?;
        let mut body = json!({
            "model": self.model,
            "messages": [{ "role": "system", "content": instructions }, { "role": "user", "content": content }],
            "response_format": { "type": "json_schema", "json_schema": { "name": "reading", "strict": true, "schema": schema } },
            "max_tokens": MAX_ANSWER,
            "temperature": 0,
        });
        let mut level = self.effort.load(Ordering::Relaxed);
        let answer = loop {
            match EFFORTS[level] {
                Some(effort) => body["reasoning_effort"] = json!(effort),
                None => _ = body.as_object_mut().map(|b| b.remove("reasoning_effort")),
            }
            match self.send(|| self.http.post(url.clone()).json(&body)) {
                // It may have refused the setting, or the message itself.
                Err(Problem::Refused(_)) if level + 1 < EFFORTS.len() => level += 1,
                answer => break answer?,
            }
        };
        self.effort.store(level, Ordering::Relaxed);
        let (choice, usage) = (&answer["choices"][0], &answer["usage"]);
        let usage = Usage {
            input: usage["prompt_tokens"].as_u64().unwrap_or(0),
            cached: usage["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0),
            output: usage["completion_tokens"].as_u64().unwrap_or(0),
        };
        if choice["finish_reason"] != "stop" {
            return Err(Problem::Unfinished(usage));
        }
        Ok(Said { text: choice["message"]["content"].as_str().unwrap_or("").to_string(), usage })
    }

    fn ask_claude(&self, instructions: &str, content: Value, schema: &Value) -> Result<Said, Problem> {
        let url = self.at("messages")?;
        let body = json!({
            "model": self.model,
            "max_tokens": MAX_CLAUDE_ANSWER,
            "system": instructions,
            "messages": [{ "role": "user", "content": content }],
            "output_config": { "effort": "low", "format": { "type": "json_schema", "schema": schema } },
        });
        let answer = self.send(|| self.http.post(url.clone()).json(&body))?;
        let usage = &answer["usage"];
        let count = |name: &str| usage[name].as_u64().unwrap_or(0);
        let cached = count("cache_read_input_tokens");
        let usage = Usage { input: count("input_tokens") + count("cache_creation_input_tokens") + cached, cached, output: count("output_tokens") };
        // Also "refusal", "max_tokens" and "schema_enforcement_failed", which have no usable answer.
        if answer["stop_reason"] != "end_turn" {
            return Err(Problem::Unfinished(usage));
        }
        // Its thinking may come first.
        let text = answer["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
        Ok(Said { text, usage })
    }
}

/// As long as the service asks for, or a little longer after each try.
fn wait(response: &Response, tried: u32) -> Duration {
    let asked = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok());
    if cfg!(test) {
        return Duration::ZERO;
    }
    Duration::from_secs(asked.unwrap_or(1 << tried).min(MAX_WAIT))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub(crate) type Log = Arc<Mutex<Vec<(String, String, Value)>>>;

    /// A stand-in that gives these answers in turn, then the last one again.
    /// Records each request's first line, its headers in lowercase, and its body.
    pub(crate) fn service(answers: Vec<(u16, Value)>) -> (Url, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/v1/", listener.local_addr().unwrap())).unwrap();
        let log = Log::default();
        let seen = log.clone();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut headers, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.to_lowercase();
                    if let Some(n) = line.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    headers.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push((first.trim_end_matches(" HTTP/1.1\r\n").into(), headers, serde_json::from_slice(&body).unwrap_or(Value::Null)));
                let (status, answer) = &answers[n.min(answers.len() - 1)];
                let text = answer.to_string();
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nLocation: http://127.0.0.1:1/\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
            }
        });
        (base, log)
    }

    pub(crate) fn chat_answer(text: &str) -> Value {
        json!({ "choices": [{ "finish_reason": "stop", "message": { "content": text } }], "usage": { "prompt_tokens": 50, "completion_tokens": 7, "prompt_tokens_details": { "cached_tokens": 20 } } })
    }
    fn claude(base: Url) -> Client {
        Client::new(base, Format::Claude, Some("key-1"), "claude-haiku-5-5").unwrap()
    }

    #[test]
    fn chat_sends_the_mail_only_as_the_persons_turn() {
        let (base, log) = service(vec![(200, chat_answer("{}"))]);
        let said = Client::chat(base, Some(" key-1\n"), "m").unwrap().ask("Sort", "DATA", &json!({ "type": "object" })).unwrap();
        assert_eq!(said, Said { text: "{}".into(), usage: Usage { input: 50, cached: 20, output: 7 } });
        let log = log.lock().unwrap();
        let (first, headers, body) = &log[0];
        assert_eq!(first, "POST /v1/chat/completions");
        assert!(headers.contains("authorization: bearer key-1"));
        assert_eq!(*body, json!({
            "model": "m", "max_tokens": 1024, "temperature": 0, "reasoning_effort": "none",
            "messages": [{ "role": "system", "content": "Sort" }, { "role": "user", "content": "DATA" }],
            "response_format": { "type": "json_schema", "json_schema": { "name": "reading", "strict": true, "schema": { "type": "object" } } },
        }));
    }

    #[test]
    fn claude_gets_its_own_format_and_only_its_text_is_used() {
        let content = json!([{ "type": "thinking", "thinking": "" }, { "type": "text", "text": "{}" }]);
        let (base, log) = service(vec![(200, json!({ "stop_reason": "end_turn", "content": content, "usage": { "input_tokens": 9, "output_tokens": 3 } }))]);
        let said = claude(base).ask("Sort", "DATA", &json!({ "type": "object" })).unwrap();
        assert_eq!(said, Said { text: "{}".into(), usage: Usage { input: 9, cached: 0, output: 3 } });
        let log = log.lock().unwrap();
        let (first, headers, body) = &log[0];
        assert_eq!(first, "POST /v1/messages");
        assert!(headers.contains("x-api-key: key-1") && headers.contains("anthropic-version: 2026-10-21") && !headers.contains("authorization"));
        assert_eq!(*body, json!({
            "model": "claude-haiku-5-5", "max_tokens": 4096, "system": "Sort", "messages": [{ "role": "user", "content": "DATA" }],
            "output_config": { "effort": "low", "format": { "type": "json_schema", "schema": { "type": "object" } } },
        }));
    }

    #[test]
    fn a_picture_goes_in_the_persons_turn_in_each_format() {
        let picture = Picture::halves([1, 2, 3], [4, 5, 6]).unwrap();
        let (base, log) = service(vec![(200, chat_answer("{}"))]);
        Client::chat(base, None, "m").unwrap().ask_about("Look", Some(&picture), "DATA", &json!({})).unwrap();
        let content = log.lock().unwrap()[0].2["messages"][1]["content"].clone();
        assert_eq!(content, json!([{ "type": "image_url", "image_url": { "url": picture.data_url() } }, { "type": "text", "text": "DATA" }]));
        let (base, log) = service(vec![(200, json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": "{}" }] }))]);
        claude(base).ask_about("Look", Some(&picture), "DATA", &json!({})).unwrap();
        let content = log.lock().unwrap()[0].2["messages"][0]["content"].clone();
        assert_eq!(content, json!([{ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": picture.base64() } }, { "type": "text", "text": "DATA" }]));
    }

    #[test]
    fn an_unfinished_answer_is_no_answer() {
        for stop in ["refusal", "max_tokens", "schema_enforcement_failed"] {
            let (base, _) = service(vec![(200, json!({ "stop_reason": stop, "content": [{ "type": "text", "text": "{}" }] }))]);
            assert!(matches!(claude(base).ask("", "", &json!({})), Err(Problem::Unfinished(_))), "{stop}");
        }
        let (base, _) = service(vec![(200, json!({ "choices": [{ "finish_reason": "length", "message": { "content": "{" } }], "usage": { "prompt_tokens": 9, "completion_tokens": 1024 } }))]);
        let problem = Client::chat(base, None, "m").unwrap().ask("", "", &json!({})).unwrap_err();
        assert_eq!(problem, Problem::Unfinished(Usage { input: 9, cached: 0, output: 1024 }), "it still has to be paid for");
    }

    #[test]
    fn thinking_is_turned_off_as_far_as_the_server_allows() {
        let efforts = |log: &Log| log.lock().unwrap().iter().map(|(.., body)| body["reasoning_effort"].clone()).collect::<Vec<_>>();
        let (base, log) = service(vec![(400, json!({})), (400, json!({})), (200, chat_answer("ok"))]);
        let client = Client::chat(base, None, "m").unwrap();
        for _ in 0..2 {
            assert!(client.ask("", "", &json!({})).is_ok());
        }
        assert_eq!(efforts(&log), [json!("none"), json!("low"), Value::Null, Value::Null], "what worked is remembered");

        // A message it can't take says nothing about the setting.
        let (base, log) = service(vec![(400, json!({})), (400, json!({})), (400, json!({})), (200, chat_answer("ok"))]);
        let client = Client::chat(base, None, "m").unwrap();
        assert!(matches!(client.ask("", "", &json!({})), Err(Problem::Refused(_))));
        assert!(client.ask("", "", &json!({})).is_ok());
        assert_eq!(efforts(&log)[3], json!("none"));

        let (base, log) = service(vec![(200, chat_answer("ok"))]);
        Client::engine(base, "k").unwrap().ask("", "", &json!({})).unwrap();
        assert_eq!(efforts(&log), [Value::Null]);
    }

    #[test]
    fn a_busy_service_is_asked_again_and_other_problems_are_told_apart() {
        let ask = |answers| {
            let (base, log) = service(answers);
            let result = Client::chat(base, None, "m").unwrap().ask("", "", &json!({}));
            let asked = log.lock().unwrap().len();
            (result, asked)
        };
        let (result, asked) = ask(vec![(429, json!({})), (503, json!({})), (200, chat_answer("ok"))]);
        assert_eq!((result.unwrap().text.as_str(), asked), ("ok", 3));
        assert!(matches!(ask(vec![(429, json!({}))]), (Err(Problem::Service(_)), 4)));
        assert!(matches!(ask(vec![(401, json!({}))]), (Err(Problem::Service(_)), 1)));
        assert!(matches!(ask(vec![(400, json!({}))]), (Err(Problem::Refused(_)), 3)), "once for each amount of thinking");
        assert!(matches!(ask(vec![(307, json!({}))]), (Err(Problem::Service(_)), 1)), "a redirect would send the mail elsewhere");
    }

    #[test]
    fn mail_leaves_the_home_network_only_encrypted() {
        let address = |typed: &str| server_address(typed).map(String::from);
        for (typed, expected) in [
            ("localhost:11434", "http://localhost:11434/v1/"),
            ("http://192.168.1.20:8080/", "http://192.168.1.20:8080/v1/"),
            ("http://[::1]:8080", "http://[::1]:8080/v1/"),
            ("http://nas.local/llm/v1", "http://nas.local/llm/v1/"),
            ("https://api.example.com/v1/chat/completions", "https://api.example.com/v1/"),
        ] {
            assert_eq!(address(typed).unwrap(), expected);
        }
        for bad in ["", "http://api.example.com", "http://8.8.8.8", "http://172.15.0.1", "ftp://localhost", "https://me:pw@a.example", "https://a.example/?key=1", "http://localhost.evil.example"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn models_are_listed_and_bad_keys_never_sent() {
        let (base, _) = service(vec![(200, json!({ "data": [
            { "id": "a/b", "supports_chat": true, "kind": "HF_BASE_MODEL" }, { "id": "c\u{202e}", "display_name": "C\n3" }, {},
            { "id": "draws", "supports_chat": false }, { "id": "compares", "supports_chat": true, "kind": "EMBEDDING_MODEL" },
        ] }))]);
        let found = |id: &str, name: Option<&str>| Found { id: id.into(), name: name.map(str::to_string) };
        assert_eq!(Client::chat(base.clone(), None, "").unwrap().models().unwrap(), [found("a/b", None), found("c", Some("C 3"))]);
        for bad in ["", "a b", "a\r\nb"] {
            assert!(Client::chat(base.clone(), Some(bad), "m").is_err());
        }
    }
}
