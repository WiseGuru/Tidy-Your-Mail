//! What the window gets of a contact: its text, with the secrets left out unless
//! the person asked to see them.

use super::secrets::{Kind, Place};
use crate::is_invisible;
use serde::Serialize;
use std::ops::Range;

/// A contact that holds something to move.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: u32,
    /// The account's id.
    pub account: String,
    pub contact: String,
    pub fields: Vec<ShownField>,
    pub parts: Vec<ShownPart>,
    pub items: Vec<ShownItem>,
    /// The person changed it, and that isn't saved yet.
    pub changed: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShownField {
    pub place: Place,
    pub label: String,
    pub editable: bool,
    pub pieces: Vec<Piece>,
}

/// Some of a field's text. Positions count as JavaScript does, in UTF-16.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Piece {
    /// Empty if it is hidden and the person didn't ask to see it.
    pub text: String,
    pub start: usize,
    pub length: usize,
    pub hidden: bool,
}

/// Something to save in 1Password.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShownPart {
    pub id: u32,
    pub kind: Kind,
    pub name: &'static str,
    /// Empty if it is hidden.
    pub text: String,
    /// The app found it, and the person didn't pick it.
    pub found: bool,
    /// The item in 1Password, once that was checked.
    pub item: Option<u32>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShownItem {
    pub id: u32,
    pub title: String,
    pub vault: String,
    /// The app can take at least some of it out of the contact.
    pub removable: bool,
    /// Some of it has to be taken out by hand.
    pub by_hand: bool,
    /// What the app can take out is already out of the changed text.
    pub removing: bool,
}

/// A field to edit, as it is written. Only for when the person presses Edit.
#[derive(Serialize)]
pub struct Editable {
    pub field: usize,
    pub place: Place,
    pub label: String,
    pub text: String,
    pub editable: bool,
}

/// What Save would do.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Review {
    /// Saving needs it, and it stops counting when anything changes.
    pub token: u32,
    pub contacts: Vec<Reviewed>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Reviewed {
    pub id: u32,
    pub account: String,
    pub contact: String,
    pub fields: Vec<ReviewedField>,
    pub leaving: Vec<Leaving>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReviewedField {
    pub place: Place,
    pub label: String,
    pub before: Vec<Piece>,
    /// Empty if the field goes.
    pub after: Vec<Piece>,
}

/// Something that won't be in the contact any more.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Leaving {
    pub name: &'static str,
    /// Empty if it is hidden.
    pub text: String,
    pub in_1password: bool,
}

/// What became of one contact.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub id: u32,
    pub contact: String,
    /// Why it wasn't changed.
    pub error: Option<String>,
}

/// Secrets shorter than this are hidden only where they were found or picked.
/// Looking for them elsewhere would hide half of the text.
const SHORT: usize = 3;

/// What to hide in `text`: `parts`, and `secrets` wherever else they are.
pub(super) fn hidden(text: &str, parts: impl Iterator<Item = Range<usize>>, secrets: &[&str]) -> Vec<Range<usize>> {
    let elsewhere = secrets.iter().filter(|s| s.chars().count() >= SHORT).flat_map(|s| text.match_indices(*s).map(|(at, s)| at..at + s.len()));
    let mut all: Vec<_> = parts.chain(elsewhere).collect();
    all.sort_by_key(|r| r.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in all {
        match joined.last_mut() {
            Some(last) if range.start < last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

pub(super) fn pieces(text: &str, hidden: &[Range<usize>], reveal: bool) -> Vec<Piece> {
    let mut all = Vec::new();
    let (mut at, mut start) = (0, 0);
    let mut add = |part: &str, is_hidden: bool| {
        if !part.is_empty() {
            let length = part.encode_utf16().count();
            all.push(Piece { text: if is_hidden && !reveal { String::new() } else { marked(part) }, start, length, hidden: is_hidden });
            start += length;
        }
    };
    for range in hidden {
        add(&text[at..range.start], false);
        add(&text[range.clone()], true);
        at = range.end;
    }
    add(&text[at..], false);
    all
}

/// The text with a mark for each character that can't be seen or that changes how
/// the rest reads. Its length stays the same, so positions in it still fit.
pub(super) fn marked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' | '\t' => out.push(c),
            '\r' => out.push(' '),
            // Emoji and some scripts need these.
            '\u{200C}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}' => out.push(c),
            c if c.is_control() || is_invisible(c) => out.extend(std::iter::repeat_n('\u{FFFD}', c.len_utf16())),
            c => out.push(c),
        }
    }
    out
}

/// The place in `text` that JavaScript calls `at`. None if there is no such place.
pub(super) fn from_utf16(text: &str, at: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units >= at {
            return (units == at).then_some(byte);
        }
        units += c.len_utf16();
    }
    (units == at).then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_those_of_the_window() {
        let text = "é😀 pin 4821\u{202e}\u{e0041}x";
        let secret = text.find("4821").unwrap();
        let secret = secret..secret + 4;
        let hidden = std::slice::from_ref(&secret);
        let all = pieces(text, hidden, false);
        assert_eq!(all.iter().map(|p| (p.text.as_str(), p.start, p.length, p.hidden)).collect::<Vec<_>>(), [
            ("é😀 pin ", 0, 8, false), ("", 8, 4, true), ("\u{FFFD}\u{FFFD}\u{FFFD}x", 12, 4, false),
        ]);
        for piece in &all {
            assert!(piece.hidden || piece.text.encode_utf16().count() == piece.length);
        }
        assert_eq!(from_utf16(text, 8), Some(secret.start));
        assert_eq!(from_utf16(text, 2), None);
        assert_eq!(from_utf16(text, 16), Some(text.len()));
        assert_eq!(from_utf16(text, 17), None);
        assert_eq!(pieces(text, hidden, true)[1].text, "4821");
    }

    #[test]
    fn a_secret_is_hidden_everywhere() {
        assert_eq!(hidden("4821, 4821x and 12", [0..4, 2..6].into_iter(), &["4821", "12"]), [0..6, 6..10]);
        assert_eq!(hidden("", std::iter::empty(), &["4821"]), []);
    }
}
