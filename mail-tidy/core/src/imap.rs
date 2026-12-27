//! Reads mail over IMAP (RFC 3501), for any service that offers it.
//!
//! `Reader` can't change mail: it asks only what `Question` can describe. Folders
//! are opened with EXAMINE, which is read-only, and mail is fetched with
//! BODY.PEEK, which doesn't mark it as read. What can change mail is `Changer`,
//! apart from this, in `change`.
//!
//! Every answer passes `Guarded` before the library reads it, because a sender
//! decides how deeply a message is nested and the library has no limit. The
//! library's own `fetch` isn't used: it takes a refusal for an empty answer.
//! Its errors aren't shown either, because they quote what couldn't be read.

use async_imap::imap_proto::{AttributeValue, Capability, Response, ResponseCode, Status};
use async_imap::{error::Error, Client, Session};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use std::fmt::Debug;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

use crate::waiting::{sliced, Word};

mod change;
mod filer;
#[cfg(feature = "phone")]
pub(crate) mod phone;
pub(crate) mod mail;
mod service;
pub(crate) use change::{Changer, Copied, Spot};
#[cfg(feature = "phone")]
pub(crate) use change::Label;
pub(crate) use filer::for_filing;
pub use filer::Filer;
pub(crate) use service::{Login, Words};

/// For each step: connecting, asking, and each part of an answer.
const PATIENCE: Duration = Duration::from_secs(60);
/// Deeper than any real message, and far less than fills the stack.
const MAX_DEPTH: usize = 50;
/// More than the largest thing asked for: a picture of 2 MB, as text.
const MAX_LITERAL: usize = 4 * 1024 * 1024;
/// For one answer, apart from its literals. A folder's name or a message's structure is far shorter.
const MAX_LINE: usize = 1024 * 1024;

/// Why something couldn't be read. After all but `Refused`, the connection is of no more use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The user name or password wasn't accepted.
    SignIn,
    /// The service answered that it won't do this.
    Refused,
    /// Not reached, cut off, or too slow.
    Lost,
    /// An answer that is malformed, or beyond the limits above.
    Unreadable,
    /// The server couldn't prove that it is the one asked for.
    #[cfg(feature = "phone")]
    Untrusted,
}

