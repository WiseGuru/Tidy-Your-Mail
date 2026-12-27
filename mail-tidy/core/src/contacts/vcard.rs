//! Reads and changes one contact in the form that CardDAV uses, a vCard (RFC
//! 6350, and 3.0 before it).
//!
//! iCloud only takes a whole contact, so `change` keeps every byte that isn't part
//! of what changes: pictures, folded lines and what this app doesn't know.

use super::edits::Change;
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
    /// Where `text` has a `;` that keeps two values apart, and isn't part of one.
    marks: Vec<usize>,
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
    let (mut text, mut from, mut marks) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = colon + 1;
    while at < whole.len() {
        let (byte, length) = match (whole[at], whole.get(at + 1)) {
            (b'\\', Some(b'n' | b'N')) => (b'\n', 2),
            (b'\\', Some(escaped @ (b'\\' | b',' | b';' | b':'))) => (*escaped, 2),
            (byte, _) => (byte, 1),
        };
        if (byte, length) == (b';', 1) {
            marks.push(text.len());
        }
        text.push(byte);
        from.push(places[at]);
        at += length;
    }
    from.push(places.last()? + 1);
    Some(Line { all, group: group.to_ascii_uppercase(), name: name.to_ascii_uppercase(), text: String::from_utf8(text).ok()?, from, marks, encoded })
}

impl Line {
    /// Where the values are that `;` keeps apart.
    fn values(&self) -> Vec<Range<usize>> {
        let starts = std::iter::once(0).chain(self.marks.iter().map(|m| m + 1));
        starts.zip(self.marks.iter().copied().chain([self.text.len()])).map(|(start, end)| start..end).collect()
    }

    fn value(&self, n: usize) -> &str {
        self.values().get(n).map_or("", |r| self.text[r.clone()].trim())
    }
}

/// The parts of a name in the order they are shown, by their place in `N`.
const PARTS: [(usize, &str); 5] = [(3, "Title"), (1, "First name"), (2, "Middle name"), (0, "Last name"), (4, "Suffix")];

/// What the full name repeats, and so has to follow when that changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Follows {
    FirstNameFirst,
    LastNameFirst,
    Company,
    Nickname,
    /// It stands for itself.
    Nothing,
}

/// The parts of a name, which are in several lines of the file.
#[derive(Default)]
struct Names {
    /// As in `N`.
    parts: [String; 5],
    company: String,
    nickname: String,
}

impl Names {
    fn of(lines: &[Line]) -> Self {
        let first = |name| lines.iter().find(|l| l.name == name);
        let parts = std::array::from_fn(|n| first("N").map_or("", |l| l.value(n)).to_string());
        Names { parts, company: first("ORG").map_or("", |l| l.value(0)).into(), nickname: first("NICKNAME").map_or("", |l| l.text.trim()).into() }
    }

    fn full(&self, follows: Follows) -> String {
        let join = |order: [usize; 5]| order.map(|n| self.parts[n].as_str()).into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        match follows {
            Follows::FirstNameFirst => join([3, 1, 2, 0, 4]),
            Follows::LastNameFirst => join([3, 0, 1, 2, 4]),
            Follows::Company => self.company.clone(),
            Follows::Nickname => self.nickname.clone(),
            Follows::Nothing => String::new(),
        }
    }
}

const ORDER: [Follows; 4] = [Follows::FirstNameFirst, Follows::LastNameFirst, Follows::Company, Follows::Nickname];

