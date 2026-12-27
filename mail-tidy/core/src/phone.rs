//! What the phone app asks of a mail service. It is a mail client, so it may do
//! more than the desktop app: archive, move to Trash and star. Nothing here can
//! delete for good or send. The feature `phone` is off for the desktop app, so
//! that its program doesn't contain any of this.
//!
//! `Reading` can't change mail and `Changing` is a connection of its own, as S-5
//! in docs/closed asks. How each service does it is in `phone::imap` (every
//! service with IMAP), `phone::gmail` (changes in Gmail, whose folders are labels)
//! and `jmap::phone` (Fastmail).

use crate::accounts::{Account, Store};
use crate::filing::Service;
use crate::imap::{Login, Words};
use crate::marks::Mark;
use crate::phishing::Body;
use crate::problem::{Kind, Problem};
use crate::source::{Header, Source};
use crate::{clean_address, icloud, jmap, DateTime, Mailbox, Message, People, Provider, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub use crate::imap::mail::Role;

mod gmail;
mod imap;
pub mod tidy;

/// Of the newest mail outside the inbox. The rules need it to know the senders.
pub(crate) const KEEP: usize = 5_000;
/// The same for each of the person's own folders, where there are many.
pub(crate) const KEEP_IN_FOLDER: usize = 500;
pub(crate) const KEEP_TRASH: usize = 2_000;
pub(crate) const KEEP_SPAM: usize = 500;
pub(crate) const MAX_SENT: usize = 5_000;
/// Shown first, before anything else is read.
pub(crate) const FIRST: usize = 200;
/// How much older mail is read in one go.
pub(crate) const OLDER: usize = 1_000;
pub(crate) const PAGE: usize = 200;
pub(crate) const MAX_FOUND: usize = 100;
/// More than mail services let anyone send.
pub(crate) const MAX_ATTACHMENT: usize = 50 * 1024 * 1024;

/// Set once the app knows who the person writes to. Until then no message can be
/// put in a group, because friends would look like strangers.
pub const PEOPLE_READ: &str = "people-read";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub parent: Option<String>,
    /// Its own name, made safe to show.
    pub name: String,
    pub role: Role,
    /// Every message is in here, whatever else it is in, unless it is in Trash or Spam.
    pub holds_all: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub unread: bool,
    pub starred: bool,
    pub answered: bool,
    /// Another app marked it for deletion, though it is still in its folder.
    pub deleted: bool,
}

impl Marks {
    pub(crate) fn of(m: &Message) -> Self {
        Marks { unread: m.unread, starred: m.pinned, answered: m.answered, deleted: false }
    }
}

/// The copy of the mailbox on the phone, which `Reading::sync` brings up to date.
///
/// Ids are as the service has them now. Where a message was moved by the app, the
/// phone knows it by its first one: see `moved`.
pub trait Mirror {
    /// Something `sync` wants to know next time. Anything it can't read counts as nothing.
    fn state(&self, key: &str) -> Result<Option<String>, Problem>;
    fn set_state(&mut self, key: &str, value: &str) -> Result<(), Problem>;
    fn set_folders(&mut self, folders: &[Folder]) -> Result<(), Problem>;
    /// What is known to be in a folder, by its number there. Only for services that number mail.
    fn numbers(&self, folder: &str) -> Result<BTreeMap<u32, String>, Problem>;
    /// Every message there is.
    fn ids(&self) -> Result<Vec<String>, Problem>;
    fn has(&self, id: &str) -> Result<bool, Problem>;
    fn add(&mut self, message: Message, marks: Marks) -> Result<(), Problem>;
    /// A message that is known is in this folder, besides any others.
    fn put_in(&mut self, id: &str, folder: &str, number: u32) -> Result<(), Problem>;
    /// It is in these folders and no others.
    fn set_places(&mut self, id: &str, folders: &[String]) -> Result<(), Problem>;
    fn set_marks(&mut self, id: &str, marks: Marks) -> Result<(), Problem>;
    /// It isn't in the folder any more. A message in no folder is gone.
    fn take_out(&mut self, folder: &str, number: u32) -> Result<(), Problem>;
    fn remove(&mut self, id: &str) -> Result<(), Problem>;
    /// The folder numbers its messages anew, so what is known about it says nothing.
    fn forget_folder(&mut self, folder: &str) -> Result<(), Problem>;
    fn add_written_to(&mut self, addresses: &[String]) -> Result<(), Problem>;
    fn set_contacts(&mut self, addresses: &[String]) -> Result<(), Problem>;
    /// Something the person should know about how complete this is.
    fn notice(&mut self, text: String) -> Result<(), Problem>;
    fn progress(&mut self, what: &str, done: usize, of: usize);
    /// Saves everything so far, so that it isn't lost if the connection is. An
    /// error ends the sync.
    fn keep(&mut self) -> Result<(), Problem>;
}

