//! What only the phone app asks over IMAP: what changed in a folder since the last
//! time, mail beyond the newest, and Gmail's own names for messages. None of it
//! changes mail either.

use super::{quoted, Opened, Question, Reader, Trouble};
use async_imap::imap_proto::{MailboxDatum, Response, StatusAttribute};
use std::collections::BTreeSet;

/// As asked for by `Question::More`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum More<'a> {
    /// Tells a service to count changes, where it only does so when asked.
    CountChanges,
    /// The state of a folder without opening it. True if it counts changes.
    Status(&'a str, bool),
    /// The numbers of all messages from this one on.
    NumbersFrom(u32),
    /// The numbers of messages by their place in the folder, first and last.
    NumbersAt(u32, u32),
    /// The marks of all messages from this number on.
    MarksFrom(u32),
    /// The same, but only of those that changed since then.
    ChangedFrom(u32, u64),
    /// Dates and marks, and in Gmail its own number for each message.
    Dates { uids: &'a [u32], gmail: bool },
    /// Where Gmail has the message with this number of its own.
    GmailNumber(u64),
    GmailLabels(u32),
    /// Messages with these words in them. `literal` if the service takes text of any
    /// kind in one go (LITERAL+), which other letters than English ones need.
    Search { words: &'a str, literal: bool },
    /// The same in Gmail, which searches as its website does.
    GmailSearch { words: &'a str, literal: bool },
    /// Part of a part: from this byte, up to this many.
    Slice { uid: u32, part: &'a str, from: usize, most: usize },
}

impl More<'_> {
    pub(super) fn command(&self) -> Result<String, Trouble> {
        Ok(match self {
            More::CountChanges => "ENABLE CONDSTORE".into(),
            More::Status(folder, counts) => {
                format!("STATUS {} (MESSAGES UIDNEXT UIDVALIDITY{})", quoted(folder)?, if *counts { " HIGHESTMODSEQ" } else { "" })
            }
            More::NumbersFrom(uid) => format!("UID SEARCH UID {uid}:*"),
            More::NumbersAt(first, last) => format!("FETCH {first}:{last} (UID)"),
            More::MarksFrom(uid) => format!("UID FETCH {uid}:* (UID FLAGS)"),
            More::ChangedFrom(uid, since) => format!("UID FETCH {uid}:* (UID FLAGS) (CHANGEDSINCE {since})"),
            More::Dates { uids, gmail } => {
                let numbers = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
                format!("UID FETCH {numbers} (UID INTERNALDATE FLAGS{})", if *gmail { " X-GM-MSGID" } else { "" })
            }
            More::GmailNumber(number) => format!("UID SEARCH X-GM-MSGID {number}"),
            More::GmailLabels(uid) => format!("UID FETCH {uid} (UID X-GM-LABELS)"),
            More::Search { words, literal } => format!("UID SEARCH{} TEXT {}", charset(words), searched(words, *literal)?),
            More::GmailSearch { words, literal } => format!("UID SEARCH{} X-GM-RAW {}", charset(words), searched(words, *literal)?),
            More::Slice { uid, part, from, most } => format!("UID FETCH {uid} (UID BODY.PEEK[{}]<{from}.{most}>)", super::part_number(part)?),
        })
    }
}

fn charset(words: &str) -> &'static str {
    if words.is_ascii() { "" } else { " CHARSET UTF-8" }
}

/// What the person typed, inside a command. As a literal its length is announced
/// first, so nothing in it can end the command.
fn searched(words: &str, literal: bool) -> Result<String, Trouble> {
    if words.is_ascii() || !literal || words.trim().is_empty() {
        return quoted(words);
    }
    Ok(format!("{{{}+}}\r\n{words}", words.len()))
}

/// How a folder was when it was last looked at. If nothing here has changed,
/// neither has the folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub validity: u32,
    pub count: u32,
    pub next: u32,
    /// None where the service doesn't count changes.
    pub changes: Option<u64>,
}

impl Reader {
    /// Without opening the folder. Not for one that is open: a service may answer
    /// for that with how it was when it was opened (RFC 3501, 6.3.10).
    pub(crate) fn status(&mut self, folder: &str, counts: bool) -> Result<Status, Trouble> {
        let mut found = None;
        self.ask(Question::More(More::Status(folder, counts)), |part| {
            let Response::MailboxData(MailboxDatum::Status { status, .. }) = part else { return };
            let mut now = Status::default();
            for value in status {
                match value {
                    StatusAttribute::Messages(n) => now.count = *n,
                    StatusAttribute::UidNext(n) => now.next = *n,
                    StatusAttribute::UidValidity(n) => now.validity = *n,
                    StatusAttribute::HighestModSeq(n) => now.changes = Some(*n),
                    _ => {}
                }
            }
            found = Some(now);
        })?;
        found.ok_or(Trouble::Unreadable)
    }

    /// Opens a folder for reading, which also says how it is now.
    pub(crate) fn look_into(&mut self, folder: &str) -> Result<Status, Trouble> {
        let Opened { validity, count, next, changes } = self.enter(&Question::Open(folder).command()?)?;
        Ok(Status { validity, count, next, changes })
    }

    /// The numbers that a search in the open folder finds. An answer without a list
    /// isn't an empty list: taking it for one would drop mail that is still there.
    pub(crate) fn numbers(&mut self, search: More) -> Result<BTreeSet<u32>, Trouble> {
        let mut found: Option<BTreeSet<u32>> = None;
        self.ask(Question::More(search), |part| {
            if let Response::MailboxData(MailboxDatum::Search(uids)) = part {
                found.get_or_insert_default().extend(uids);
            }
        })?;
        found.ok_or(Trouble::Unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imap::tests::fake_service;

    #[test]
    fn every_question_is_one_that_only_reads() {
        let all = [
            (More::CountChanges, "ENABLE CONDSTORE"),
            (More::Status("Bills", true), r#"STATUS "Bills" (MESSAGES UIDNEXT UIDVALIDITY HIGHESTMODSEQ)"#),
            (More::Status("Bills", false), r#"STATUS "Bills" (MESSAGES UIDNEXT UIDVALIDITY)"#),
            (More::NumbersFrom(7), "UID SEARCH UID 7:*"),
            (More::NumbersAt(1, 200), "FETCH 1:200 (UID)"),
            (More::MarksFrom(7), "UID FETCH 7:* (UID FLAGS)"),
            (More::ChangedFrom(7, 99), "UID FETCH 7:* (UID FLAGS) (CHANGEDSINCE 99)"),
            (More::Dates { uids: &[7, 9], gmail: false }, "UID FETCH 7,9 (UID INTERNALDATE FLAGS)"),
            (More::Dates { uids: &[7], gmail: true }, "UID FETCH 7 (UID INTERNALDATE FLAGS X-GM-MSGID)"),
            (More::GmailNumber(1278455344230334865), "UID SEARCH X-GM-MSGID 1278455344230334865"),
            (More::GmailLabels(7), "UID FETCH 7 (UID X-GM-LABELS)"),
            (More::Search { words: r#"a "b""#, literal: true }, r#"UID SEARCH TEXT "a \"b\"""#),
            (More::Search { words: "Grüße", literal: true }, "UID SEARCH CHARSET UTF-8 TEXT {7+}\r\nGrüße"),
            (More::GmailSearch { words: "from:ann", literal: false }, r#"UID SEARCH X-GM-RAW "from:ann""#),
            (More::Slice { uid: 7, part: "2", from: 100, most: 50 }, "UID FETCH 7 (UID BODY.PEEK[2]<100.50>)"),
        ];
        for (question, command) in all {
            assert_eq!(question.command().unwrap(), command);
        }
    }

    #[test]
    fn typed_words_cannot_add_a_command() {
        for words in ["", " ", "a\r\nx DELETE INBOX", "a\0"] {
            for literal in [true, false] {
                let command = More::Search { words, literal }.command();
                assert!(command == Err(Trouble::Refused) || words == " " && command.unwrap() == r#"UID SEARCH TEXT " ""#, "{words:?}");
            }
        }
        assert_eq!(More::Search { words: "ü", literal: false }.command(), Err(Trouble::Refused));
        // The length covers all of it, so the service takes it as text.
        assert_eq!(More::Search { words: "ü\r\nx", literal: true }.command().unwrap(), "UID SEARCH CHARSET UTF-8 TEXT {5+}\r\nü\r\nx");
    }

    #[test]
    fn an_answer_without_a_list_is_not_an_empty_list() {
        let (port, _) = fake_service(|command| match command {
            "UID SEARCH UID 1:*" => (b"* SEARCH\r\n".to_vec(), "OK done".into()),
            "UID SEARCH UID 2:*" => (b"* SEARCH 3 5\r\n* SEARCH 9\r\n".to_vec(), "OK done".into()),
            "UID SEARCH UID 4:*" => (Vec::new(), "NO [UNAVAILABLE] later".into()),
            _ => (Vec::new(), "OK done".into()),
        });
        let mut reader = Reader::connect("127.0.0.1", port, "pat", "secret").unwrap();
        assert_eq!(reader.numbers(More::NumbersFrom(1)), Ok(BTreeSet::new()));
        assert_eq!(reader.numbers(More::NumbersFrom(2)), Ok([3, 5, 9].into()));
        assert_eq!(reader.numbers(More::NumbersFrom(3)), Err(Trouble::Unreadable));
        assert_eq!(reader.numbers(More::NumbersFrom(4)), Err(Trouble::Refused));
    }
}
