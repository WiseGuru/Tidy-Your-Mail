//! Signs in to Google with the person's own Google Cloud client.
//!
//! Desktop flow: open the browser, listen on 127.0.0.1 for the answer, and
//! trade it for tokens. PKCE and `state` tie the answer to this sign-in.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::blocking::Client as Http;
use reqwest::{redirect, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub(crate) const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub(crate) const READ_MAIL: &str = "https://www.googleapis.com/auth/gmail.readonly";
const READ_CONTACTS: &str = "https://www.googleapis.com/auth/contacts.readonly";
/// Google has no narrower permission that can move a message. This one also covers
/// writing and sending mail, which `gmail::Changer` has no way to ask for.
const CHANGE_MAIL: &str = "https://www.googleapis.com/auth/gmail.modify";
/// Google has no narrower permission that can change a contact. This one also covers
/// making and deleting them, which `gmail::ContactEditor` has no way to ask for.
#[cfg(feature = "contact-secrets")]
const CHANGE_CONTACTS: &str = "https://www.googleapis.com/auth/contacts";
/// Says whose sign-in it is, which the one for contacts doesn't.
#[cfg(feature = "contact-secrets")]
const WHOSE: [&str; 2] = ["openid", "https://www.googleapis.com/auth/userinfo.email"];
const WAIT: Duration = Duration::from_secs(300);

/// Kept in the system keyring. Never sent to the dashboard.
#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    client_id: String,
    client_secret: String,
    refresh_token: String,
}

pub(crate) struct Access {
    pub token: String,
    pub expires: Instant,
}

pub(crate) fn http() -> Result<Http, String> {
    Http::builder()
        .timeout(Duration::from_secs(60))
        .redirect(redirect::Policy::none())
        .user_agent("MailTidy/0.3")
        .build()
        .map_err(|e| format!("Couldn't start a secure connection: {e}"))
}

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("Couldn't create a secure sign-in: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Reads the client file downloaded from Google Cloud. Its own URLs are
/// ignored, so a tampered file can't redirect the sign-in.
fn parse_client(file: &str) -> Result<(String, String), String> {
    let v: Value = serde_json::from_str(file).map_err(|_| "That isn't the client file from Google Cloud. It should be a .json file.")?;
    if v["web"].is_object() {
        return Err("That client is for websites. In Google Cloud, create one with the type Desktop app.".into());
    }
    let field = |k: &str| v["installed"][k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    match (field("client_id"), field("client_secret")) {
        (Some(id), Some(secret)) => Ok((id, secret)),
        _ => Err("That file has no desktop client in it. In Google Cloud, create a Desktop app client and download its JSON file.".into()),
    }
}

/// `open` is given the address to show in the browser. `cancelled` is polled
/// while waiting.
pub fn sign_in(client_file: &str, open: impl FnOnce(&str), cancelled: impl Fn() -> bool) -> Result<Credentials, String> {
    sign_in_with(TOKEN_URL, parse_client(client_file)?, &READING, open, cancelled)
}

/// A second sign-in for the same account, which can change mail. It uses the
/// person's own Google Cloud client again, so they don't need its file.
pub fn sign_in_to_change(reading: &Credentials, open: impl FnOnce(&str), cancelled: impl Fn() -> bool) -> Result<Credentials, String> {
    let client = (reading.client_id.clone(), reading.client_secret.clone());
    sign_in_with(TOKEN_URL, client, &CHANGING, open, cancelled)
}

/// One more, which can change contacts and nothing else.
#[cfg(feature = "contact-secrets")]
pub fn sign_in_to_change_contacts(reading: &Credentials, open: impl FnOnce(&str), cancelled: impl Fn() -> bool) -> Result<Credentials, String> {
    let client = (reading.client_id.clone(), reading.client_secret.clone());
    sign_in_with(TOKEN_URL, client, &CHANGING_CONTACTS, open, cancelled)
}

/// What a sign-in asks Google for.
struct Permission {
    scopes: &'static [&'static str],
    /// The one it can't do without, and what to say if it was left out.
    needed: &'static str,
    refused: &'static str,
}
const READING: Permission = Permission {
    scopes: &[READ_MAIL, READ_CONTACTS],
    needed: READ_MAIL,
    refused: "Google didn't give permission to read mail. Connect again and tick the box for viewing your email.",
};
const CHANGING: Permission = Permission {
    scopes: &[CHANGE_MAIL],
    needed: CHANGE_MAIL,
    refused: "Google didn't give permission to change mail. Try again and tick the box for it.",
};
#[cfg(feature = "contact-secrets")]
const CHANGING_CONTACTS: Permission = Permission {
    scopes: &[CHANGE_CONTACTS, WHOSE[0], WHOSE[1]],
    needed: CHANGE_CONTACTS,
    refused: "Google didn't give permission to change contacts. Try again and tick the box for it.",
};

fn sign_in_with(token_url: &str, client: (String, String), permission: &Permission, open: impl FnOnce(&str), cancelled: impl Fn() -> bool) -> Result<Credentials, String> {
    let (client_id, client_secret) = client;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Couldn't listen for Google's answer: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr().map_err(|e| e.to_string())?.port());
    let (state, verifier) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));

    let url = Url::parse_with_params(AUTH_URL, &[
        ("client_id", client_id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", &permission.scopes.join(" ")),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", &state),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]).map_err(|e| e.to_string())?;
    open(url.as_str());

    let code = wait_for_code(&listener, &state, cancelled)?;
    let answer = post_token(token_url, &[
        ("client_id", &client_id),
        ("client_secret", &client_secret),
        ("code", &code),
        ("code_verifier", &verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &redirect),
    ])?;
    // Google lets people untick permissions on the consent page.
    if !answer["scope"].as_str().unwrap_or("").split(' ').any(|s| s == permission.needed) {
        return Err(permission.refused.into());
    }
    let refresh_token = answer["refresh_token"].as_str().ok_or("Google didn't send a lasting sign-in. Connect again.")?.to_string();
    Ok(Credentials { client_id, client_secret, refresh_token })
}

