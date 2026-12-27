//! Waits for a mail service to say that something changed.
//!
//! What a service says while it is waited for is never used. Any word from it only means
//! that it is time to look, and `update` then asks for what changed. So nothing that
//! arrives here can put a message into a list, and it can't fill the memory either.

use crate::imap::{Reader, Trouble, Words};
use crate::problem::{Kind, Problem};
use reqwest::{header, Client as Http, Response, Url};
use std::future::Future;
use std::pin::pin;
use std::time::{Duration, Instant, SystemTime};
use tokio::runtime::Runtime;

/// How often to look if the service can't say when to.
pub(crate) const OFTEN: Duration = Duration::from_secs(60);
/// How often Fastmail is asked to show that the connection still works, in seconds, and
/// how long silence may last.
pub(crate) const PING: &str = "30";
const SILENCE: Duration = Duration::from_secs(100);
/// How long one IDLE lasts. Mail servers and home routers end a silent connection after a while.
const RENEW: Duration = Duration::from_secs(5 * 60);
/// How often `stop` is asked.
const SLICE: Duration = Duration::from_secs(1);
/// If a slice took this long, the computer was asleep.
const ASLEEP: Duration = Duration::from_secs(20);

/// What ended the waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// Something may have changed.
    Look,
    /// Nothing was said. Wait again.
    Quiet,
    /// The computer was asleep, so the connection may be gone without a sign.
    Woke,
    Stopped,
}

pub struct Listener(How);

enum How {
    /// Fastmail's stream of events (RFC 8620, 7.3).
    Stream { events: Events, runtime: Runtime },
    /// IMAP's IDLE in the inbox (RFC 2177), and how many messages were there.
    Idle { reader: Reader, count: u32, words: &'static Words },
    Every(Duration),
}

impl Listener {
    pub(crate) fn every(time: Duration) -> Self {
        Listener(How::Every(time))
    }

    /// The caller has checked that the address is the service's own. None if it doesn't
    /// offer events for this sign-in.
    pub(crate) fn stream(address: Url, token: &str) -> Result<Option<Self>, Problem> {
        let failed = || Problem::new(Kind::Offline, "Couldn't start waiting for new mail. Check the internet connection.");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| failed())?;
        let answer = runtime.block_on(async {
            let http = Http::builder().redirect(reqwest::redirect::Policy::none()).user_agent("MailTidy/0.1").build().ok()?;
            let ask = http.get(address).bearer_auth(token).header(header::ACCEPT, "text/event-stream").send();
            tokio::time::timeout(Duration::from_secs(60), ask).await.ok()?.ok()
        }).ok_or_else(failed)?;
        if answer.status().is_server_error() || answer.status().as_u16() == 429 {
            return Err(failed());
        }
        let is_stream = answer.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|kind| kind.starts_with("text/event-stream"));
        // The sign-in worked just before this, so a refusal is about the stream.
        Ok((answer.status().is_success() && is_stream).then(|| Listener(How::Stream { events: Events::new(answer), runtime })))
    }

    /// `reader` has the inbox open, which holds `count` messages.
    pub(crate) fn idle(reader: Reader, count: u32, words: &'static Words) -> Self {
        Listener(How::Idle { reader, count, words })
    }

    /// Whether the service says when something changes, or has to be asked.
    pub fn is_told(&self) -> bool {
        !matches!(self.0, How::Every(_))
    }

    /// Waits until it is time to look, for some minutes at most. After an error, or
    /// `Word::Woke`, this can't be used again.
    pub fn wait(&mut self, stop: &dyn Fn() -> bool) -> Result<Word, Problem> {
        let lost = || Problem::new(Kind::Offline, "The connection that waits for new mail was cut. The app connects again by itself.");
        match &mut self.0 {
            How::Stream { events, runtime } => match runtime.block_on(sliced(events.next(), SILENCE, stop)) {
                Ok(Some(true)) => Ok(Word::Look),
                Ok(Some(false)) => Ok(Word::Quiet),
                // Not even a ping came, or the service hung up.
                Err(Word::Quiet) | Ok(None) => Err(lost()),
                Err(word) => Ok(word),
            },
            How::Idle { reader, count, words } => reader.idle(count, RENEW, stop).map_err(|trouble| match trouble {
                Trouble::Lost | Trouble::Unreadable => lost(),
                other => words.problem(other),
            }),
            How::Every(time) => {
                let until = Instant::now() + *time;
                let mut before = SystemTime::now();
                while Instant::now() < until {
                    if stop() {
                        return Ok(Word::Stopped);
                    }
                    std::thread::sleep(SLICE.min(until.saturating_duration_since(Instant::now())));
                    if slept(&mut before) {
                        break;
                    }
                }
                Ok(Word::Look)
            }
        }
    }
}

