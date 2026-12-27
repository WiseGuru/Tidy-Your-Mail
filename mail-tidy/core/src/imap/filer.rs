//! Files mail and marks it as read, as `filing` asks, at any service that offers IMAP.
//!
//! A message gets a new id when it moves: see `moved`.

use super::mail::{every_folder, folder_key, id, parent, place, Folder, Role};
use super::{readable, Changer, Copied, Login, Reader, Spot, Trouble, Words};
use crate::filing::{self, Folders, Service};
use crate::problem::{Kind, Problem};
use chrono::{DateTime, Duration, Utc};

/// A connection that was idle for longer is made again, since the service may have
/// ended it without a word, and finding out takes a minute.
const IDLE_SECONDS: i64 = 60;

/// Makes the changes in `filing`, once the person allowed them. It uses the
/// password that also reads, because IMAP has none that can do less.
pub struct Filer {
    login: Login,
    pub(super) mail: Changer,
    pub(crate) used_at: DateTime<Utc>,
    /// As they were when last asked for.
    pub(super) folders: Vec<Folder>,
}

impl Filer {
    /// `reader` is signed in with `login`.
    pub(crate) fn new(login: Login, reader: Reader) -> Result<Self, Problem> {
        let words = login.words;
        let mail = Changer::new(reader).map_err(|why| words.problem(why))?;
        let mail = mail.ok_or_else(|| format!("{} doesn't offer this app a safe way to move a message, so it can only read this account.", words.service))?;
        Ok(Filer { login, mail, used_at: Utc::now(), folders: Vec::new() })
    }

    fn gone(&self) -> Problem {
        Problem::new(Kind::Gone, format!("That message isn't in {} any more. Check mail again.", self.login.words.place))
    }
    fn no_folder(&self) -> Problem {
        Problem::new(Kind::Gone, format!("That folder isn't in {} any more. Choose another one, or update your topics in Settings.", self.login.words.place))
    }
    fn unclear(&self) -> String {
        let Words { name, place, .. } = self.login.words;
        format!("{name} didn't confirm the change. Look for the message in {place} before trying again.")
    }
    /// Before anything was changed.
    fn problem(&self, why: Trouble) -> Problem {
        self.login.words.problem(why)
    }

    fn reconnect(&mut self) -> Result<(), Trouble> {
        self.mail = Changer::new(self.login.connect()?)?.ok_or(Trouble::Refused)?;
        Ok(())
    }

    /// Every change starts here, so that it goes by the folders as they are now.
    pub(super) fn look_up_folders(&mut self) -> Result<(), Trouble> {
        let idle = Utc::now() - self.used_at;
        // Less than nothing if the clock was set back.
        if idle > Duration::seconds(IDLE_SECONDS) || idle < Duration::zero() {
            self.reconnect()?;
        }
        self.folders = every_folder(self.mail.reader())?;
        self.used_at = Utc::now();
        Ok(())
    }

    fn folder(&self, key: &str) -> Result<&Folder, Problem> {
        self.folders.iter().find(|f| folder_key(&f.name) == key).ok_or_else(|| self.no_folder())
    }

    fn spot(&self, message: &str) -> Result<Spot, Problem> {
        let (folder, validity, uid) = place(&self.folders, message).ok_or_else(|| self.gone())?;
        Ok(Spot { folder: folder.name.clone(), validity, uid })
    }

    /// The copy is safe by now, so a lost connection is worth another try.
    fn remove_original(&mut self, copied: &Copied) -> Result<(), Trouble> {
        match self.mail.remove_original(copied) {
            Err(Trouble::Lost) => self.reconnect().and_then(|()| self.mail.remove_original(copied)),
            done => done,
        }
    }
}

/// These folders as `filing` knows them.
pub(crate) fn for_filing(all: &[Folder]) -> Folders {
    Folders(all.iter().map(|folder| {
        let (outer, own) = parent(all, folder);
        let role = match folder.role {
            _ if !folder.opens => filing::Role::Other,
            Role::Inbox => filing::Role::Inbox,
            Role::Archive => filing::Role::Archive,
            Role::Trash => filing::Role::Trash,
            Role::Spam => filing::Role::Spam,
            Role::Sent | Role::Drafts => filing::Role::Other,
            Role::Other => filing::Role::Folder,
        };
        filing::Folder { id: folder_key(&folder.name), parent: outer.map(|f| folder_key(&f.name)), name: readable(own), role }
    }).collect())
}