fn wait_for_code(listener: &TcpListener, state: &str, cancelled: impl Fn() -> bool) -> Result<String, String> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if cancelled() {
            return Err("Sign-in cancelled.".into());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = read_answer(stream, state) {
                    return result;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("Couldn't hear Google's answer: {e}")),
        }
    }
    Err("Sign-in took longer than five minutes. Connect again.".into())
}

/// None for anything that isn't this sign-in's answer (a favicon request, or
/// another program poking the port), so the wait goes on.
fn read_answer(mut stream: TcpStream, state: &str) -> Option<Result<String, String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16_384 {
        match stream.read(&mut chunk) {
            Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let path = text.lines().next()?.strip_prefix("GET ")?.split(' ').next()?.to_string();
    let url = Url::parse(&format!("http://127.0.0.1{path}")).ok()?;
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());

    let ours = get("state").as_deref() == Some(state);
    let result = match (ours, get("code"), get("error")) {
        (true, Some(code), _) => Some(Ok(code)),
        (true, None, Some(_)) => Some(Err("Google sign-in was declined.".to_string())),
        _ => None,
    };
    let (status, message) = match &result {
        Some(Ok(_)) => ("200 OK", "Signed in. You can close this page and go back to Mail Tidy."),
        Some(Err(_)) => ("200 OK", "Not signed in. You can close this page and go back to Mail Tidy."),
        None => ("404 Not Found", "Nothing here."),
    };
    let page = format!("<!doctype html><meta charset=utf-8><title>Mail Tidy</title><p style=\"font:20px sans-serif;margin:3em\">{message}</p>");
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}", page.len());
    result
}

fn post_token(url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let response = http()?.post(url).form(form).send().map_err(|_| "Couldn't reach Google. Check the internet connection, then try again.")?;
    let ok = response.status().is_success();
    let v: Value = response.json().unwrap_or(Value::Null);
    if ok {
        return Ok(v);
    }
    Err(match v["error"].as_str().unwrap_or("") {
        "invalid_grant" => "Google has ended this sign-in. In Settings, choose Sign in again. If this happens every week, the Google Cloud project is in Testing.".into(),
        "invalid_client" | "unauthorized_client" => "Google didn't recognize the client file. It may have been deleted in Google Cloud. Create a new one and connect again.".into(),
        other => format!("Google couldn't finish signing in ({}). Try again later.", if other.is_empty() { "no reason given" } else { other }),
    })
}

pub(crate) fn refresh(token_url: &str, c: &Credentials) -> Result<Access, String> {
    let v = post_token(token_url, &[
        ("client_id", &c.client_id),
        ("client_secret", &c.client_secret),
        ("refresh_token", &c.refresh_token),
        ("grant_type", "refresh_token"),
    ])?;
    let token = v["access_token"].as_str().ok_or("Google sent an answer this app couldn't read.")?.to_string();
    let life = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
    Ok(Access { token, expires: Instant::now() + Duration::from_secs(life) })
}