/// None if the app can't tell how the name's lines belong together. Then the
/// person has to change it themselves.
fn follows(lines: &[Line]) -> Option<Follows> {
    let count = |name: &str| lines.iter().filter(|l| l.name == name).count();
    let is_odd = |l: &Line| l.name.starts_with("X-PHONETIC") || l.name == "SORT-STRING" || matches!(l.name.as_str(), "N" | "FN") && l.encoded;
    if count("N") > 1 || count("FN") > 1 || lines.iter().any(is_odd) {
        return None;
    }
    let full = lines.iter().find(|l| l.name == "FN").map(|l| l.text.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let names = Names::of(lines);
    if let Some(same) = ORDER.into_iter().find(|f| !full.is_empty() && names.full(*f) == full) {
        return Some(same);
    }
    (full.is_empty() || names.parts.iter().all(String::is_empty)).then_some(Follows::Nothing)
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
    let mut name = |key: String, label: &str, text: &str, editable: bool| {
        if !text.trim().is_empty() {
            fields.push(Field { place: Place::Name, key, label: label.into(), text: text.into(), editable });
        }
    };
    let follows = follows(&lines);
    if follows.is_none_or(|f| f == Follows::Nothing) {
        of("FN").take(1).for_each(|l| name("FN".into(), "Name", &l.text, follows.is_some()));
    }
    for line in of("N").take(1) {
        let values = line.values();
        for (n, label) in PARTS {
            values.get(n).into_iter().for_each(|r| name(format!("N:{n}"), label, &line.text[r.clone()], follows.is_some()));
        }
    }
    for (i, line) in of("NICKNAME").enumerate() {
        name(format!("NICKNAME:{i}"), "Nickname", &line.text, !line.encoded);
    }
    for (i, line) in of("ORG").enumerate() {
        line.values().first().into_iter().for_each(|r| name(format!("ORG:{i}"), "Company", &line.text[r.clone()], !line.encoded));
    }
    for place in [Place::Note, Place::Phone] {
        for (i, line) in property(place).into_iter().flat_map(of).enumerate() {
            fields.push(Field { place, key: i.to_string(), label: label(line), text: line.text.clone(), editable: !line.encoded });
        }
    }
    Card { id, name: first("FN").or_else(|| first("N")).or_else(|| first("ORG")).unwrap_or_default(), fields }
}

/// Where a field is: its line, and which part of the line's text.
fn place_of<'a>(lines: &'a [Line], place: Place, key: &str) -> Option<(&'a Line, Range<usize>)> {
    let nth = |name: &str, n: &str| lines.iter().filter(|l| l.name == name).nth(n.parse().ok()?);
    let whole = |line: &'a Line| Some((line, 0..line.text.len()));
    let value = |line: &'a Line, n: usize| Some((line, line.values().get(n)?.clone()));
    if let Some(name) = property(place) {
        return whole(nth(name, key)?);
    }
    match key.split_once(':').unwrap_or((key, "0")) {
        ("FN", n) => whole(nth("FN", n)?),
        ("N", n) => value(nth("N", "0")?, n.parse().ok()?),
        ("NICKNAME", i) => whole(nth("NICKNAME", i)?),
        ("ORG", i) => value(nth("ORG", i)?, 0),
        _ => None,
    }
}

/// The contact with the changes made. A field that goes takes its label with it.
/// None if a field isn't there as it was found, or can't be changed.
pub(crate) fn change(card: &str, changes: &[Change]) -> Option<String> {
    let lines = lines(card);
    // What to put in place of which part of the file.
    let mut swaps: Vec<(Range<usize>, String)> = Vec::new();
    let mut names = Names::of(&lines);
    let mut own_name = None;
    for change in changes {
        let (line, at) = place_of(&lines, change.place, &change.key).filter(|(l, at)| !l.encoded && l.text[at.clone()] == change.old)?;
        let new = change.new.as_deref().unwrap_or("");
        match change.key.split_once(':') {
            _ if change.place != Place::Name => {}
            Some(("N", n)) => names.parts.get_mut(n.parse::<usize>().ok()?)?.replace_range(.., new.trim()),
            Some(("NICKNAME", "0")) => names.nickname = new.trim().into(),
            Some(("ORG", "0")) => names.company = new.trim().into(),
            None => {
                own_name = Some(new);
                continue;
            }
            _ => {}
        }
        let only_value = line.name != "N" && line.values().iter().all(|r| *r == at || line.text[r.clone()].is_empty());
        if change.new.is_some() || !(only_value || at.len() == line.text.len()) {
            swaps.push(swap(card, line, at, new)?);
            continue;
        }
        swaps.push((line.all.clone(), String::new()));
        let others = lines.iter().filter(|l| !line.group.is_empty() && l.group == line.group && l.all != line.all);
        let (labels, rest): (Vec<_>, Vec<_>) = others.partition(|l| l.name.starts_with("X-AB"));
        if rest.is_empty() {
            swaps.extend(labels.iter().map(|l| (l.all.clone(), String::new())));
        }
    }
    if changes.iter().any(|c| c.place == Place::Name) {
        // The full name has to stay, so without one of its own it takes the next best.
        let next_best = || ORDER.into_iter().map(|f| names.full(f)).find(|n| !n.is_empty());
        let full = match (own_name, follows(&lines)) {
            (Some(own), Some(Follows::Nothing)) => Some(own.to_string()).filter(|n| !n.is_empty()).or_else(next_best),
            (Some(_), _) => return None,
            (None, Some(f)) if f != Follows::Nothing => Some(names.full(f)).filter(|n| !n.is_empty()).or_else(next_best),
            _ => None,
        };
        let line = lines.iter().find(|l| l.name == "FN");
        match (line, full) {
            (Some(line), Some(full)) if line.text != full => swaps.push(swap(card, line, 0..line.text.len(), &full)?),
            (Some(_), None) if own_name.is_some() || follows(&lines).is_some_and(|f| f != Follows::Nothing) => return None,
            _ => {}
        }
    }
    swaps.sort_by_key(|(at, _)| at.start);
    let mut changed = String::with_capacity(card.len());
    let mut at = 0;
    for (range, new) in swaps {
        changed.push_str(card.get(at..range.start)?);
        changed.push_str(&new);
        at = range.end;
    }
    changed.push_str(card.get(at..)?);
    Some(changed)
}