/// One message in full.
#[derive(Clone, Debug, Default)]
pub struct Content {
    /// As the sender wrote it. Never show it before `phone_html` has cleaned it.
    pub html: String,
    pub plain: String,
    pub files: Vec<File>,
    /// What the rules found in it.
    pub body: Body,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// Names it to the service.
    pub part: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub content_id: String,
}

/// A signed-in connection that can only read.
pub trait Reading: Send {
    fn sync(&mut self, mirror: &mut dyn Mirror) -> Result<(), Problem>;
    /// Reads more of a folder's older mail. False if there is no more.
    fn older(&mut self, folder: &str, mirror: &mut dyn Mirror) -> Result<bool, Problem>;
    /// None if the message is gone. Pictures are only looked at for QR codes if
    /// `look_for_codes` says so.
    fn read(&mut self, id: &str, look_for_codes: bool) -> Result<Option<Content>, Problem>;
    fn headers(&mut self, id: &str) -> Result<Option<Vec<Header>>, Problem>;
    /// Downloads something from a message, up to `MAX_ATTACHMENT`.
    fn file(&mut self, id: &str, part: &str) -> Result<Vec<u8>, Problem>;
    /// Adds the newest messages with these words to `mirror` and returns their ids.
    fn search(&mut self, words: &str, mirror: &mut dyn Mirror) -> Result<Vec<String>, Problem>;
}

/// A signed-in connection that can change mail, as far as `tidy` asks.
pub trait Changing: Service {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem>;
    /// Whether moving a message somewhere takes it out of where it was.
    fn one_folder_only(&self) -> bool;
    /// Makes a folder for archived mail, where the service has none.
    fn make_archive(&mut self) -> Result<String, Problem>;
}

/// For a mail service outside this crate, as the tests of `mobile` have one.
impl From<&[Folder]> for crate::filing::Folders {
    fn from(all: &[Folder]) -> Self {
        use crate::filing::Role as Filing;
        let role = |role| match role {
            Role::Inbox => Filing::Inbox,
            Role::Archive => Filing::Archive,
            Role::Trash => Filing::Trash,
            Role::Spam => Filing::Spam,
            Role::Sent | Role::Drafts => Filing::Other,
            Role::Other => Filing::Folder,
        };
        crate::filing::Folders(all.iter().map(|f| crate::filing::Folder { id: f.id.clone(), parent: f.parent.clone(), name: f.name.clone(), role: role(f.role) }).collect())
    }
}

/// What signs in. The phone keeps it encrypted, with a key in Android's Keystore.
#[derive(Clone, Serialize, Deserialize)]
pub enum SignIn {
    Fastmail { token: String },
    /// `server` only for `Provider::Other`.
    Password { provider: Provider, address: String, password: String, server: Option<(String, u16)> },
}

const IMAP: u16 = 993;