#[cfg(test)]
pub(crate) fn test_credentials() -> Credentials {
    Credentials { client_id: "id".into(), client_secret: "secret".into(), refresh_token: "refresh".into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const FILE: &str = r#"{"installed":{"client_id":"id.apps","client_secret":"shh","token_uri":"https://evil.example"}}"#;

    /// Answers one token request and records its form body.
    fn token_server(scope: &str) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let (log, scope) = (Arc::new(Mutex::new(String::new())), scope.to_string());
        let seen = log.clone();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut text = String::new();
            let mut buf = [0u8; 4096];
            while !text.contains("redirect_uri=") {
                let n = s.read(&mut buf).unwrap();
                text.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            *seen.lock().unwrap() = text;
            let body = format!(r#"{{"access_token":"a","refresh_token":"r","scope":"{scope}"}}"#);
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        });
        (url, log)
    }

    /// Plays the browser: a stray request, a forged answer, then the real one.
    fn browser(url: &str) {
        answer_as_browser(url, |scope| scope.split(' ').all(|s| s.ends_with(".readonly")));
    }
    fn answer_as_browser(url: &str, expected: fn(&str) -> bool) {
        let u = Url::parse(url).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(u.host_str(), Some("accounts.google.com"));
        assert_eq!(q["code_challenge_method"], "S256");
        assert!(expected(&q["scope"]), "{}", q["scope"]);
        std::thread::spawn(move || {
            for tail in ["/favicon.ico".to_string(), "/?state=forged&code=bad".into(), format!("/?state={}&code=good", q["state"])] {
                let _ = reqwest::blocking::get(format!("{}{tail}", q["redirect_uri"]));
            }
        });
    }

    #[test]
    fn signs_in_and_ignores_forged_answers() {
        let (url, log) = token_server(READ_MAIL);
        let c = sign_in_with(&url, parse_client(FILE).unwrap(), &READING, browser, || false).unwrap();
        assert_eq!((c.client_id.as_str(), c.refresh_token.as_str()), ("id.apps", "r"));
        let sent = log.lock().unwrap().clone();
        assert!(sent.contains("code=good") && sent.contains("code_verifier="));
    }

    #[test]
    fn refuses_a_sign_in_without_mail_permission() {
        let (url, _) = token_server(READ_CONTACTS);
        assert!(sign_in_with(&url, parse_client(FILE).unwrap(), &READING, browser, || false).err().unwrap().contains("permission to read mail"));
    }

    #[test]
    fn a_sign_in_to_change_mail_asks_for_that_alone() {
        let browser = |url: &str| answer_as_browser(url, |scope| scope == CHANGE_MAIL);
        let client = || parse_client(FILE).unwrap();
        let (url, _) = token_server(CHANGE_MAIL);
        assert_eq!(sign_in_with(&url, client(), &CHANGING, browser, || false).unwrap().refresh_token, "r");
        let (url, _) = token_server(READ_MAIL);
        assert!(sign_in_with(&url, client(), &CHANGING, browser, || false).err().unwrap().contains("permission to change mail"));
    }

    #[test]
    #[cfg(feature = "contact-secrets")]
    fn a_sign_in_to_change_contacts_asks_for_no_mail() {
        let browser = |url: &str| answer_as_browser(url, |scope| scope == "https://www.googleapis.com/auth/contacts openid https://www.googleapis.com/auth/userinfo.email");
        let client = || parse_client(FILE).unwrap();
        let (url, _) = token_server(CHANGE_CONTACTS);
        assert_eq!(sign_in_with(&url, client(), &CHANGING_CONTACTS, browser, || false).unwrap().refresh_token, "r");
        let (url, _) = token_server(READ_CONTACTS);
        assert!(sign_in_with(&url, client(), &CHANGING_CONTACTS, browser, || false).err().unwrap().contains("permission to change contacts"));
    }

    #[test]
    fn cancelling_and_wrong_files_are_explained() {
        assert!(sign_in_with("http://127.0.0.1:1", parse_client(FILE).unwrap(), &READING, |_| {}, || true).err().unwrap().contains("cancelled"));
        assert!(parse_client("nope").unwrap_err().contains("client file"));
        assert!(parse_client(r#"{"web":{"client_id":"x"}}"#).unwrap_err().contains("Desktop app"));
        assert!(parse_client(r#"{"installed":{}}"#).is_err());
    }
}