/// The longest line that every program reads.
const MAX_LINE: usize = 75;

/// What to write where, so that `at` in the line's text becomes `new`. What both
/// have at their start and end isn't written again.
fn swap(card: &str, line: &Line, at: Range<usize>, new: &str) -> Option<(Range<usize>, String)> {
    let old = &line.text[at.clone()];
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| a.zip(b).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum::<usize>();
    let start = same(&mut old.chars(), &mut new.chars());
    let end = same(&mut old[start..].chars().rev(), &mut new[start..].chars().rev());
    let place = *line.from.get(at.start + start)?..*line.from.get(at.end - end)?;
    let line_end = if card[line.all.clone()].contains("\r\n") { "\r\n" } else { "\n" };
    let mut column = place.start - card[..place.start].rfind('\n').map_or(0, |n| n + 1);
    let mut written = String::new();
    let fold = |written: &mut String| {
        written.push_str(line_end);
        written.push(' ');
    };
    for c in new[start..new.len() - end].chars() {
        let unit = match c {
            '\n' => "\\n".to_string(),
            '\\' | ',' | ';' => format!("\\{c}"),
            // It could start a line of its own.
            c if c.is_control() && c != '\t' => return None,
            c => c.to_string(),
        };
        if column + unit.len() > MAX_LINE {
            fold(&mut written);
            column = 1;
        }
        column += unit.len();
        written.push_str(&unit);
    }
    let rest = card[place.end..].find(['\r', '\n']).unwrap_or(card.len() - place.end);
    if !written.is_empty() && rest > 0 && column + rest > MAX_LINE {
        fold(&mut written);
    }
    Some((place, written))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::secrets::find;
    use crate::contacts::tests::edit_of;

    const PHOTO: &str = "PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDB\r\n QNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/\r\n";

    fn card(note: &str) -> String {
        format!("BEGIN:VCARD\r\nVERSION:3.0\r\nN:Whitfield;Nora;;;\r\nFN:Nora Whitfield\r\n{PHOTO}item1.TEL;type=pref:415-555-0132\r\nitem1.X-ABLabel:_$!<Mobile>!$_\r\n\
                 item2.TEL:4821\r\nitem2.X-ABLabel:Bank PIN\r\nX-UNKNOWN;X=\"a:b\":\\,kept\\\r\nNOTE:{note}\r\nEND:VCARD\r\n")
    }
    /// The contact without the secret that `find` found there.
    fn without(card: &str, which: usize) -> String {
        let read = read("c".into(), card);
        let f = &find(&read)[which];
        change(card, &without_find(&read, f.field, f.range.clone()).changes).unwrap()
    }
    fn without_find(card: &Card, field: usize, gone: Range<usize>) -> crate::contacts::Edit {
        let mut text = card.fields[field].text.clone();
        text.replace_range(gone, "");
        edit_of(card, &[(field, &text)])
    }
    /// The contact with new text for the field with this key.
    fn with(card: &str, place: Place, key: &str, text: &str) -> Option<String> {
        let read = read("c".into(), card);
        let at = read.fields.iter().position(|f| f.place == place && f.key == key).unwrap();
        change(card, &edit_of(&read, &[(at, text)]).changes)
    }

    #[test]
    fn names_labels_and_folded_text_are_read() {
        let read = read("c".into(), &card("Likes tea\\, and more\\nPass\r\n word: a\\\\b\\;c"));
        assert_eq!(read.name, "Nora Whitfield");
        let fields: Vec<_> = read.fields.iter().map(|f| (f.place, f.key.as_str(), f.label.as_str(), f.text.as_str())).collect();
        assert_eq!(fields, [
            (Place::Name, "N:1", "First name", "Nora"),
            (Place::Name, "N:0", "Last name", "Whitfield"),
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
        let read_encoded = read("c".into(), encoded);
        assert!(!read_encoded.fields[0].editable);
        assert!(change(encoded, &edit_of(&read_encoded, &[(0, "x")]).changes).is_none());
        let gone = |place, key: &str| [Change { place, key: key.into(), old: "4821".into(), new: None }];
        for (place, key) in [(Place::Phone, "0"), (Place::Note, "x"), (Place::Custom, "0"), (Place::Name, "N:9"), (Place::Name, "X:0")] {
            assert!(change(&card(""), &gone(place, key)).is_none());
        }
        for odd in ["", ":", "\n\n", " \n", "NOTE", "NOTE:", "NOTE:\\", "NOTE:é\r\n ", "NOTE;\"a:b", "\r"] {
            read("c".into(), odd);
        }
    }

    #[test]
    fn typed_text_stays_in_its_line() {
        let changed = with(&card("Tea"), Place::Note, "0", "Tea; a\\b, c\nNOTE:x\nEND:VCARD").unwrap();
        assert_eq!(changed, card("Tea\\; a\\\\b\\, c\\nNOTE:x\\nEND:VCARD"));
        assert_eq!(read("c".into(), &changed).fields[2].text, "Tea; a\\b, c\nNOTE:x\nEND:VCARD");
        assert!(with(&card("Tea"), Place::Note, "0", "Tea\rEND:VCARD").is_none());
        // Only what is new is written, and long lines are folded.
        let long = "é, ".repeat(60);
        let changed = with(&card("Likes tea\\, a lot"), Place::Note, "0", &format!("Likes {long}tea, a lot")).unwrap();
        assert!(changed[changed.find("NOTE:").unwrap()..].lines().all(|l| l.len() <= MAX_LINE), "{changed}");
        assert_eq!(read("c".into(), &changed).fields[2].text, format!("Likes {long}tea, a lot"));
        assert!(changed.starts_with(&card("Likes ").replace("\r\nEND:VCARD\r\n", "")));
    }

    #[test]
    fn the_full_name_follows_the_part_that_changes() {
        let named = |lines: &str| format!("BEGIN:VCARD\nVERSION:3.0\n{lines}\nNOTE:x\nEND:VCARD\n");
        let name = |lines: &str, key: &str, text: &str| with(&named(lines), Place::Name, key, text).map(|c| c["BEGIN:VCARD\nVERSION:3.0\n".len()..c.len() - "\nNOTE:x\nEND:VCARD\n".len()].to_string());
        for (before, key, text, after) in [
            ("N:PIN 4821;Bank;;;\nFN:Bank PIN 4821", "N:0", "PIN", "N:PIN;Bank;;;\nFN:Bank PIN"),
            ("N:4821;Bank;;;\nFN:4821 Bank", "N:0", "", "N:;Bank;;;\nFN:Bank"),
            ("N:a\\;b;Bank;;;\nFN:Bank a\\;b", "N:0", "a;c", "N:a\\;c;Bank;;;\nFN:Bank a\\;c"),
            ("N:;;;;\nFN:Bank 4821\nORG:Bank 4821;Loans", "ORG:0", "Bank", "N:;;;;\nFN:Bank\nORG:Bank;Loans"),
            ("N:;Nora;;;\nFN:Nora\nORG:Bank 4821;", "ORG:0", "", "N:;Nora;;;\nFN:Nora"),
            ("N:;4821;;;\nFN:4821\nORG:Bank", "N:1", "", "N:;;;;\nFN:Bank\nORG:Bank"),
            ("FN:Bank 4821", "FN", "Bank", "FN:Bank"),
            ("N:;Nora;;;\nFN:Nora\nNICKNAME:4821", "NICKNAME:0", "", "N:;Nora;;;\nFN:Nora"),
        ] {
            let before = before.to_string();
            // A line that goes leaves no empty one.
            assert_eq!(name(&before, key, text).as_deref(), Some(after), "{before}");
            let changed = named(after);
            assert!(read("c".into(), &changed).fields.iter().all(|f| f.editable), "{after}");
        }
        for lines in ["N:PIN;Bank;;;\nFN:Something else", "N:PIN;Bank;;;\nFN:Bank PIN\nX-PHONETIC-FIRST-NAME:Bank", "N:PIN;Bank;;;\nN:PIN;Bank;;;\nFN:Bank PIN"] {
            let read = read("c".into(), &named(lines));
            assert!(read.fields.iter().filter(|f| f.place == Place::Name).all(|f| !f.editable) && read.fields[0].key == "FN", "{lines}");
        }
        assert_eq!(name("N:;4821;;;\nFN:4821", "N:1", ""), None);
    }
}
