//! Changes mail over IMAP, one message or folder at a time, and only as `Change`
//! describes.
//!
//! IMAP moves a message by copying it and removing the original. The original can
//! only be removed with a `Copied`, which exists only once the service said where
//! the copy is. It is removed by its number (UIDPLUS, RFC 4315): the older way
//! removes every message that any app has marked for deletion.

use super::{quoted, Question, Reader, Trouble};
use async_imap::imap_proto::{rfc4315::UidSetMember, Response, ResponseCode};

/// Every change this app can ask of a mail service over IMAP.
#[derive(Clone, Copy, Debug)]
enum Change<'a> {
    /// Opens a folder so that what is in it can be changed.
    Open(&'a str),
    SetRead(u32, bool),
    Copy(u32, &'a str),
    MarkForRemoval(u32),
    /// Removes one message, if it is marked for that.
    Remove(u32),
    MakeFolder(&'a str),
}

impl Change<'_> {
    fn command(&self) -> Result<String, Trouble> {
        Ok(match self {
            Change::Open(folder) => format!("SELECT {}", quoted(folder)?),
            Change::SetRead(uid, true) => format!("UID STORE {uid} +FLAGS (\\Seen)"),
            Change::SetRead(uid, false) => format!("UID STORE {uid} -FLAGS (\\Seen)"),
            Change::Copy(uid, folder) => format!("UID COPY {uid} {}", quoted(folder)?),
            Change::MarkForRemoval(uid) => format!("UID STORE {uid} +FLAGS (\\Deleted)"),
            Change::Remove(uid) => format!("UID EXPUNGE {uid}"),
            Change::MakeFolder(name) => format!("CREATE {}", quoted(name)?),
        })
    }
}

/// Where a message is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub folder: String,
    /// What the folder's numbers mean: see `Reader::open`.
    pub validity: u32,
    pub uid: u32,
}

/// Proof that a message was copied. Nothing outside this file can make one.
#[derive(Debug)]
pub(crate) struct Copied {
    original: Spot,
    copy: Spot,
}

impl Copied {
    pub(crate) fn copy(&self) -> &Spot {
        &self.copy
    }
}

/// A signed-in connection that can change mail.
pub(crate) struct Changer(Reader);

impl Changer {
    pub(crate) fn is_possible(abilities: &[String]) -> bool {
        abilities.iter().any(|a| a.eq_ignore_ascii_case("UIDPLUS"))
    }

    /// None if the service has no way to remove just one message.
    pub(crate) fn new(mut reader: Reader) -> Result<Option<Self>, Trouble> {
        let abilities = reader.abilities()?;
        Ok(Self::is_possible(&abilities).then_some(Changer(reader)))
    }

    /// For looking, which this can do as well.
    pub(crate) fn reader(&mut self) -> &mut Reader {
        &mut self.0
    }

    fn change(&mut self, change: Change, each: impl FnMut(&Response)) -> Result<(), Trouble> {
        self.0.run(&change.command()?, each)
    }

    /// False if the folder has numbered its messages anew, so that the number
    /// could be another message's.
    fn enter(&mut self, spot: &Spot) -> Result<bool, Trouble> {
        Ok(self.0.enter(&Change::Open(&spot.folder).command()?)?.0 == spot.validity)
    }

    /// Whether the message is marked as read afterwards. None if it is gone.
    pub(crate) fn set_read(&mut self, spot: &Spot, read: bool) -> Result<Option<bool>, Trouble> {
        if !self.enter(spot)? || self.0.is_read(spot.uid)?.is_none() {
            return Ok(None);
        }
        self.change(Change::SetRead(spot.uid, read), |_| {})?;
        self.0.is_read(spot.uid)
    }

    /// Copies a message to another folder. None if the service didn't say where
    /// the copy is, which is also its answer when the message is gone.
    pub(crate) fn copy(&mut self, spot: &Spot, folder: &str) -> Result<Option<Copied>, Trouble> {
        if folder == spot.folder || !self.enter(spot)? {
            return Ok(None);
        }
        let mut place = None;
        self.change(Change::Copy(spot.uid, folder), |part| {
            let Response::Done { outcome, .. } = part else { return };
            let Some(ResponseCode::CopyUid(validity, from, to)) = &outcome.code else { return };
            if let (Some(from), Some(to)) = (only(from), only(to)) {
                place = (from == spot.uid).then_some((*validity, to));
            }
        })?;
        Ok(place.map(|(validity, uid)| Copied { original: spot.clone(), copy: Spot { folder: folder.into(), validity, uid } }))
    }

    /// Can be tried again if the connection was lost meanwhile.
    pub(crate) fn remove_original(&mut self, copied: &Copied) -> Result<(), Trouble> {
        let Spot { uid, .. } = copied.original;
        if !self.enter(&copied.original)? {
            return Err(Trouble::Refused);
        }
        self.change(Change::MarkForRemoval(uid), |_| {})?;
        self.change(Change::Remove(uid), |_| {})?;
        let mut left = false;
        self.0.ask(Question::Marks(uid), |part| left |= matches!(part, Response::Fetch(..)))?;
        if left { Err(Trouble::Refused) } else { Ok(()) }
    }

    pub(crate) fn make_folder(&mut self, name: &str) -> Result<(), Trouble> {
        self.change(Change::MakeFolder(name), |_| {})
    }
}