/// Everything this app can ask a mail service over IMAP.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Question<'a> {
    Abilities,
    Folders,
    /// Opens a folder for reading only. The name is as the service gave it.
    Open(&'a str),
    /// The number, date and marks of every message in the open folder.
    Everything,
    /// Whether one message is still there, and its marks.
    Marks(u32),
    /// Who these messages went to.
    Recipients(&'a [u32]),
    /// The headers the rules need, and this many bytes from the start of the text.
    Summaries(&'a [u32], usize),
    /// One message's whole header, up to this many bytes.
    Header(u32, usize),
    /// Which parts a message has, without what is in them.
    Structure(u32),
    /// The headers of some parts, which name attachments and say how a text is encoded.
    PartHeaders(u32, &'a [String]),
    /// One part, up to this many bytes.
    Part(u32, &'a str, usize),
    /// To be told when something changes in the open folder, until `ENOUGH`.
    Wait,
    #[cfg(feature = "phone")]
    More(phone::More<'a>),
}

/// Ends `Question::Wait`. The one thing sent without a tag.
const ENOUGH: &str = "DONE";

/// Received shows where the headers of the service end: see `phishing::read_icloud_auth`.
const SUMMARY_HEADERS: &str =
    "FROM REPLY-TO SUBJECT LIST-UNSUBSCRIBE LIST-ID MIME-VERSION CONTENT-TYPE CONTENT-TRANSFER-ENCODING AUTHENTICATION-RESULTS RECEIVED";

impl Question<'_> {
    fn command(&self) -> Result<String, Trouble> {
        let numbers = |all: &[u32]| all.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        Ok(match self {
            Question::Abilities => "CAPABILITY".into(),
            Question::Folders => r#"LIST "" "*""#.into(),
            Question::Open(folder) => format!("EXAMINE {}", quoted(folder)?),
            Question::Everything => "UID FETCH 1:* (UID INTERNALDATE FLAGS)".into(),
            Question::Marks(uid) => format!("UID FETCH {uid} (UID FLAGS)"),
            Question::Recipients(uids) => format!("UID FETCH {} (UID BODY.PEEK[HEADER.FIELDS (TO CC BCC)])", numbers(uids)),
            Question::Summaries(uids, most) => {
                format!("UID FETCH {} (UID BODY.PEEK[HEADER.FIELDS ({SUMMARY_HEADERS})] BODY.PEEK[TEXT]<0.{most}>)", numbers(uids))
            }
            Question::Header(uid, most) => format!("UID FETCH {uid} (UID BODY.PEEK[HEADER]<0.{most}>)"),
            Question::Structure(uid) => format!("UID FETCH {uid} (UID BODYSTRUCTURE)"),
            Question::PartHeaders(uid, parts) => {
                let wanted: Result<Vec<_>, _> = parts.iter().map(|p| Ok(format!("BODY.PEEK[{}.MIME]", part_number(p)?))).collect();
                format!("UID FETCH {uid} (UID {})", wanted?.join(" "))
            }
            Question::Wait => "IDLE".into(),
            Question::Part(uid, part, most) => format!("UID FETCH {uid} (UID BODY.PEEK[{}]<0.{most}>)", part_number(part)?),
            #[cfg(feature = "phone")]
            Question::More(question) => question.command()?,
        })
    }
}

/// A folder's name inside a command. Others can choose the name of a shared
/// folder, so one that could end the command early is refused.
fn quoted(name: &str) -> Result<String, Trouble> {
    if name.is_empty() || !name.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        return Err(Trouble::Refused);
    }
    Ok(format!("\"{}\"", name.replace('\\', r"\\").replace('"', "\\\"")))
}

/// A folder's name as people read it. IMAP writes other letters than English
/// ones as UTF-16 in base64, between `&` and `-` (RFC 3501, 5.1.3). A name that
/// breaks these rules stays as it is.
pub(crate) fn readable(name: &str) -> String {
    let decode = || {
        let mut pieces = name.split('&');
        let mut out = pieces.next()?.to_string();
        for piece in pieces {
            let (coded, rest) = piece.split_once('-')?;
            if coded.is_empty() {
                out.push('&');
            } else {
                let bytes = STANDARD_NO_PAD.decode(coded.replace(',', "/")).ok()?;
                let units: Vec<u16> = bytes.as_chunks().0.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
                out += &String::from_utf16(&units).ok()?;
            }
            out += rest;
        }
        Some(out)
    };
    decode().unwrap_or_else(|| name.to_string())
}

/// A part's place in its message, such as `1.2`.
fn part_number(part: &str) -> Result<&str, Trouble> {
    let ok = part.split('.').all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if ok { Ok(part) } else { Err(Trouble::Refused) }
}

pub(crate) trait Wire: AsyncRead + AsyncWrite + Unpin + Send + Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Debug> Wire for T {}

/// A signed-in connection that can only read.
pub(crate) struct Reader {
    session: Session<Guarded<Box<dyn Wire>>>,
    /// After `session`, so that it is still there when that one closes.
    runtime: Runtime,
}

impl Reader {
    /// The password goes out only over TLS, to the host named here.
    pub(crate) fn connect(host: &str, port: u16, user: &str, password: &str) -> Result<Self, Trouble> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| Trouble::Lost)?;
        let session = runtime.block_on(async {
            let wire = in_time(open(host, port)).await??;
            let mut client = Client::new(Guarded::new(wire));
            let greeting = in_time(client.read_response()).await?.map_err(trouble)?.ok_or(Trouble::Lost)?;
            if !matches!(greeting.parsed(), Response::Data { status: Status::Ok, .. }) {
                return Err(Trouble::Lost);
            }
            in_time(client.login(user, password)).await?.map_err(|(why, _)| match why {
                Error::No(_) | Error::Validate(_) => Trouble::SignIn,
                Error::Io(e) => trouble(e),
                _ => Trouble::Lost,
            })
        })?;
        Ok(Reader { session, runtime })
    }

    /// Hands each part of the answer to `each`. Fails unless the service says that
    /// the answer is complete.
    pub(crate) fn ask(&mut self, question: Question, mut each: impl FnMut(&Response)) -> Result<(), Trouble> {
        self.run(&question.command()?, |part| {
            if !matches!(part, Response::Done { .. }) {
                each(part);
            }
        })
    }

    /// The same for a finished command. `each` gets the final line too.
    fn run(&mut self, command: &str, mut each: impl FnMut(&Response)) -> Result<(), Trouble> {
        let session = &mut self.session;
        self.runtime.block_on(async {
            let id = in_time(session.run_command(command)).await?.map_err(|_| Trouble::Lost)?;
            loop {
                let answer = in_time(session.read_response()).await?.map_err(trouble)?.ok_or(Trouble::Lost)?;
                match answer.parsed() {
                    done @ Response::Done { tag, status, .. } if *tag == id => {
                        if *status != Status::Ok {
                            return Err(Trouble::Refused);
                        }
                        each(done);
                        return Ok(());
                    }
                    Response::Data { status: Status::Bye, .. } => return Err(Trouble::Lost),
                    part => each(part),
                }
            }
        })
    }

    /// What the service says it can do, now that someone is signed in.
    pub(crate) fn abilities(&mut self) -> Result<Vec<String>, Trouble> {
        let mut abilities = Vec::new();
        self.ask(Question::Abilities, |part| {
            if let Response::Capabilities(all) = part {
                abilities.extend(all.iter().map(|a| match a {
                    Capability::Imap4rev1 => "IMAP4rev1".to_string(),
                    Capability::Auth(way) => format!("AUTH={way}"),
                    Capability::Atom(name) => name.to_string(),
                }));
            }
        })?;
        Ok(abilities)
    }

    /// Waits until something changes in the open folder, for `most` at the longest. `count`
    /// is how many messages it held, and is kept up to date. After an error, or anything
    /// but `Look` and `Quiet`, the connection is of no more use.
    pub(crate) fn idle(&mut self, count: &mut u32, most: Duration, stop: &dyn Fn() -> bool) -> Result<Word, Trouble> {
        use async_imap::imap_proto::MailboxDatum::Exists;
        let mut is_news = |part: &Response| match part {
            // Some services repeat the number whenever the waiting starts.
            Response::MailboxData(Exists(now)) => std::mem::replace(count, *now) != *now,
            Response::Expunge(_) | Response::Fetch(..) => true,
            _ => false,
        };
        let session = &mut self.session;
        self.runtime.block_on(async {
            let id = in_time(session.run_command(Question::Wait.command()?)).await?.map_err(|_| Trouble::Lost)?;
            let mut news = false;
            loop {
                let answer = in_time(session.read_response()).await?.map_err(trouble)?.ok_or(Trouble::Lost)?;
                match answer.parsed() {
                    Response::Continue { .. } => break,
                    Response::Done { tag, .. } if *tag == id => return Err(Trouble::Refused),
                    Response::Data { status: Status::Bye, .. } => return Err(Trouble::Lost),
                    part => news |= is_news(part),
                }
            }
            let until = Instant::now() + most;
            while !news {
                let left = until.saturating_duration_since(Instant::now());
                match sliced(session.read_response(), left, stop).await {
                    Ok(answer) => match answer.map_err(trouble)?.ok_or(Trouble::Lost)?.parsed() {
                        Response::Data { status: Status::Bye, .. } => return Err(Trouble::Lost),
                        part => news = is_news(part),
                    },
                    Err(Word::Quiet) => break,
                    Err(word) => return Ok(word),
                }
            }
            in_time(session.run_command_untagged(ENOUGH)).await?.map_err(|_| Trouble::Lost)?;
            loop {
                let answer = in_time(session.read_response()).await?.map_err(trouble)?.ok_or(Trouble::Lost)?;
                match answer.parsed() {
                    Response::Done { tag, status, .. } if *tag == id => {
                        return if *status == Status::Ok { Ok(if news { Word::Look } else { Word::Quiet }) } else { Err(Trouble::Refused) };
                    }
                    part => news |= is_news(part),
                }
            }
        })
    }

    /// Whether a message of the open folder is marked as read. None if it is gone,
    /// or marked for deletion.
    pub(crate) fn is_read(&mut self, uid: u32) -> Result<Option<bool>, Trouble> {
        let mut read = None;
        self.ask(Question::Marks(uid), |part| {
            let Response::Fetch(_, values) = part else { return };
            let ours = values.iter().any(|v| matches!(v, AttributeValue::Uid(u) if *u == uid));
            let flags = values.iter().find_map(|v| if let AttributeValue::Flags(all) = v { Some(all) } else { None });
            if let Some(flags) = flags.filter(|_| ours) {
                let has = |flag: &str| flags.iter().any(|f| f.eq_ignore_ascii_case(flag));
                read = (!has("\\Deleted")).then(|| has("\\Seen"));
            }
        })?;
        Ok(read)
    }

    /// Opens a folder. Returns the mark that says whether message numbers from
    /// earlier still mean the same, and how many messages there are.
    pub(crate) fn open(&mut self, folder: &str) -> Result<(u32, u32), Trouble> {
        let opened = self.enter(&Question::Open(folder).command()?)?;
        Ok((opened.validity, opened.count))
    }

    fn enter(&mut self, command: &str) -> Result<Opened, Trouble> {
        use async_imap::imap_proto::MailboxDatum::Exists;
        let (mut validity, mut count, mut next, mut changes) = (None, 0, 0, None);
        self.run(command, |part| match part {
            Response::Data { outcome, .. } => match outcome.code {
                Some(ResponseCode::UidValidity(v)) => validity = Some(v),
                Some(ResponseCode::UidNext(v)) => next = v,
                Some(ResponseCode::HighestModSeq(v)) => changes = Some(v),
                _ => {}
            },
            Response::MailboxData(Exists(n)) => count = *n,
            _ => {}
        })?;
        Ok(Opened { validity: validity.ok_or(Trouble::Refused)?, count, next, changes })
    }
}

/// What a service says about a folder when it is opened.
#[cfg_attr(not(feature = "phone"), allow(dead_code))]
struct Opened {
    validity: u32,
    count: u32,
    /// The number that the next new message gets, or zero if the service didn't say.
    next: u32,
    /// Grows with every change in the folder, where the service counts them (CONDSTORE).
    changes: Option<u64>,
}

async fn in_time<T>(work: impl Future<Output = T>) -> Result<T, Trouble> {
    tokio::time::timeout(PATIENCE, work).await.map_err(|_| Trouble::Lost)
}

/// The parser's failures arrive as `Other`, and what `Guarded` refuses as
/// `InvalidData`. The rest are problems with the connection.
fn trouble(e: io::Error) -> Trouble {
    match e.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::Other => Trouble::Unreadable,
        _ => Trouble::Lost,
    }
}

