//! Finds passwords, Social Security numbers and the like in a contact.
//!
//! `Card` and `Find` hold what the person wrote. They have no `Debug` and no
//! `Serialize` on purpose, so that a secret can't end up in a log, a file or the
//! window. `Shown` is what the window gets.

use crate::{clean_text, MAX_NAME};
use serde::Serialize;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    Name,
    Note,
    Phone,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    SocialSecurity,
    PaymentCard,
    Password,
    Pin,
    Passport,
    AccountNumber,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::SocialSecurity => "Social Security number",
            Kind::PaymentCard => "Card number",
            Kind::Password => "Password",
            Kind::Pin => "PIN",
            Kind::Passport => "Passport number",
            Kind::AccountNumber => "Account number",
        }
    }
}

/// One thing a contact holds.
#[derive(Clone)]
pub struct Field {
    pub place: Place,
    /// How the service finds it again: an id, or which one of its kind it is.
    pub key: String,
    pub label: String,
    pub text: String,
    /// The app can take text out of it and leave the rest as it is.
    pub removable: bool,
}

pub struct Card {
    /// The service's own, and never shown.
    pub id: String,
    pub name: String,
    /// Besides the name, which is looked through as well.
    pub fields: Vec<Field>,
}

/// Something in a contact that belongs in a password manager.
#[derive(Clone)]
pub struct Find {
    pub(crate) card: String,
    pub(crate) field: Field,
    range: Range<usize>,
    pub kind: Kind,
    /// The contact's name and the field's label, without any secret in them.
    name: String,
    label: String,
}

/// What the window may have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub contact: String,
    pub kind: &'static str,
    pub place: Place,
    pub label: String,
    /// False if the person has to take it out themselves.
    pub removable: bool,
}

const HIDDEN: &str = "•••";

impl Find {
    pub(crate) fn value(&self) -> &str {
        &self.field.text[self.range.clone()]
    }

    /// The field once the secret is out of it. None if nothing is left.
    pub(crate) fn rest(&self) -> Option<String> {
        let rest = format!("{}{}", &self.field.text[..self.range.start], &self.field.text[self.range.end..]);
        (!rest.trim().is_empty()).then_some(rest)
    }

    pub(crate) fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn place(&self) -> Place {
        self.field.place
    }

    /// What to call it in 1Password, where titles aren't hidden.
    pub(crate) fn title(&self) -> String {
        format!("{} from {}", self.kind.name(), self.name)
    }

    pub fn shown(&self) -> Shown {
        Shown { contact: self.name.clone(), kind: self.kind.name(), place: self.field.place, label: self.label.clone(), removable: self.field.removable }
    }

    /// The same secret in the same place, as an earlier check found it.
    pub(crate) fn is(&self, other: &Find) -> bool {
        self.card == other.card && self.field.place == other.field.place && self.field.key == other.field.key && self.field.text == other.field.text && self.range == other.range
    }

    /// `gone` was taken out of the contact. Another find in the same field has moved.
    pub(crate) fn after(&mut self, gone: &Find) {
        if self.card != gone.card || self.field.place != gone.field.place || self.field.key != gone.field.key {
            return;
        }
        if let Some(rest) = gone.rest() {
            if self.range.start >= gone.range.end {
                let length = gone.range.len();
                self.range = self.range.start - length..self.range.end - length;
            }
            self.field.text = rest;
        }
    }
}

/// Everything in one contact that should be moved.
pub fn find(card: &Card) -> Vec<Find> {
    let name = Field { place: Place::Name, key: String::new(), label: String::new(), text: card.name.clone(), removable: false };
    let mut finds = Vec::new();
    for field in std::iter::once(&name).chain(&card.fields) {
        let named_after = if field.place == Place::Name { "" } else { card.name.as_str() };
        for (range, kind) in spans(field, named_after) {
            finds.push(Find { card: card.id.clone(), field: field.clone(), range, kind, name: String::new(), label: String::new() });
        }
    }
    let secrets: Vec<String> = finds.iter().map(|f| f.value().to_string()).collect();
    let safe = |text: &str| clean_text(&secrets.iter().fold(text.to_string(), |text, secret| text.replace(secret.as_str(), HIDDEN)), MAX_NAME);
    for find in &mut finds {
        find.name = safe(&card.name);
        if find.name.is_empty() {
            find.name = "a contact without a name".into();
        }
        find.label = safe(&find.field.label);
    }
    finds
}