impl SignIn {
    /// Fails before anything is sent if the address or server can't be right.
    fn login(&self) -> Result<(Login, Provider, String), Problem> {
        let SignIn::Password { provider, address, password, server } = self else { return Err("That isn't a password.".into()) };
        let address = clean_address(address);
        if address.is_empty() {
            return Err("Type the whole email address, such as name@example.com.".into());
        }
        // Google shows app passwords in groups of four, and people copy the spaces.
        let password = if *provider == Provider::Gmail { password.split_whitespace().collect() } else { password.trim().to_string() };
        if password.is_empty() || password.chars().any(char::is_control) {
            return Err("Type or paste the password again.".into());
        }
        let (host, port) = match (provider, server) {
            (Provider::Gmail, _) => ("imap.gmail.com".into(), IMAP),
            (Provider::Yahoo, _) => ("imap.mail.yahoo.com".into(), IMAP),
            (Provider::Other, Some((host, port))) => (server_name(host)?, *port),
            _ => return Err("Type the name of your mail service's server.".into()),
        };
        let login = Login { host, port, user: address.clone(), password, words: Words::of(*provider) };
        Ok((login, *provider, address))
    }
}

/// The name of a server the person typed. The password goes to it, so it has to be
/// a plain name, and TLS then checks that the server is the one with that name.
fn server_name(typed: &str) -> Result<String, Problem> {
    let name = typed.trim().trim_end_matches('.').to_lowercase();
    let stand_in = cfg!(any(test, feature = "stand-in")) && ["127.0.0.1", "localhost", "10.0.2.2"].contains(&name.as_str());
    if stand_in || crate::phishing::is_public_name(&name) {
        return Ok(name);
    }
    Err("Type only the server's name, such as imap.example.com.".into())
}

/// Signs in for reading, which also shows whose account it is.
pub fn reader(sign_in: &SignIn) -> Result<(Account, Box<dyn Reading>), Problem> {
    Ok(match sign_in {
        SignIn::Fastmail { token } => {
            let mail = jmap::phone::Mail::connect(token)?;
            (Account::new(Provider::Fastmail, mail.address()), Box::new(mail))
        }
        SignIn::Password { provider: Provider::ICloud, address, password, .. } => {
            let (address, login, reader) = icloud::sign_in(address, password).map_err(|why| Problem::new(Kind::SignIn, why))?;
            (Account::new(Provider::ICloud, &address), Box::new(imap::Mail::new(login, reader, Provider::ICloud, address)?))
        }
        SignIn::Password { .. } => {
            let (login, provider, address) = sign_in.login()?;
            let reader = login.connect().map_err(|why| login.words.problem(why))?;
            (Account::new(provider, &address), Box::new(imap::Mail::new(login, reader, provider, address)?))
        }
    })
}

/// Signs in for changing mail. `account` is the one it has to be for.
pub fn changer(sign_in: &SignIn, account: &Account) -> Result<Box<dyn Changing>, Problem> {
    Ok(match sign_in {
        SignIn::Fastmail { token } => Box::new(jmap::Changer::connect(token, &account.address)?),
        SignIn::Password { provider: Provider::ICloud, address, password, .. } => Box::new(icloud::Changer::connect(address, password)?),
        SignIn::Password { provider, .. } => {
            let (login, ..) = sign_in.login()?;
            let reader = login.connect().map_err(|why| login.words.problem(why))?;
            match provider {
                Provider::Gmail => Box::new(gmail::Changer::new(login, reader)?),
                _ => Box::new(crate::imap::Filer::new(login, reader)?),
            }
        }
    })
}

/// Fills in what the person said about this account's messages, and everyone known
/// from any account.
pub fn recall(store: &Store, account: &Account, everyone: &People, mailbox: &mut Mailbox, now: DateTime<Utc>) -> Result<(), String> {
    let flags = store.flags()?;
    let mut flagged = flags.on_messages(account);
    mailbox.people = People {
        marked: store.marks(Mark::Known)?,
        not_scam: store.marks(Mark::NotScam)?,
        not_spam: store.marks(Mark::NotSpam)?,
        flagged: flags.senders,
        flagged_sites: flags.sites,
        rules: store.custom_rules()?,
        ..everyone.clone()
    };
    let (cleared, set_aside) = (store.cleared_messages(account)?, store.messages_set_aside(account, now)?);
    for m in &mut mailbox.messages {
        m.recall(cleared.contains(&m.id), flagged.remove(&m.id));
        m.set_aside = set_aside.get(&m.id).cloned();
    }
    Ok(())
}