impl Service for Filer {
    fn folders(&mut self) -> Result<Folders, Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        Ok(for_filing(&self.folders))
    }

    /// Only one: in iCloud a message is never in two folders.
    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem> {
        let spot = self.spot(message)?;
        let reader = self.mail.reader();
        let still_there = reader.open(&spot.folder).and_then(|(validity, _)| Ok(validity == spot.validity && reader.is_read(spot.uid)?.is_some()));
        if !still_there.map_err(|why| self.problem(why))? {
            return Err(self.gone());
        }
        Ok(vec![folder_key(&spot.folder)])
    }

    fn make_folder(&mut self, _: &Folders, parent: &str, name: &str) -> Result<String, Problem> {
        let Words { name: short, service, .. } = self.login.words;
        let outer = self.folder(parent)?;
        let divider = outer.divider.clone().ok_or_else(|| format!("{service} doesn't allow a folder inside that one."))?;
        // These would make it a different folder, and no year or month has them.
        if name.contains(&divider) || name.contains('&') {
            return Err(format!("{service} doesn't allow a folder with that name.").into());
        }
        let name = format!("{}{divider}{name}", outer.name);
        self.mail.make_folder(&name).map_err(|why| match why {
            Trouble::Refused => format!("{short} didn't make the folder, so the message wasn't filed.").into(),
            why => self.problem(why),
        })?;
        let made = folder_key(&name);
        self.folders.push(Folder {
            name,
            role: Role::Other,
            divider: Some(divider),
            opens: true,
            #[cfg(feature = "phone")]
            view: None,
        });
        Ok(made)
    }

    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
        let spot = self.spot(message)?;
        let ([to], [from]) = (add, remove) else { return Err(self.no_folder()) };
        if *from != folder_key(&spot.folder) {
            return Err(self.gone());
        }
        let to = self.folder(to)?.name.clone();
        #[cfg(feature = "phone")]
        if self.mail.can_move() {
            let moved = self.mail.move_to(&spot, &to).map_err(|why| match why {
                Trouble::Refused => format!("{} didn't move the message, so it is still where it was.", self.login.words.name),
                _ => format!("{} {}", self.problem(why), self.unclear()),
            })?;
            let now = moved.ok_or_else(|| self.unclear())?;
            return Ok(Some(id(&now.folder, now.validity, now.uid)));
        }
        let copied = self.mail.copy(&spot, &to).map_err(|why| match why {
            Trouble::Refused => format!("{} didn't move the message, so it is still where it was.", self.login.words.name),
            // The copy may have been made before the connection ended.
            _ => format!("{} {}", self.problem(why), self.unclear()),
        })?;
        let copied = copied.ok_or_else(|| self.unclear())?;
        self.remove_original(&copied).map_err(|_| {
            let Words { name, place, .. } = self.login.words;
            format!("The message was copied to the folder, but {name} didn't remove it from where it was. It may be in both now, so look in {place}.")
        })?;
        let now = copied.copy();
        Ok(Some(id(&now.folder, now.validity, now.uid)))
    }

    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        let spot = self.spot(message)?;
        match self.mail.set_read(&spot, read).map_err(|why| self.problem(why))? {
            Some(now) if now == read => Ok(()),
            Some(_) => Err(self.unclear().into()),
            None => Err(self.gone()),
        }
    }
}

#[cfg(feature = "phone")]
impl crate::phone::Changing for Filer {
    fn set_star(&mut self, message: &str, on: bool) -> Result<(), Problem> {
        self.look_up_folders().map_err(|why| self.problem(why))?;
        let spot = self.spot(message)?;
        if self.mail.set_star(&spot, on).map_err(|why| self.problem(why))? { Ok(()) } else { Err(self.gone()) }
    }

    fn one_folder_only(&self) -> bool {
        true
    }

    /// Beside Trash, because some services want every folder inside the inbox.
    fn make_archive(&mut self) -> Result<String, Problem> {
        let beside = self.folders.iter().find(|f| f.role == Role::Trash).or_else(|| self.folders.iter().find(|f| f.role == Role::Sent));
        let inside = beside.and_then(|f| Some(&f.name[..f.name.rfind(f.divider.as_ref()?.as_str())? + f.divider.as_ref()?.len()]));
        let name = format!("{}Archive", inside.unwrap_or_default());
        self.mail.make_folder(&name).map_err(|why| match why {
            Trouble::Refused => format!("{} didn't make a folder for archived mail, so nothing was moved.", self.login.words.name).into(),
            why => self.problem(why),
        })?;
        let divider = beside.and_then(|f| f.divider.clone());
        self.folders.push(Folder { name: name.clone(), role: Role::Archive, divider, opens: true, view: None });
        Ok(folder_key(&name))
    }
}