fn spans(field: &Field, contact: &str) -> Vec<(Range<usize>, Kind)> {
    let text = field.text.as_str();
    // The label of a field, or a contact named after the secret, speaks for all of the text.
    let labeled = label_in(&field.label).filter(|kind| whole(*kind, text, true)).or_else(|| label_in(contact).filter(|kind| whole(*kind, text, false)));
    if let Some(kind) = labeled {
        let start = text.len() - text.trim_start().len();
        return vec![(start..start + text.trim().len(), kind)];
    }
    let mut found: Vec<(Range<usize>, Kind)> = Vec::new();
    let mut add = |range: Range<usize>, kind| {
        if !found.iter().any(|(r, _)| r.start < range.end && range.start < r.end) {
            found.push((range, kind));
        }
    };
    let labels = labels(text);
    for (i, (label, kind)) in labels.iter().enumerate() {
        let end = labels.get(i + 1).map_or(text.len(), |(next, _)| next.start);
        if let Some(range) = after_label(text, label.end, end, *kind) {
            add(range, *kind);
        }
    }
    for range in digit_groups(text, has_ssn_form) {
        add(range, Kind::SocialSecurity);
    }
    if field.place != Place::Phone {
        for range in digit_groups(text, is_payment_card) {
            add(range, Kind::PaymentCard);
        }
    }
    found.sort_by_key(|(range, _)| range.start);
    found
}

/// Longer ones first, because the first that fits counts.
const LABELS: &[(&str, Kind)] = &[
    ("social security number", Kind::SocialSecurity),
    ("social security", Kind::SocialSecurity),
    ("ssn", Kind::SocialSecurity),
    ("ss#", Kind::SocialSecurity),
    ("credit card number", Kind::PaymentCard),
    ("debit card number", Kind::PaymentCard),
    ("card number", Kind::PaymentCard),
    ("credit card", Kind::PaymentCard),
    ("debit card", Kind::PaymentCard),
    ("visa", Kind::PaymentCard),
    ("mastercard", Kind::PaymentCard),
    ("amex", Kind::PaymentCard),
    ("passphrase", Kind::Password),
    ("passcode", Kind::Password),
    ("passwords", Kind::Password),
    ("password", Kind::Password),
    ("passwd", Kind::Password),
    ("pwd", Kind::Password),
    ("pw", Kind::Password),
    ("pin", Kind::Pin),
    ("passport", Kind::Passport),
    ("account", Kind::AccountNumber),
    ("acct", Kind::AccountNumber),
];

/// Where each label is, in order.
fn labels(text: &str) -> Vec<(Range<usize>, Kind)> {
    // Only ASCII changes, so positions stay the same.
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lower.len() {
        let is_start = lower.is_char_boundary(at) && !lower[..at].chars().next_back().is_some_and(char::is_alphanumeric);
        let label = LABELS.iter().filter(|_| is_start).find(|(label, _)| {
            lower[at..].strip_prefix(label).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        });
        match label {
            Some((label, kind)) => {
                found.push((at..at + label.len(), *kind));
                at += label.len();
            }
            None => at += 1,
        }
    }
    found
}

fn label_in(text: &str) -> Option<Kind> {
    labels(text).first().map(|(_, kind)| *kind)
}

/// First words after a password's label that show no password follows.
const NOT_PASSWORDS: &[&str] = &[
    "ask", "changed", "expired", "expires", "forgotten", "for", "hint", "in", "is", "manager", "none", "not", "on", "protected", "required", "reset", "same", "saved", "see", "stored",
    "the", "to", "unknown", "with",
];
const MAX_PASSWORD: usize = 100;