async fn open(host: &str, port: u16) -> Result<Box<dyn Wire>, Trouble> {
    let plain = TcpStream::connect((host, port)).await.map_err(|_| Trouble::Lost)?;
    // Commands are short, and each one waits for the answer to the last.
    plain.set_nodelay(true).map_err(|_| Trouble::Lost)?;
    if cfg!(test) && host == "127.0.0.1" {
        return Ok(Box::new(plain));
    }
    secure(host, plain).await
}

#[cfg(not(feature = "phone"))]
async fn secure(host: &str, plain: TcpStream) -> Result<Box<dyn Wire>, Trouble> {
    let tls = tokio_native_tls::native_tls::TlsConnector::new().map_err(|_| Trouble::Lost)?;
    let wire = tokio_native_tls::TlsConnector::from(tls).connect(host, plain).await.map_err(|_| Trouble::Lost)?;
    Ok(Box::new(wire))
}

/// Trusts Mozilla's list of certificate authorities, as the app's HTTPS does on
/// Android, and not the phone's. So a server with a private certificate is refused.
#[cfg(feature = "phone")]
async fn secure(host: &str, plain: TcpStream) -> Result<Box<dyn Wire>, Trouble> {
    use tokio_rustls::rustls::{crypto::aws_lc_rs, pki_types::ServerName, ClientConfig, RootCertStore};
    let name = ServerName::try_from(host.to_string()).map_err(|_| Trouble::Lost)?;
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let settings = ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into()).with_safe_default_protocol_versions();
    #[cfg_attr(not(feature = "stand-in"), allow(unused_mut))]
    let mut settings = settings.map_err(|_| Trouble::Lost)?.with_root_certificates(roots).with_no_client_auth();
    #[cfg(feature = "stand-in")]
    stand_in::trust(host, &mut settings);
    let wire = tokio_rustls::TlsConnector::from(std::sync::Arc::new(settings)).connect(name, plain).await;
    wire.map(|wire| Box::new(wire) as Box<dyn Wire>).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { Trouble::Untrusted } else { Trouble::Lost })
}

