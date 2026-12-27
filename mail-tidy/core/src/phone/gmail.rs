//! Changes mail in Gmail over IMAP, where folders are labels. A message is moved by
//! putting labels on it and taking them off.
//!
//! Nothing here removes a message from a folder with EXPUNGE. The person can have
//! set Gmail to delete such a message for good, and the app can't see that setting.

use super::{imap::folders, Changing};
use crate::filing::{self, Folders, Service};
use crate::imap::mail::{folder_key, parent, Folder, Role};
use crate::imap::phone::More;
use crate::imap::{self, readable, Label, Login, Question, Reader, Spot, Trouble};
use crate::problem::{Kind, Problem};
use crate::{DateTime, Provider, Utc};
use async_imap::imap_proto::{AttributeValue, Response};
use chrono::Duration;

const GONE: &str = "That message isn't in Gmail any more.";
const NO_FOLDER: &str = "That folder isn't in Gmail any more. Choose another one.";
const UNCLEAR: &str = "Gmail didn't confirm the change. Look for the message in Gmail before trying again.";
/// See `imap::Filer`.
const IDLE_SECONDS: i64 = 60;

pub(super) struct Changer {
    login: Login,
    mail: imap::Changer,
    used_at: DateTime<Utc>,
    folders: Vec<Folder>,
}

impl Changer {
    pub(super) fn new(login: Login, reader: Reader) -> Result<Self, Problem> {
        let mail = imap::Changer::new(reader).map_err(|why| login.words.problem(why))?;
        let mail = mail.filter(imap::Changer::can_move).ok_or("Gmail doesn't offer this app a safe way to move a message, so it can only read this account.")?;
        Ok(Changer { login, mail, used_at: Utc::now(), folders: Vec::new() })
    }

    fn problem(&self, why: Trouble) -> Problem {
        self.login.words.problem(why)
    }

    fn look_up_folders(&mut self) -> Result<(), Trouble> {
        let idle = Utc::now() - self.used_at;
        if idle > Duration::seconds(IDLE_SECONDS) || idle < Duration::zero() {
            self.mail = imap::Changer::new(self.login.connect()?)?.ok_or(Trouble::Refused)?;
        }
        self.folders = folders(self.mail.reader(), Provider::Gmail)?;
        self.used_at = Utc::now();
        Ok(())
    }

    fn with_role(&self, role: Role) -> Result<String, Problem> {
        self.folders.iter().find(|f| f.role == role).map(|f| f.name.clone()).ok_or_else(|| Problem::new(Kind::Gone, "Gmail doesn't show this app all of its folders. In Gmail's settings, under Labels, tick \"Show in IMAP\" for Inbox, All Mail, Spam and Trash."))
    }

    fn look_in(&mut self, folder: &str, number: u64) -> Result<Option<Spot>, Trouble> {
        let (validity, _) = self.mail.reader().open(folder)?;
        let found = self.mail.reader().numbers(More::GmailNumber(number))?;
        Ok(found.first().map(|uid| Spot { folder: folder.into(), validity, uid: *uid }))
    }

    /// Where the message is: in All Mail, or in Trash or Spam, never in two of them.
    fn find(&mut self, message: &str) -> Result<(Role, Spot), Problem> {
        let number = u64::from_str_radix(message, 16).map_err(|_| Problem::new(Kind::Gone, GONE))?;
        for role in [Role::Archive, Role::Trash, Role::Spam] {
            let folder = self.with_role(role)?;
            if let Some(spot) = self.look_in(&folder, number).map_err(|why| self.problem(why))? {
                return Ok((role, spot));
            }
        }
        Err(Problem::new(Kind::Gone, GONE))
    }