/// Where the value is that a label announces, looking no further than `end`.
fn after_label(text: &str, start: usize, end: usize, kind: Kind) -> Option<Range<usize>> {
    let skip = |at: usize, wanted: fn(char) -> bool| at + text[at..end].chars().take_while(|c| wanted(*c)).map(char::len_utf8).sum::<usize>();
    let blank = |at| skip(at, char::is_whitespace);
    let mut at = blank(start);
    for word in ["number", "no.", "no", "num", "code", "#"] {
        let rest = &text[at..end];
        // `get`, because what follows can be any character.
        if rest.get(..word.len()).is_some_and(|w| w.eq_ignore_ascii_case(word)) && !(word != "#" && rest[word.len()..].starts_with(char::is_alphanumeric)) {
            at = blank(at + word.len());
        }
    }
    let marked = text[at..end].starts_with([':', '=']);
    at = blank(skip(at, |c| matches!(c, ':' | '=' | '-' | '\u{2013}' | '\u{2014}')));
    let says_is = text[at..end].get(..3).is_some_and(|w| w.eq_ignore_ascii_case("is "));
    if says_is {
        at = blank(at + 3);
    }
    let line = &text[at..end];
    // On the next line it has to be alone. Otherwise a label without a value, such
    // as one this app took the value from, would claim whatever comes after it.
    if text[start..at].contains('\n') {
        let alone = line.lines().next()?.trim_end();
        let fits = if kind == Kind::Password { !alone.contains(char::is_whitespace) && looks_like_password(alone) } else { numbers(alone, kind) == Some(alone.len()) };
        return fits.then(|| at..at + alone.len());
    }
    match kind {
        Kind::Password => {
            let word = line.split_whitespace().next()?;
            let plain = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            if NOT_PASSWORDS.contains(&plain.as_str()) || word.contains("://") {
                return None;
            }
            // Without a mark in between, only something no sentence would have there.
            if !marked && !(says_is && word.len() >= 4) && !looks_like_password(word) {
                return None;
            }
            // It can have spaces in it. Taking the rest of the line loses nothing.
            let all = line.lines().next()?.trim_end_matches(|c: char| c.is_whitespace());
            let is_cut_short = end < text.len() && !line.contains('\n');
            let all = if is_cut_short { all.trim_end_matches([',', ';', '/', '|', ' ']) } else { all };
            let value = if marked && all.len() <= MAX_PASSWORD { all } else { word };
            (value.chars().count() >= 3).then(|| at..at + value.len())
        }
        _ => {
            let length = numbers(line, kind)?;
            Some(at..at + length)
        }
    }
}

fn looks_like_password(word: &str) -> bool {
    word.chars().count() >= 4 && word.contains(|c: char| c.is_ascii_digit()) && word.contains(char::is_alphabetic)
}

/// How much of the start of `text` is a number of this kind.
fn numbers(text: &str, kind: Kind) -> Option<usize> {
    let ends = |at: usize| !text[at..].starts_with(char::is_alphanumeric);
    if kind == Kind::Passport {
        let length = text.chars().take_while(char::is_ascii_alphanumeric).count();
        let digits = text[..length].bytes().filter(u8::is_ascii_digit).count();
        return ((6..=12).contains(&length) && digits >= 4 && ends(length)).then_some(length);
    }
    // Groups of digits, and for accounts letters, with one space or hyphen between them.
    let (mut length, mut digits, mut last) = (0, 0, ' ');
    for (at, c) in text.char_indices() {
        let is_part = c.is_ascii_digit() || kind == Kind::AccountNumber && c.is_ascii_uppercase();
        if is_part {
            digits += usize::from(c.is_ascii_digit());
            length = at + 1;
        } else if !(matches!(c, ' ' | '-') && last.is_ascii_alphanumeric()) {
            break;
        }
        last = c;
    }
    let fits = match kind {
        Kind::SocialSecurity => digits == 9,
        Kind::Pin => (3..=8).contains(&digits) && length == digits,
        Kind::PaymentCard => (13..=19).contains(&digits) && passes_check(&text[..length]),
        _ => (4..=34).contains(&digits),
    };
    (fits && ends(length)).then_some(length)
}

/// Whether all of a field is the secret that its label, or else the contact's
/// name, speaks of. A name says less: the contact may have a real phone number.
fn whole(kind: Kind, text: &str, by_label: bool) -> bool {
    let text = text.trim();
    match kind {
        Kind::Password if by_label => {
            let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
            text.chars().count() >= 3 && !text.contains('\n') && !NOT_PASSWORDS.contains(&first.as_str())
        }
        Kind::Password => !text.contains(char::is_whitespace) && !text.contains(['@', '/']) && looks_like_password(text),
        Kind::AccountNumber if !by_label => false,
        _ => numbers(text, kind) == Some(text.len()),
    }
}

/// Longer than any number looked for, with a mark after each digit.
const MAX_DIGITS_WRITTEN: usize = 40;

/// Digits with one space, dot or hyphen between groups that are `wanted`. The
/// longest counts, and none starts or ends inside a longer number.
fn digit_groups(text: &str, wanted: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let is_digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let is_word = |at: usize| bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || !b.is_ascii());
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if !is_digit(start) || start > 0 && (is_word(start - 1) || bytes[start - 1] == b'+') {
            start += 1;
            continue;
        }
        let (mut at, mut best) = (start, None);
        while at < bytes.len() && at - start < MAX_DIGITS_WRITTEN {
            if is_digit(at) {
                if !is_word(at + 1) && wanted(&text[start..=at]) {
                    best = Some(at + 1);
                }
            } else if !(matches!(bytes[at], b' ' | b'-' | b'.') && is_digit(at + 1)) {
                break;
            }
            at += 1;
        }
        match best {
            Some(end) => {
                found.push(start..end);
                start = end;
            }
            None => start += 1,
        }
    }
    found
}

