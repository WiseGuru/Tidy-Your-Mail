//! Reads and changes one contact in the form that CardDAV uses, a vCard (RFC
//! 6350, and 3.0 before it).
//!
//! iCloud only takes a whole contact, so `cut` keeps every byte that isn't part
//! of what is removed: pictures, folded lines and what this app doesn't know.

use super::secrets::{Card, Field, Place};
use std::ops::Range;

/// One line of a vCard, which can go on over several lines of the file.
struct Line {
    /// In the file, with its line ending.
    all: Range<usize>,
    /// Ties a line to its label, as in `item1.TEL` and `item1.X-ABLabel`.
    group: String,
    name: String,
    text: String,
    /// Where each byte of `text` is in the file, and where the last one ends.
    from: Vec<usize>,
    /// It is written in a way this app doesn't read.
    encoded: bool,
}

fn lines(card: &str) -> Vec<Line> {
    let bytes = card.as_bytes();
    let mut all = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        // What the line holds without its folds, and where each byte was.
        let (mut whole, mut places) = (Vec::new(), Vec::new());
        let mut at = start;
        loop {
            let end = bytes[at..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |n| at + n);
            let content = if end > at && bytes[end - 1] == b'\r' { end - 1 } else { end };
            whole.extend_from_slice(&bytes[at..content]);
            places.extend(at..content);
            at = (end + 1).min(bytes.len());
            // A line that starts with a space goes on from the one before.
            if at >= bytes.len() || !matches!(bytes[at], b' ' | b'\t') {
                break;
            }
            at += 1;
        }
        if let Some(line) = line(&whole, &places, start..at) {
            all.push(line);
        }
        start = at;
    }
    all
}

fn line(whole: &[u8], places: &[usize], all: Range<usize>) -> Option<Line> {
    // A quoted label can have a colon in it.
    let mut quoted = false;
    let colon = whole.iter().position(|b| {
        quoted ^= *b == b'"';
        *b == b':' && !quoted
    })?;
    let label = std::str::from_utf8(&whole[..colon]).ok()?;
    let mut parts = label.split(';');
    let name = parts.next()?;
    let (group, name) = name.rsplit_once('.').unwrap_or(("", name));
    let encoded = parts.any(|p| p.to_ascii_uppercase().contains("QUOTED-PRINTABLE") || p.to_ascii_uppercase().starts_with("ENCODING="));
    let (mut text, mut from) = (Vec::new(), Vec::new());
    let mut at = colon + 1;
    while at < whole.len() {
        let (byte, length) = match (whole[at], whole.get(at + 1)) {
            (b'\\', Some(b'n' | b'N')) => (b'\n', 2),
            (b'\\', Some(escaped @ (b'\\' | b',' | b';' | b':'))) => (*escaped, 2),
            (byte, _) => (byte, 1),
        };
        text.push(byte);
        from.push(places[at]);
        at += length;
    }
    from.push(places.last()? + 1);
    Some(Line { all, group: group.to_ascii_uppercase(), name: name.to_ascii_uppercase(), text: String::from_utf8(text).ok()?, from, encoded })
}

/// The property that a kind of field is in.
fn property(place: Place) -> Option<&'static str> {
    match place {
        Place::Note => Some("NOTE"),
        Place::Phone => Some("TEL"),
        Place::Name | Place::Custom => None,
    }
}

/// What a contact holds, for `secrets::find`. A field's key says which one of
/// its kind it is.
pub(crate) fn read(id: String, card: &str) -> Card {
    let lines = lines(card);
    let of = |name: &'static str| lines.iter().filter(move |l| l.name == name);
    let label = |line: &Line| {
        let label = of("X-ABLABEL").find(|l| !line.group.is_empty() && l.group == line.group);
        label.map(|l| l.text.trim_start_matches("_$!<").trim_end_matches(">!$_").to_string()).unwrap_or_default()
    };
    let in_order = |l: &Line| l.text.split(';').filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let first = |name| of(name).map(in_order).find(|text| !text.trim().is_empty());
    let mut fields = Vec::new();
    for place in [Place::Note, Place::Phone] {
        for (i, line) in property(place).into_iter().flat_map(of).enumerate() {
            fields.push(Field { place, key: i.to_string(), label: label(line), text: line.text.clone(), removable: !line.encoded });
        }
    }
    Card { id, name: first("FN").or_else(|| first("N")).or_else(|| first("ORG")).unwrap_or_default(), fields }
}

/// The text of one field.
pub(crate) fn field(card: &str, place: Place, key: &str) -> Option<String> {
    nth(&lines(card), place, key).map(|line| line.text.clone())
}

fn nth<'a>(lines: &'a [Line], place: Place, key: &str) -> Option<&'a Line> {
    let (name, n) = (property(place)?, key.parse().ok()?);
    lines.iter().filter(|l| l.name == name).nth(n)
}

