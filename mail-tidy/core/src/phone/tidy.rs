//! Archive, Trash, back to the inbox, and into a folder, each with a way back. The
//! rules are here, once for every service, as `filing` has them for the desktop.

use super::Changing;
use crate::filing::{Folder, Folders, Move, Role};
use crate::problem::Problem;
use serde::{Deserialize, Serialize};

/// Where the person sent a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum To {
    Archive,
    Trash,
    /// Also for real mail that was in Spam, and to take a message out of Trash.
    Inbox,
    /// One of the person's own folders, by its id.
    Folder(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tidied {
    /// What undoing it has to put back.
    pub change: Move,
    /// The message's new id, where moving it changes that.
    pub now: Option<String>,
}

impl Tidied {
    /// The folder it is in now, if it went into one.
    pub fn folder(&self) -> Option<&str> {
        self.change.to.as_deref()
    }
}

fn with_role(folders: &Folders, role: Role) -> Option<String> {
    folders.0.iter().find(|f| f.role == role).map(|f| f.id.clone())
}

pub fn tidy(service: &mut dyn Changing, message: &str, to: &To) -> Result<Tidied, Problem> {
    let folders = service.folders()?;
    let target = match to {
        To::Archive => match with_role(&folders, Role::Archive) {
            Some(archive) => archive,
            None => service.make_archive()?,
        },
        To::Trash => with_role(&folders, Role::Trash).ok_or("Couldn't find the Trash folder, so nothing was moved.")?,
        To::Inbox => with_role(&folders, Role::Inbox).ok_or("Couldn't find the inbox, so nothing was moved.")?,
        To::Folder(id) => {
            let folder = folders.0.iter().find(|f| f.id == *id && matches!(f.role, Role::Folder | Role::Archive));
            folder.ok_or("That folder isn't there any more. Choose another one.")?.id.clone()
        }
    };
    let here = service.folders_of(message)?;
    let role = |id: &String| folders.0.iter().find(|f| f.id == *id).map(|f: &Folder| f.role);
    let everything = service.one_folder_only() || *to == To::Trash;
    let from: Vec<String> = here
        .iter()
        .filter(|id| **id != target)
        // Elsewhere a message can have several folders at once, and keeps the person's own.
        .filter(|id| everything || matches!(role(id), Some(Role::Inbox | Role::Archive | Role::Trash | Role::Spam)))
        .cloned()
        .collect();
    let there_already = here.contains(&target);
    if there_already && from.is_empty() {
        return Err("The message is there already.".into());
    }
    let to = (!there_already).then_some(target);
    let now = service.relocate(message, to.as_slice(), &from)?;
    Ok(Tidied { change: Move { from, to }, now })
}

/// Puts a message back. None if it has been moved since: then it stays there.
pub fn put_back(service: &mut dyn Changing, message: &str, change: &Move) -> Result<Option<Tidied>, Problem> {
    // The folders have to be known before a message can be looked up by its id.
    service.folders()?;
    let here = service.folders_of(message)?;
    if change.to.as_ref().is_some_and(|to| !here.contains(to)) {
        return Ok(None);
    }
    let now = service.relocate(message, &change.from, change.to.as_slice())?;
    Ok(Some(Tidied { change: Move { from: change.to.iter().cloned().collect(), to: change.from.first().cloned() }, now }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filing::Service;

    /// One message, wherever `here` says.
    struct Fake {
        here: Vec<String>,
        one_only: bool,
        archive: bool,
    }
    impl Service for Fake {
        fn folders(&mut self) -> Result<Folders, Problem> {
            let folder = |id: &str, role| Folder { id: id.into(), parent: None, name: id.into(), role };
            let mut all = vec![folder("in", Role::Inbox), folder("tr", Role::Trash), folder("sp", Role::Spam), folder("se", Role::Other), folder("bills", Role::Folder)];
            all.extend(self.archive.then(|| folder("ar", Role::Archive)));
            Ok(Folders(all))
        }
        fn folders_of(&mut self, _: &str) -> Result<Vec<String>, Problem> {
            Ok(self.here.clone())
        }
        fn make_folder(&mut self, _: &Folders, _: &str, _: &str) -> Result<String, Problem> {
            unreachable!()
        }
        fn relocate(&mut self, _: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
            self.here.retain(|f| !remove.contains(f));
            self.here.extend(add.iter().cloned());
            assert!(!self.here.is_empty(), "a message in no folder is lost");
            Ok(None)
        }
        fn set_read(&mut self, _: &str, _: bool) -> Result<(), Problem> {
            Ok(())
        }
    }
    impl Changing for Fake {
        fn set_star(&mut self, _: &str, _: bool) -> Result<(), Problem> {
            Ok(())
        }
        fn one_folder_only(&self) -> bool {
            self.one_only
        }
        fn make_archive(&mut self) -> Result<String, Problem> {
            self.archive = true;
            Ok("ar".into())
        }
    }
    fn message_in(here: &[&str], one_only: bool) -> Fake {
        Fake { here: here.iter().map(|h| h.to_string()).collect(), one_only, archive: true }
    }

    #[test]
    fn a_message_goes_where_it_is_sent_and_comes_back() {
        let folder = To::Folder("bills".into());
        for (here, one_only, to, there) in [
            (&["in"][..], true, To::Archive, &["ar"][..]),
            (&["in"], true, To::Trash, &["tr"]),
            (&["bills"], true, To::Archive, &["ar"]),
            (&["sp"], true, To::Inbox, &["in"]),
            (&["in"], true, folder.clone(), &["bills"]),
            (&["in", "bills"], false, To::Archive, &["bills", "ar"]),
            (&["in", "bills"], false, To::Trash, &["tr"]),
            (&["in", "ar"], false, To::Archive, &["ar"]),
            (&["tr"], false, To::Inbox, &["in"]),
            (&["in"], false, folder.clone(), &["bills"]),
        ] {
            let mut fake = message_in(here, one_only);
            let tidied = tidy(&mut fake, "m", &to).unwrap();
            assert_eq!(fake.here, there, "{here:?} {to:?}");
            assert!(put_back(&mut fake, "m", &tidied.change).unwrap().is_some());
            fake.here.sort();
            let mut before = here.to_vec();
            before.sort();
            assert_eq!(fake.here, before, "{to:?} undone");
        }
    }

    #[test]
    fn a_missing_archive_is_made_and_other_places_are_refused() {
        let mut fake = Fake { archive: false, ..message_in(&["in"], true) };
        tidy(&mut fake, "m", &To::Archive).unwrap();
        assert_eq!(fake.here, ["ar"]);
        for to in ["tr", "sp", "in", "se", "gone"] {
            let mut fake = message_in(&["in"], false);
            assert!(tidy(&mut fake, "m", &To::Folder(to.into())).is_err(), "{to}");
            assert_eq!(fake.here, ["in"]);
        }
        assert!(tidy(&mut message_in(&["tr"], true), "m", &To::Trash).is_err(), "there already");
    }

    #[test]
    fn a_message_that_was_moved_since_stays_there() {
        let mut fake = message_in(&["in"], true);
        let tidied = tidy(&mut fake, "m", &To::Trash).unwrap();
        fake.here = vec!["bills".into()];
        assert_eq!(put_back(&mut fake, "m", &tidied.change).unwrap(), None);
        assert_eq!(fake.here, ["bills"]);
    }
}