/// Three, two and four digits with the same mark between them, and not a number
/// that is never given out. Nine digits alone could be anything.
fn has_ssn_form(text: &str) -> bool {
    let b = text.as_bytes();
    let shaped = b.len() == 11 && b[3] == b[6] && !b[3].is_ascii_digit() && b.iter().enumerate().all(|(i, b)| b.is_ascii_digit() != matches!(i, 3 | 6));
    shaped && !matches!(&text[..3], "000" | "666") && b[0] != b'9' && &text[4..6] != "00" && &text[7..] != "0000"
}

fn is_payment_card(text: &str) -> bool {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let start = |n: usize| digits[..n].parse::<u32>().unwrap_or(0);
    let known = match digits.len() {
        13 | 19 => start(1) == 4 || start(2) == 62,
        14 => matches!(start(2), 30 | 36 | 38),
        15 => matches!(start(2), 34 | 37),
        16 => start(1) == 4 || matches!(start(2), 51..=55 | 35 | 62 | 65) || (2221..=2720).contains(&start(4)) || start(4) == 6011 || (644..=649).contains(&start(3)),
        _ => false,
    };
    known && passes_check(&digits)
}

/// The check digit that every card number ends with (Luhn).
fn passes_check(text: &str) -> bool {
    let digits = text.bytes().rev().filter(u8::is_ascii_digit).map(|b| u32::from(b - b'0'));
    let sum: u32 = digits.enumerate().map(|(i, d)| if i % 2 == 0 { d } else { d * 2 / 10 + d * 2 % 10 }).sum();
    sum % 10 == 0
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn field(place: Place, label: &str, text: &str) -> Field {
        Field { place, key: "k".into(), label: label.into(), text: text.into(), removable: true }
    }
    pub(crate) fn card(name: &str, fields: Vec<Field>) -> Card {
        Card { id: "c1".into(), name: name.into(), fields }
    }
    fn values(name: &str, place: Place, label: &str, text: &str) -> Vec<(Kind, String)> {
        find(&card(name, vec![field(place, label, text)])).iter().map(|f| (f.kind, f.value().to_string())).collect()
    }
    fn in_note(text: &str) -> Vec<(Kind, String)> {
        values("Nora", Place::Note, "", text)
    }

    #[test]
    fn secrets_in_notes_are_found() {
        for (text, kind, value) in [
            ("Social 123-45-6789 on file", Kind::SocialSecurity, "123-45-6789"),
            ("123 45 6789", Kind::SocialSecurity, "123 45 6789"),
            ("SSN 123456789", Kind::SocialSecurity, "123456789"),
            ("ssn: 123-45-6789", Kind::SocialSecurity, "123-45-6789"),
            ("Visa 4111 1111 1111 1111 exp 12/27", Kind::PaymentCard, "4111 1111 1111 1111"),
            ("4111-1111-1111-1111 12", Kind::PaymentCard, "4111-1111-1111-1111"),
            ("378282246310005", Kind::PaymentCard, "378282246310005"),
            ("Password: correct horse battery\nCall first", Kind::Password, "correct horse battery"),
            ("pw=Sunny!24", Kind::Password, "Sunny!24"),
            ("wifi password Sunny2024", Kind::Password, "Sunny2024"),
            ("The password is sunshine but ask", Kind::Password, "sunshine"),
            ("Password:\nSunny2024\nCall", Kind::Password, "Sunny2024"),
            ("Password: ünï-cödé", Kind::Password, "ünï-cödé"),
            ("PIN 4821", Kind::Pin, "4821"),
            ("pin number is 4821.", Kind::Pin, "4821"),
            ("Pin code: 4821", Kind::Pin, "4821"),
            ("Passport no. X1234567", Kind::Passport, "X1234567"),
            ("Acct # 0012 3456 78", Kind::AccountNumber, "0012 3456 78"),
            ("account number: GB12ABCD3456", Kind::AccountNumber, "GB12ABCD3456"),
        ] {
            assert_eq!(in_note(text), [(kind, value.to_string())], "{text}");
        }
    }

    #[test]
    fn ordinary_details_are_left_alone() {
        for text in [
            "Born 1984-03-12", "Call 555-123-4567", "+1 415 555 0132", "12 Main Street, 94110", "password reset: 555-1234", "Ask for the PIN", "Password: ask Bob", "Password is in 1Password",
            "Password manager: Bitwarden", "password hint", "Password: \nCall first", "PIN:\n1200 Main Street", "1Password: yes", "000-12-3456", "666-12-3456", "912-12-3456", "123-00-4567", "123-45-0000", "123456789", "4111 1111 1111 1112",
            "1234567890123456", "spinning 4821", "Pinned 4821", "account manager since 2019", "Passport expires 2027", "+4111111111111111", "Password: see https://x.example", "", "ü pin ü", "PIN",
        ] {
            assert_eq!(in_note(text), [], "{text}");
        }
        assert_eq!(values("Nora", Place::Phone, "mobile", "4111111111111111"), []);
        assert_eq!(values("Nora", Place::Phone, "mobile", "(415) 555-0132"), []);
        assert_eq!(values("Password help desk", Place::Phone, "work", "415-555-0132"), []);
        assert_eq!(values("Bank PIN", Place::Phone, "work", "415-555-0132"), []);
        assert_eq!(values("Savings account", Place::Phone, "work", "4155550132"), []);
    }

    #[test]
    fn a_label_or_the_name_of_the_contact_can_say_what_it_is() {
        assert_eq!(values("Bank PIN", Place::Phone, "mobile", " 4821 "), [(Kind::Pin, "4821".into())]);
        assert_eq!(values("Wifi password", Place::Note, "", "Sunny2024"), [(Kind::Password, "Sunny2024".into())]);
        assert_eq!(values("Mom SSN", Place::Phone, "", "123456789"), [(Kind::SocialSecurity, "123456789".into())]);
        assert_eq!(values("Nora", Place::Custom, "Password", "sunshine"), [(Kind::Password, "sunshine".into())]);
        assert_eq!(values("Nora", Place::Phone, "Visa", "4111111111111111"), [(Kind::PaymentCard, "4111111111111111".into())]);
        assert_eq!(values("Nora", Place::Custom, "Password", "ask Bob"), []);
    }

    #[test]
    fn several_in_one_note_are_kept_apart() {
        let found = in_note("user: bob, password: abc def, pin: 4821 / SSN 123-45-6789");
        assert_eq!(found, [(Kind::Password, "abc def".to_string()), (Kind::Pin, "4821".into()), (Kind::SocialSecurity, "123-45-6789".into())]);

        let mut finds = find(&card("Nora", vec![field(Place::Note, "", "pw: one\npin: 4821\nssn 123-45-6789")]));
        let gone = finds.remove(1);
        for find in &mut finds {
            find.after(&gone);
        }
        assert_eq!(finds.iter().map(|f| f.value().to_string()).collect::<Vec<_>>(), ["one", "123-45-6789"]);
        assert_eq!(finds[0].field.text, "pw: one\npin: \nssn 123-45-6789");
    }

    #[test]
    fn only_the_secret_is_taken_out() {
        let rest = |text: &str| find(&card("Nora", vec![field(Place::Note, "", text)]))[0].rest();
        assert_eq!(rest("Likes tea.\nPIN: 4821\nCall first").as_deref(), Some("Likes tea.\nPIN: \nCall first"));
        assert_eq!(rest(" 123-45-6789\n"), None);
    }

    #[test]
    fn the_window_never_gets_the_secret() {
        let finds = find(&card("Bank PIN 4821", vec![field(Place::Phone, "pin 4821", "4821"), field(Place::Note, "", "Password: Sunny2024")]));
        assert_eq!(finds.len(), 3);
        for find in &finds {
            let shown = serde_json::to_string(&find.shown()).unwrap() + &find.title();
            assert!(!shown.contains("4821") && !shown.contains("Sunny"), "{shown}");
        }
        assert_eq!(finds[0].shown(), Shown { contact: "Bank PIN •••".into(), kind: "PIN", place: Place::Name, label: String::new(), removable: false });
    }

    #[test]
    fn strange_text_does_not_stop_the_check() {
        for text in ["pin\u{301}: 1", "ＰＩＮ 4821", "password:\u{202e}\u{200b}", "pin #", "acct no", "é123-45-6789é", "password -", "pw:\u{1F600}\u{1F600}\u{1F600}", "is ", "pin is", "\u{130}pin 4821"] {
            for place in [Place::Note, Place::Phone] {
                values(text, place, text, text);
            }
        }
    }
}