    fn labels(&mut self, spot: &Spot) -> Result<Vec<String>, Trouble> {
        let mut found = Vec::new();
        self.mail.reader().open(&spot.folder)?;
        self.mail.reader().ask(Question::More(More::GmailLabels(spot.uid)), |part| {
            let Response::Fetch(_, values) = part else { return };
            for value in values {
                if let AttributeValue::GmailLabels(all) = value {
                    // They arrive as they were sent, still with their escapes.
                    found.extend(all.iter().map(|l| l.replace("\\\"", "\"").replace(r"\\", r"\")));
                }
            }
        })?;
        Ok(found)
    }

    fn move_to(&mut self, spot: &Spot, folder: &str) -> Result<(), Problem> {
        let moved = self.mail.move_to(spot, folder).map_err(|why| match why {
            Trouble::Refused => "Gmail didn't move the message, so it is still where it was.".into(),
            why => Problem::new(Kind::Offline, self.login.words.explain(why)),
        })?;
        moved.map(drop).ok_or_else(|| UNCLEAR.into())
    }

    fn name_of(&self, key: &str) -> Result<(Role, String), Problem> {
        let folder = self.folders.iter().find(|f| folder_key(&f.name) == key);
        folder.map(|f| (f.role, f.name.clone())).ok_or_else(|| Problem::new(Kind::Gone, NO_FOLDER))
    }
}

impl Service for Changer {
    fn folders(&mut self) -> Result<Folders, Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        Ok(Folders(self.folders.iter().map(|folder| {
            let (outer, own) = parent(&self.folders, folder);
            let role = match folder.role {
                Role::Inbox => filing::Role::Inbox,
                Role::Archive => filing::Role::Archive,
                Role::Trash => filing::Role::Trash,
                Role::Spam => filing::Role::Spam,
                Role::Sent | Role::Drafts => filing::Role::Other,
                Role::Other => filing::Role::Folder,
            };
            filing::Folder { id: folder_key(&folder.name), parent: outer.map(|f| folder_key(&f.name)), name: readable(own), role }
        }).collect()))
    }

    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem> {
        let (role, spot) = self.find(message)?;
        let mut here = vec![folder_key(&spot.folder)];
        if role == Role::Archive {
            let labels = self.labels(&spot).map_err(|why| self.problem(why))?;
            here.extend(self.folders.iter().filter(|f| f.role == Role::Other && labels.contains(&f.name)).map(|f| folder_key(&f.name)));
            // Asked of the inbox itself, since the list of labels can be missing.
            let inbox = self.with_role(Role::Inbox)?;
            let number = u64::from_str_radix(message, 16).unwrap_or_default();
            if self.look_in(&inbox, number).map_err(|why| self.problem(why))?.is_some() {
                here.push(folder_key(&inbox));
            }
        }
        Ok(here)
    }

    fn make_folder(&mut self, _: &Folders, _: &str, _: &str) -> Result<String, Problem> {
        Err("This app can't make a label in Gmail.".into())
    }

    /// All Mail isn't a label: a message is there unless it is in Trash or Spam.
    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
        let named = |keys: &[String]| keys.iter().map(|key| self.name_of(key)).collect::<Result<Vec<_>, _>>();
        let (add, remove) = (named(add)?, named(remove)?);
        let (role, mut spot) = self.find(message)?;
        if add.iter().any(|(role, _)| *role == Role::Trash) {
            let trash = self.with_role(Role::Trash)?;
            self.move_to(&spot, &trash)?;
            return Ok(None);
        }
        if role != Role::Archive {
            let to = self.with_role(if add.iter().any(|(role, _)| *role == Role::Inbox) { Role::Inbox } else { Role::Archive })?;
            self.move_to(&spot, &to)?;
            spot = self.find(message)?.1;
        }
        let label = |(role, name): &(Role, String), on: bool| match role {
            Role::Inbox => Some((None, on)),
            Role::Other => Some((Some(name.clone()), on)),
            _ => None,
        };
        // New ones first, so that a message is never without a place to find it.
        let changes: Vec<_> = add.iter().filter_map(|f| label(f, true)).chain(remove.iter().filter_map(|f| label(f, false))).collect();
        for (name, on) in &changes {
            let label = name.as_deref().map_or(Label::Inbox, Label::Own);
            let done = self.mail.set_label(&spot, label, *on).map_err(|why| self.problem(why))?;
            if !done {
                return Err(UNCLEAR.into());
            }
        }
        let here = self.folders_of(message)?;
        let inbox = self.with_role(Role::Inbox)?;
        let as_asked = |(name, on): &(Option<String>, bool)| here.contains(&folder_key(name.as_deref().unwrap_or(&inbox))) == *on;
        if changes.iter().all(as_asked) { Ok(None) } else { Err(UNCLEAR.into()) }
    }

    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        let spot = self.find(message)?.1;
        match self.mail.set_read(&spot, read).map_err(|why| self.problem(why))? {
            Some(now) if now == read => Ok(()),
            Some(_) => Err(UNCLEAR.into()),
            None => Err(Problem::new(Kind::Gone, GONE)),
        }
    }
}

impl Changing for Changer {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        let spot = self.find(message)?.1;
        if self.mail.set_star(&spot, on).map_err(|why| self.problem(why))? { Ok(()) } else { Err(Problem::new(Kind::Gone, GONE)) }
    }
    fn one_folder_only(&self) -> bool {
        false
    }
    fn make_archive(&mut self) -> Result<String, Problem> {
        // All Mail is there unless Gmail was told to hide it.
        self.with_role(Role::Archive).map(|name| folder_key(&name))
    }
}