/// Whether far more time went by than a slice. The other clock stands still during sleep.
fn slept(before: &mut SystemTime) -> bool {
    let now = SystemTime::now();
    let long = now.duration_since(*before).is_ok_and(|gone| gone > ASLEEP);
    *before = now;
    long
}

/// The result of `work`, or why it was given up: `Quiet` after `most`.
pub(crate) async fn sliced<T>(work: impl Future<Output = T>, most: Duration, stop: &dyn Fn() -> bool) -> Result<T, Word> {
    let mut work = pin!(work);
    let until = Instant::now() + most;
    let mut before = SystemTime::now();
    loop {
        if let Ok(done) = tokio::time::timeout(SLICE, &mut work).await {
            return Ok(done);
        }
        if stop() {
            return Err(Word::Stopped);
        }
        if slept(&mut before) {
            return Err(Word::Woke);
        }
        if Instant::now() >= until {
            return Err(Word::Quiet);
        }
    }
}

struct Events {
    answer: Response,
    lines: Lines,
}

impl Events {
    fn new(answer: Response) -> Self {
        Events { answer, lines: Lines::default() }
    }

    /// Whether the next thing it says is that something changed. A ping isn't. None if the
    /// connection ended.
    async fn next(&mut self) -> Option<bool> {
        let bytes = self.answer.chunk().await.ok()??;
        Some(self.lines.changed(&bytes))
    }
}

/// Finds `event: state` in what arrives, and keeps no more than the start of one line.
#[derive(Default)]
struct Lines {
    line: Vec<u8>,
}

impl Lines {
    const LONGEST: usize = 32;

    fn changed(&mut self, bytes: &[u8]) -> bool {
        let mut found = false;
        for byte in bytes {
            if matches!(byte, b'\n' | b'\r') {
                found |= self.line.strip_prefix(b"event:").is_some_and(|name| name.trim_ascii() == b"state");
                self.line.clear();
            } else if self.line.len() < Self::LONGEST {
                self.line.push(*byte);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A stand-in that answers one request with `says`, and then hangs up.
    fn stream(status: &str, kind: &str, says: &'static [&'static str]) -> Result<Option<Listener>, Problem> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = Url::parse(&format!("http://{}/events", listener.local_addr().unwrap())).unwrap();
        let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n");
        std::thread::spawn(move || {
            let mut out = listener.accept().unwrap().0;
            let lines: Vec<String> = BufReader::new(out.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
            assert!(lines[0].starts_with("GET /events ") && lines.iter().any(|l| l.eq_ignore_ascii_case("authorization: Bearer secret")));
            out.write_all(head.as_bytes()).unwrap();
            for one in says {
                out.write_all(one.as_bytes()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        Listener::stream(address, "secret")
    }

    #[test]
    fn a_stream_says_when_to_look_and_a_lost_one_is_an_error() {
        let mut listener = stream("200", "text/event-stream;charset=utf-8", &["event: ping\ndata: {}\n\n", "id: 1\r\nevent: st", "ate\r\ndata: {\"changed\":{}}\r\n\r\n"]).unwrap().unwrap();
        assert!(listener.is_told());
        let mut wait = || listener.wait(&|| false).map_err(|e| e.kind);
        assert_eq!([wait(), wait(), wait()], [Ok(Word::Quiet), Ok(Word::Quiet), Ok(Word::Look)]);
        assert_eq!(wait(), Err(Kind::Offline));
    }

    #[test]
    fn without_a_stream_the_service_is_asked_instead() {
        assert!(stream("403", "application/json", &["{}"]).unwrap().is_none());
        assert!(stream("200", "text/html", &["<p>"]).unwrap().is_none());
        assert_eq!(stream("503", "text/html", &[]).err().unwrap().kind, Kind::Offline);
        let mut asking = Listener::every(Duration::from_millis(5));
        assert!(!asking.is_told());
        assert_eq!((asking.wait(&|| false), Listener::every(OFTEN).wait(&|| true)), (Ok(Word::Look), Ok(Word::Stopped)));
    }

    #[test]
    fn an_endless_line_takes_no_memory() {
        let mut lines = Lines::default();
        for _ in 0..1_000 {
            assert!(!lines.changed(&[b'x'; 1_000]));
        }
        assert!(lines.line.capacity() <= 2 * Lines::LONGEST);
        assert!(!lines.changed(b"event: state-of-things\ndata: event: state\n") && lines.changed(b"event:state\n"));
    }
}