/// The contact without `gone`, a part of the field's text. If nothing would be
/// left of the field, it goes with its label. None if the field isn't there.
pub(crate) fn cut(card: &str, place: Place, key: &str, gone: Range<usize>, all: bool) -> Option<String> {
    let lines = lines(card);
    let line = nth(&lines, place, key).filter(|l| !l.encoded)?;
    let mut ranges = Vec::new();
    if all {
        ranges.push(line.all.clone());
        let others = lines.iter().filter(|l| !line.group.is_empty() && l.group == line.group && l.all != line.all);
        let (labels, rest): (Vec<_>, Vec<_>) = others.partition(|l| l.name.starts_with("X-AB"));
        if rest.is_empty() {
            ranges.extend(labels.iter().map(|l| l.all.clone()));
        }
    } else {
        ranges.push(*line.from.get(gone.start)?..*line.from.get(gone.end)?);
    }
    ranges.sort_by_key(|r| r.start);
    let mut left = String::with_capacity(card.len());
    let mut at = 0;
    for range in ranges {
        left.push_str(card.get(at..range.start)?);
        at = range.end;
    }
    left.push_str(card.get(at..)?);
    Some(left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::secrets::find;

    const PHOTO: &str = "PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDB\r\n QNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/\r\n";

    fn card(note: &str) -> String {
        format!("BEGIN:VCARD\r\nVERSION:3.0\r\nN:Whitfield;Nora;;;\r\nFN:Nora Whitfield\r\n{PHOTO}item1.TEL;type=pref:415-555-0132\r\nitem1.X-ABLabel:_$!<Mobile>!$_\r\n\
                 item2.TEL:4821\r\nitem2.X-ABLabel:Bank PIN\r\nX-UNKNOWN;X=\"a:b\":\\,kept\\\r\nNOTE:{note}\r\nEND:VCARD\r\n")
    }
    fn without(card: &str, which: usize) -> String {
        let finds = find(&read("c".into(), card));
        let f = &finds[which];
        assert_eq!(field(card, f.place(), &f.field.key).as_deref(), Some(f.field.text.as_str()));
        cut(card, f.place(), &f.field.key, f.range(), f.rest().is_none()).unwrap()
    }

    #[test]
    fn names_labels_and_folded_text_are_read() {
        let read = read("c".into(), &card("Likes tea\\, and more\\nPass\r\n word: a\\\\b\\;c"));
        assert_eq!(read.name, "Nora Whitfield");
        let fields: Vec<_> = read.fields.iter().map(|f| (f.place, f.key.as_str(), f.label.as_str(), f.text.as_str())).collect();
        assert_eq!(fields, [
            (Place::Note, "0", "", "Likes tea, and more\nPassword: a\\b;c"),
            (Place::Phone, "0", "Mobile", "415-555-0132"),
            (Place::Phone, "1", "Bank PIN", "4821"),
        ]);
    }

    #[test]
    fn only_the_secret_goes() {
        let before = card("Likes tea\\, and more\\nPass\r\n word: a\\\\b\\;c\\nCall f\r\n irst");
        assert_eq!(without(&before, 0), card("Likes tea\\, and more\\nPass\r\n word: \\nCall f\r\n irst"));
        // A fold inside the secret goes with it.
        assert_eq!(without(&card("PIN: 48\r\n 21 é\\n"), 0), card("PIN:  é\\n"));
        assert_eq!(without(&card("PIN: 4821"), 0), card("PIN: "));
        // Other line endings stay as they are.
        assert_eq!(without(&card("PIN: 4821").replace("\r\n", "\n"), 0), card("PIN: ").replace("\r\n", "\n"));
    }

    #[test]
    fn a_field_that_was_only_the_secret_goes_with_its_label() {
        assert_eq!(without(&card(""), 0), card("").replace("item2.TEL:4821\r\nitem2.X-ABLabel:Bank PIN\r\n", ""));
        assert_eq!(without(&card("123-45-6789"), 0), card("").replace("NOTE:\r\n", ""));
        let shared = "BEGIN:VCARD\nitem1.TEL:1234\nitem1.X-ABLabel:PIN\nitem1.EMAIL:a@b.example\nEND:VCARD";
        assert_eq!(without(shared, 0), shared.replace("item1.TEL:1234\n", ""));
    }

    #[test]
    fn strange_cards_are_left_alone() {
        let encoded = "BEGIN:VCARD\nNOTE;ENCODING=QUOTED-PRINTABLE:PIN: 4821\nEND:VCARD\n";
        assert!(!find(&read("c".into(), encoded))[0].shown().removable);
        assert!(cut(encoded, Place::Note, "0", 5..9, false).is_none());
        assert!(cut(encoded, Place::Phone, "0", 0..1, false).is_none() && cut(encoded, Place::Note, "x", 0..1, false).is_none());
        for odd in ["", ":", "\n\n", " \n", "NOTE", "NOTE:", "NOTE:\\", "NOTE:é\r\n ", "NOTE;\"a:b", "\r"] {
            read("c".into(), odd);
        }
    }
}