/// The messages whose text the rules need, doubtful ones first, and those of them
/// whose pictures may be looked at for QR codes.
pub fn worth_reading(mailbox: &Mailbox, now: DateTime<Utc>) -> (Vec<String>, HashSet<String>) {
    let (ids, _) = crate::phishing::to_read(&mailbox.messages, &mailbox.people, now);
    (ids, crate::phishing::from_strangers(&mailbox.messages, &mailbox.people))
}

/// The number in an id that says where a message is, for services that number mail.
pub fn number_in(id: &str) -> Option<u32> {
    id.split('-').nth(2)?.parse().ok()
}

/// The site an address leads to, as its owner registered it, and the whole host.
pub fn site_of(address: &str) -> Option<(String, String)> {
    let host = crate::phishing::web_host(&reqwest::Url::parse(address.trim()).ok()?)?;
    Some((crate::phishing::registered(&host).unwrap_or(&host).to_string(), host))
}

/// The site that a link's visible words name, if they name one.
pub fn site_named_in(words: &str) -> Option<String> {
    let host = crate::phishing::site_in(words)?;
    Some(crate::phishing::registered(&host).unwrap_or(&host).to_string())
}

/// Whether opening a file with this name could run something.
pub fn is_program(name: &str) -> bool {
    let found = crate::phishing::read_body("", "", [name]);
    found.program_attached || found.page_or_macro_attached
}

/// The words of a message, without what a person wouldn't see.
pub fn words_of(content: &Content) -> String {
    Source::new([], &content.html, &content.plain).text
}