#[cfg(feature = "stand-in")]
mod stand_in;

/// Passes on what the service sends, unless it is nested too deeply or too long.
#[derive(Debug)]
struct Guarded<S> {
    inner: S,
    shape: Shape,
}

impl<S> Guarded<S> {
    fn new(inner: S) -> Self {
        Guarded { inner, shape: Shape::default() }
    }
}

/// Where in an answer the next byte is, as far as its limits need to know.
#[derive(Debug, Default)]
struct Shape {
    place: Place,
    depth: usize,
    /// Bytes since the answer began, apart from its literals.
    line: usize,
}

#[derive(Clone, Copy, Debug, Default)]
enum Place {
    #[default]
    Plain,
    Quoted,
    /// After a backslash in quotes.
    Escaped,
    /// In the `{123}` that announces a literal.
    Size(usize),
    /// After its closing bracket. Only a line break makes it a literal.
    Announced(usize),
    /// This many bytes of a literal are left, and none of them has a meaning here.
    Literal(usize),
}

impl Shape {
    fn check(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        let mut rest = bytes;
        while let Some((&byte, after)) = rest.split_first() {
            if let Place::Literal(left) = self.place {
                let skipped = left.min(rest.len());
                self.place = if skipped == left { Place::Plain } else { Place::Literal(left - skipped) };
                rest = &rest[skipped..];
                continue;
            }
            self.step(byte)?;
            rest = after;
        }
        Ok(())
    }