/// The number in a list that has to hold just one.
fn only(uids: &[UidSetMember]) -> Option<u32> {
    match uids {
        [UidSetMember::Uid(uid)] => Some(*uid),
        [UidSetMember::UidRange(range)] if range.start() == range.end() => Some(*range.start()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imap::tests::{fake_service, Log};

    #[test]
    fn every_change_is_one_the_app_offers() {
        let all = [
            (Change::Open(r#"a"b"#), r#"SELECT "a\"b""#),
            (Change::SetRead(7, true), r"UID STORE 7 +FLAGS (\Seen)"),
            (Change::SetRead(7, false), r"UID STORE 7 -FLAGS (\Seen)"),
            (Change::Copy(7, "Bills/2026"), r#"UID COPY 7 "Bills/2026""#),
            (Change::MarkForRemoval(7), r"UID STORE 7 +FLAGS (\Deleted)"),
            (Change::Remove(7), "UID EXPUNGE 7"),
            (Change::MakeFolder("Bills/2026"), r#"CREATE "Bills/2026""#),
        ];
        for (change, command) in all {
            assert_eq!(change.command().unwrap(), command);
        }
        for bad in ["", "a\r\nx EXPUNGE", "a\0", "ü"] {
            for change in [Change::Open(bad), Change::Copy(1, bad), Change::MakeFolder(bad)] {
                assert_eq!(change.command(), Err(Trouble::Refused), "{bad:?}");
            }
        }
    }

    /// `copied` is the code in the answer to a copy, and `left` whether the original
    /// is there after it was removed.
    fn changer(copied: &'static str, left: bool) -> (Changer, Log) {
        let (port, log) = fake_service(move |command| {
            let (before, last) = match command.split(' ').next().unwrap() {
                "CAPABILITY" => ("* CAPABILITY IMAP4rev1 UIDPLUS\r\n".to_string(), "OK done".to_string()),
                "SELECT" => ("* 3 EXISTS\r\n* OK [UIDVALIDITY 7] fine\r\n".into(), "OK [READ-WRITE] done".into()),
                _ if command.starts_with("UID COPY") => (String::new(), format!("OK {copied}done")),
                _ if command.starts_with("UID FETCH") && left => ("* 1 FETCH (UID 5 FLAGS (\\Seen))\r\n".into(), "OK done".into()),
                _ => (String::new(), "OK done".into()),
            };
            (before.into_bytes(), last)
        });
        let changer = Changer::new(Reader::connect("127.0.0.1", port, "pat", "secret").unwrap()).unwrap().unwrap();
        log.lock().unwrap().clear();
        (changer, log)
    }
    fn spot(validity: u32) -> Spot {
        Spot { folder: "INBOX".into(), validity, uid: 5 }
    }

    #[test]
    fn only_a_message_that_was_copied_is_removed() {
        let (mut c, log) = changer("[COPYUID 9 5 31] ", false);
        let copied = c.copy(&spot(7), "Bills").unwrap().unwrap();
        assert_eq!(copied.copy(), &Spot { folder: "Bills".into(), validity: 9, uid: 31 });
        c.remove_original(&copied).unwrap();
        assert_eq!(*log.lock().unwrap(), [
            r#"SELECT "INBOX""#, r#"UID COPY 5 "Bills""#,
            r#"SELECT "INBOX""#, r"UID STORE 5 +FLAGS (\Deleted)", "UID EXPUNGE 5", "UID FETCH 5 (UID FLAGS)",
        ]);
    }

    #[test]
    fn a_copy_that_is_not_confirmed_proves_nothing() {
        for unclear in ["", "[COPYUID 9 6 31] ", "[COPYUID 9 5:6 31:32] ", "[COPYUID 9 5,6 31,32] "] {
            assert!(changer(unclear, false).0.copy(&spot(7), "Bills").unwrap().is_none(), "{unclear}");
        }
    }

    #[test]
    fn numbers_that_mean_something_else_now_change_nothing() {
        let (mut c, log) = changer("[COPYUID 9 5 31] ", true);
        assert!(c.copy(&spot(6), "Bills").unwrap().is_none() && c.copy(&spot(7), "INBOX").unwrap().is_none());
        assert_eq!(c.set_read(&spot(6), true), Ok(None));
        let old = Copied { original: spot(6), copy: spot(9) };
        assert_eq!(c.remove_original(&old), Err(Trouble::Refused));
        assert!(log.lock().unwrap().iter().all(|command| command.starts_with("SELECT")));
    }

    #[test]
    fn an_original_that_stays_is_not_taken_for_removed() {
        let (mut c, _) = changer("[COPYUID 9 5 31] ", true);
        let copied = c.copy(&spot(7), "Bills").unwrap().unwrap();
        assert_eq!(c.remove_original(&copied), Err(Trouble::Refused));
    }

    #[test]
    fn a_service_that_cannot_remove_one_message_is_not_changed() {
        let (port, _) = fake_service(|_| (b"* CAPABILITY IMAP4rev1 IDLE\r\n".to_vec(), "OK done".into()));
        assert!(Changer::new(Reader::connect("127.0.0.1", port, "pat", "secret").unwrap()).unwrap().is_none());
    }
}