/// Text from a sender or a mail service, made safe to show: see `clean_text`.
pub fn shown(text: &str, most: usize) -> String {
    crate::clean_text(text, most)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A copy of a mailbox in memory. What wasn't kept is lost when `lose` says so.
    #[derive(Clone, Default)]
    pub(crate) struct Held {
        pub states: BTreeMap<String, String>,
        pub folders: Vec<Folder>,
        pub messages: BTreeMap<String, (Message, Marks)>,
        /// The folder, the number there and the message.
        pub places: Vec<(String, u32, String)>,
        pub written_to: Vec<String>,
        pub contacts: Vec<String>,
        pub notices: Vec<String>,
        /// How many messages there were when the people became known.
        pub before_people: usize,
        kept: Option<Box<Held>>,
    }
    impl Held {
        /// As after the app was closed in the middle of something.
        pub(crate) fn lose(&mut self) {
            *self = *self.kept.take().unwrap_or_default();
        }
        pub(crate) fn folder(&self, name: &str) -> String {
            self.folders.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no folder {name}")).id.clone()
        }
        /// The subjects in a folder.
        pub(crate) fn inside(&self, name: &str) -> Vec<String> {
            let folder = self.folder(name);
            let mut found: Vec<_> = self.places.iter().filter(|(f, ..)| *f == folder).map(|(.., id)| self.messages[id].0.subject.clone()).collect();
            found.sort();
            found
        }
        pub(crate) fn id_of(&self, subject: &str) -> String {
            self.messages.iter().find(|(_, (m, _))| m.subject == subject).unwrap_or_else(|| panic!("no message {subject}")).0.clone()
        }
        fn drop_homeless(&mut self) {
            let places = &self.places;
            self.messages.retain(|id, _| places.iter().any(|(.., p)| p == id));
        }
    }
    impl Mirror for Held {
        fn state(&self, key: &str) -> Result<Option<String>, Problem> {
            Ok(self.states.get(key).cloned())
        }
        fn set_state(&mut self, key: &str, value: &str) -> Result<(), Problem> {
            if key == PEOPLE_READ && !self.states.contains_key(key) {
                self.before_people = self.messages.len();
            }
            self.states.insert(key.into(), value.into());
            Ok(())
        }
        fn set_folders(&mut self, folders: &[Folder]) -> Result<(), Problem> {
            self.folders = folders.to_vec();
            Ok(())
        }
        fn numbers(&self, folder: &str) -> Result<BTreeMap<u32, String>, Problem> {
            Ok(self.places.iter().filter(|(f, ..)| f == folder).map(|(_, n, id)| (*n, id.clone())).collect())
        }
        fn ids(&self) -> Result<Vec<String>, Problem> {
            Ok(self.messages.keys().cloned().collect())
        }
        fn has(&self, id: &str) -> Result<bool, Problem> {
            Ok(self.messages.contains_key(id))
        }
        fn add(&mut self, message: Message, marks: Marks) -> Result<(), Problem> {
            assert!(crate::web::plain(&message.id).is_some());
            assert!(self.messages.insert(message.id.clone(), (message, marks)).is_none(), "read twice");
            Ok(())
        }
        fn put_in(&mut self, id: &str, folder: &str, number: u32) -> Result<(), Problem> {
            assert!(self.messages.contains_key(id));
            self.places.push((folder.into(), number, id.into()));
            Ok(())
        }
        fn set_places(&mut self, id: &str, folders: &[String]) -> Result<(), Problem> {
            self.places.retain(|(.., p)| p != id);
            self.places.extend(folders.iter().map(|f| (f.clone(), 0, id.to_string())));
            Ok(())
        }
        fn set_marks(&mut self, id: &str, marks: Marks) -> Result<(), Problem> {
            self.messages.get_mut(id).unwrap().1 = marks;
            Ok(())
        }
        fn take_out(&mut self, folder: &str, number: u32) -> Result<(), Problem> {
            self.places.retain(|(f, n, _)| f != folder || *n != number);
            self.drop_homeless();
            Ok(())
        }
        fn remove(&mut self, id: &str) -> Result<(), Problem> {
            self.places.retain(|(.., p)| p != id);
            self.drop_homeless();
            Ok(())
        }
        fn forget_folder(&mut self, folder: &str) -> Result<(), Problem> {
            self.places.retain(|(f, ..)| f != folder);
            self.drop_homeless();
            Ok(())
        }
        fn add_written_to(&mut self, addresses: &[String]) -> Result<(), Problem> {
            self.written_to.extend(addresses.iter().cloned());
            Ok(())
        }
        fn set_contacts(&mut self, addresses: &[String]) -> Result<(), Problem> {
            self.contacts = addresses.to_vec();
            Ok(())
        }
        fn notice(&mut self, text: String) -> Result<(), Problem> {
            self.notices.push(text);
            Ok(())
        }
        fn progress(&mut self, _: &str, _: usize, _: usize) {}
        fn keep(&mut self) -> Result<(), Problem> {
            self.kept = None;
            self.kept = Some(Box::new(self.clone()));
            Ok(())
        }
    }

    #[test]
    fn a_password_goes_only_to_the_services_own_server_or_one_that_was_named() {
        let host = |provider, server: Option<&str>| {
            let sign_in = SignIn::Password { provider, address: "Pat@x.example".into(), password: " abcd efgh ".into(), server: server.map(|s| (s.to_string(), 993)) };
            sign_in.login().map(|(login, ..)| (login.host, login.password))
        };
        assert_eq!(host(Provider::Gmail, Some("evil.example")).unwrap(), ("imap.gmail.com".into(), "abcdefgh".into()));
        assert_eq!(host(Provider::Yahoo, None).unwrap(), ("imap.mail.yahoo.com".into(), "abcd efgh".into()));
        assert_eq!(host(Provider::Other, Some(" IMAP.Example.com. ")).unwrap().0, "imap.example.com");
        for bad in ["", "imap", "https://imap.example.com", "imap.example.com:993", "a b.example.com", "192.168.0.1", "imap.example.com/x", "user@imap.example.com"] {
            assert!(host(Provider::Other, Some(bad)).is_err(), "{bad:?}");
        }
        assert!(host(Provider::Other, None).is_err());
        assert!(SignIn::Password { provider: Provider::Gmail, address: "pat".into(), password: "x".into(), server: None }.login().is_err());
    }
}