    fn step(&mut self, byte: u8) -> Result<(), &'static str> {
        self.line += 1;
        if self.line > MAX_LINE {
            return Err("an answer is too long");
        }
        self.place = match (self.place, byte) {
            (Place::Announced(size), b'\r') => Place::Announced(size),
            (Place::Announced(0), b'\n') => Place::Plain,
            (Place::Announced(size), b'\n') => Place::Literal(size),
            // Nothing in quotes can hold a line break, so this ends the answer in any case.
            (_, b'\n') => {
                (self.depth, self.line) = (0, 0);
                Place::Plain
            }
            (Place::Quoted, b'\\') => Place::Escaped,
            (Place::Quoted, b'"') => Place::Plain,
            (Place::Quoted | Place::Escaped, _) => Place::Quoted,
            (Place::Size(size), b'0'..=b'9') => {
                let size = size * 10 + usize::from(byte - b'0');
                if size > MAX_LITERAL {
                    return Err("part of an answer is too large");
                }
                Place::Size(size)
            }
            (Place::Size(size), b'}') => Place::Announced(size),
            (_, b'"') => Place::Quoted,
            (_, b'{') => Place::Size(0),
            (_, b'(') => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("an answer is nested too deeply");
                }
                Place::Plain
            }
            (_, b')') => {
                self.depth = self.depth.saturating_sub(1);
                Place::Plain
            }
            _ => Place::Plain,
        };
        Ok(())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Guarded<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let read = Pin::new(&mut self.inner).poll_read(cx, buffer);
        if let Poll::Ready(Ok(())) = read {
            if let Err(why) = self.shape.check(&buffer.filled()[before..]) {
                buffer.set_filled(before);
                return Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, why)));
            }
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Guarded<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// What was asked, in order, without the tags and the sign-in.
    pub(crate) type Log = Arc<Mutex<Vec<String>>>;

    /// A stand-in mail service on this computer. `answer` gets each command and
    /// returns what comes before the final line, and that line without its tag.
    pub(crate) fn fake_service(answer: impl Fn(&str) -> (Vec<u8>, String) + Send + Sync + 'static) -> (u16, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Log::default();
        let (seen, answer) = (log.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut out, seen, answer) = (stream.unwrap(), seen.clone(), answer.clone());
                out.set_nodelay(true).unwrap();
                std::thread::spawn(move || {
                    let reader = BufReader::new(out.try_clone().unwrap());
                    out.write_all(b"* OK ready\r\n").unwrap();
                    for line in reader.lines() {
                        let Ok(line) = line else { return };
                        let (tag, command) = line.split_once(' ').unwrap();
                        if !command.starts_with("LOGIN ") {
                            seen.lock().unwrap().push(command.to_string());
                        }
                        let (before, last) = answer(command);
                        // The other side may have hung up on purpose.
                        if out.write_all(&before).and_then(|()| out.write_all(format!("{tag} {last}\r\n").as_bytes())).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, log)
    }

    fn ok(before: &str) -> (Vec<u8>, String) {
        (before.as_bytes().to_vec(), "OK done".into())
    }

    fn reader(answer: impl Fn(&str) -> (Vec<u8>, String) + Send + Sync + 'static) -> (Reader, Log) {
        let (port, log) = fake_service(answer);
        (Reader::connect("127.0.0.1", port, "pat", "secret").unwrap(), log)
    }

    #[test]
    fn every_question_is_one_that_only_reads() {
        let parts = ["1".to_string(), "2.1".to_string()];
        let all = [
            (Question::Abilities, "CAPABILITY"),
            (Question::Wait, "IDLE"),
            (Question::Folders, r#"LIST "" "*""#),
            (Question::Open("Sent Messages"), r#"EXAMINE "Sent Messages""#),
            (Question::Everything, "UID FETCH 1:* (UID INTERNALDATE FLAGS)"),
            (Question::Marks(7), "UID FETCH 7 (UID FLAGS)"),
            (Question::Recipients(&[3, 5]), "UID FETCH 3,5 (UID BODY.PEEK[HEADER.FIELDS (TO CC BCC)])"),
            (
                Question::Summaries(&[7], 2048),
                "UID FETCH 7 (UID BODY.PEEK[HEADER.FIELDS (FROM REPLY-TO SUBJECT LIST-UNSUBSCRIBE LIST-ID MIME-VERSION CONTENT-TYPE \
                 CONTENT-TRANSFER-ENCODING AUTHENTICATION-RESULTS RECEIVED)] BODY.PEEK[TEXT]<0.2048>)",
            ),
            (Question::Header(7, 99), "UID FETCH 7 (UID BODY.PEEK[HEADER]<0.99>)"),
            (Question::Structure(7), "UID FETCH 7 (UID BODYSTRUCTURE)"),
            (Question::PartHeaders(7, &parts), "UID FETCH 7 (UID BODY.PEEK[1.MIME] BODY.PEEK[2.1.MIME])"),
            (Question::Part(7, "2.1", 99), "UID FETCH 7 (UID BODY.PEEK[2.1]<0.99>)"),
        ];
        for (question, command) in all {
            assert_eq!(question.command().unwrap(), command);
        }
    }

    #[test]
    fn a_name_cannot_add_a_command() {
        assert_eq!(Question::Open(r#"a"b\c"#).command().unwrap(), r#"EXAMINE "a\"b\\c""#);
        for bad in ["", "a\r\nx DELETE INBOX", "a\nb", "a\0b", "Entwürfe"] {
            assert_eq!(Question::Open(bad).command(), Err(Trouble::Refused), "{bad:?}");
        }
        for bad in ["", "1.", "1]", "1.MIME", "1 2", "TEXT"] {
            assert_eq!(Question::Part(1, bad, 9).command(), Err(Trouble::Refused), "{bad:?}");
            assert_eq!(Question::PartHeaders(1, &[bad.to_string()]).command(), Err(Trouble::Refused), "{bad:?}");
        }
    }

    #[test]
    fn folder_names_are_shown_as_people_wrote_them() {
        for (sent, shown) in [("Entw&APw-rfe \"2026\"", "Entwürfe \"2026\""), ("Tom &- Ann", "Tom & Ann"), ("&2D3cSQ-", "\u{1f449}"), ("&U,BTFw-", "台北")] {
            assert_eq!(readable(sent), shown);
        }
        for broken in ["A & B", "&APw", "&!!-", "&2D0-"] {
            assert_eq!(readable(broken), broken);
        }
    }

    #[test]
    fn a_refusal_is_not_an_empty_answer() {
        let (mut reader, _) = reader(|command| match command {
            "CAPABILITY" => ok("* CAPABILITY IMAP4rev1\r\n"),
            c if c.starts_with("LOGIN") => ok(""),
            _ => (Vec::new(), "NO [UNAVAILABLE] Secret words".into()),
        });
        assert_eq!(reader.ask(Question::Everything, |_| panic!("there was no answer")), Err(Trouble::Refused));
        let mut parts = 0;
        assert_eq!(reader.ask(Question::Abilities, |_| parts += 1), Ok(()));
        assert_eq!(parts, 1, "the connection still works after a refusal");
    }

    #[test]
    fn a_folder_needs_its_mark() {
        let (mut reader, _) = reader(|command| match command {
            r#"EXAMINE "INBOX""# => ok("* 12 EXISTS\r\n* OK [UIDVALIDITY 77] fine\r\n"),
            _ => ok("* 3 EXISTS\r\n"),
        });
        assert_eq!(reader.open("INBOX"), Ok((77, 12)));
        assert_eq!(reader.open("Other"), Err(Trouble::Refused));
    }

    #[test]
    fn a_wrong_password_is_told_from_a_lost_connection() {
        let (port, _) = fake_service(|_| (Vec::new(), "NO [AUTHENTICATIONFAILED] no".into()));
        assert_eq!(Reader::connect("127.0.0.1", port, "pat", "wrong").err(), Some(Trouble::SignIn));
        assert_eq!(Reader::connect("127.0.0.1", port, "pat", "wro\r\nng").err(), Some(Trouble::SignIn));
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(Reader::connect("127.0.0.1", closed, "pat", "x").err(), Some(Trouble::Lost));
    }

    #[test]
    fn a_hostile_message_cannot_crash_the_app() {
        let deep = |levels: usize| format!("* 1 FETCH (UID 1 BODYSTRUCTURE {}{})\r\n", "(".repeat(levels), ")".repeat(levels));
        for bad in [deep(10_000), deep(1_000_000), "* 1 FETCH (UID 1 BODY[] {999999999}\r\n".into(), format!("* 1 FETCH ({}", "x".repeat(MAX_LINE + 1))] {
            let (mut reader, _) = reader(move |command| if command.starts_with("LOGIN") { ok("") } else { ok(&bad) });
            assert_eq!(reader.ask(Question::Structure(1), |_| {}), Err(Trouble::Unreadable));
        }
    }

    /// The same bytes have to be judged alike however the network cuts them.
    fn check(answer: &str) -> bool {
        let whole = Shape::default().check(answer.as_bytes()).is_ok();
        let mut shape = Shape::default();
        assert_eq!(answer.bytes().all(|b| shape.check(&[b]).is_ok()), whole);
        whole
    }

    #[test]
    fn only_brackets_with_a_meaning_count() {
        let many = "(".repeat(MAX_DEPTH + 1);
        assert!(!check(&many));
        assert!(check(&format!("{}\r\n", "()".repeat(500))));
        assert!(check(&format!("\"{many}\"\r\n")), "in quotes");
        assert!(check(&format!("\"\\\"{many}\"\r\n")), "after an escaped quote");
        assert!(!check(&format!("\"\\\\\"{many}")), "after quotes that ended");
        assert!(check(&format!("({{{}}}\r\n{many})\r\n", many.len())), "in a literal");
        assert!(!check(&format!("({{2}}\r\n(({many}")), "after a literal");
        assert!(!check(&format!("({{0}}\r\n{many}")), "after an empty literal");
        assert!(check(&format!("{}\r\n{}\r\n", "(".repeat(40), "(".repeat(40))), "each answer starts anew");
        assert!(!check(&format!("{}{{1}}\r\nx{}", "(".repeat(40), "(".repeat(40))), "a literal doesn't end an answer");
    }

    /// A stand-in that knows IDLE. It says each of `news` in turn, one for each time it is
    /// waited for, and hangs up after the last.
    fn idling(news: &'static [&'static str]) -> (Reader, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Log::default();
        let seen = log.clone();
        std::thread::spawn(move || {
            let mut out = listener.accept().unwrap().0;
            let mut lines = BufReader::new(out.try_clone().unwrap()).lines().map_while(Result::ok);
            out.write_all(b"* OK ready\r\n").unwrap();
            let sign_in = lines.next().unwrap();
            out.write_all(format!("{} OK in\r\n", sign_in.split(' ').next().unwrap()).as_bytes()).unwrap();
            for one in news {
                let Some(idle) = lines.next() else { return };
                let (tag, command) = idle.split_once(' ').unwrap();
                seen.lock().unwrap().push(command.into());
                out.write_all(format!("+ idling\r\n{one}").as_bytes()).unwrap();
                let Some(done) = lines.next() else { return };
                seen.lock().unwrap().push(done);
                out.write_all(format!("{tag} OK done\r\n").as_bytes()).unwrap();
            }
        });
        (Reader::connect("127.0.0.1", port, "pat", "secret").unwrap(), log)
    }

    #[test]
    fn waiting_ends_when_something_changes_and_asks_for_nothing_else() {
        let (mut reader, log) = idling(&["* 4 EXISTS\r\n", "* 5 EXISTS\r\n", "* 2 EXPUNGE\r\n", "* 1 FETCH (FLAGS (\\Seen))\r\n", "* OK Still here\r\n"]);
        let mut count = 4;
        let mut wait = |most| reader.idle(&mut count, Duration::from_millis(most), &|| false);
        assert_eq!(wait(100), Ok(Word::Quiet), "the number is the same as before");
        assert_eq!([wait(9_000), wait(9_000), wait(9_000)], [Ok(Word::Look); 3]);
        assert_eq!(wait(100), Ok(Word::Quiet));
        assert_eq!(wait(9_000), Err(Trouble::Lost), "the service hung up");
        assert_eq!(log.lock().unwrap()[..], ["IDLE", "DONE"].repeat(5));
    }

    #[test]
    fn waiting_can_be_stopped_and_refused() {
        let (mut reader, _) = idling(&[""]);
        assert_eq!(reader.idle(&mut 0, Duration::from_secs(60), &|| true), Ok(Word::Stopped));
        let (mut reader, _) = reader_that_refuses();
        assert_eq!(reader.idle(&mut 0, Duration::from_secs(60), &|| false), Err(Trouble::Refused));
    }

    fn reader_that_refuses() -> (Reader, Log) {
        reader(|command| if command.starts_with("LOGIN") { ok("") } else { (Vec::new(), "BAD unknown".into()) })
    }
}
