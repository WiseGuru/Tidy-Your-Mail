//! Finds passwords, Social Security numbers and the like in a contact.
//!
//! `Card` and `Field` hold what the person wrote. They have no `Debug` and no
//! `Serialize` on purpose, so that a secret can't end up in a log, a file or the
//! window by accident. What the window gets is in `shown.rs`.

use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    Name,
    Note,
    Phone,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    SocialSecurity,
    PaymentCard,
    Password,
    Pin,
    Passport,
    AccountNumber,
    /// Goes with a password, and is never looked for by itself.
    Username,
    /// Only the person can say that something is this.
    Other,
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
            Kind::Username => "Username",
            Kind::Other => "Other text",
        }
    }

    pub(crate) fn is_secret(self) -> bool {
        self != Kind::Username
    }
}

/// One thing a contact holds. Each part of the name is one too.
#[derive(Clone)]
pub struct Field {
    pub place: Place,
    /// How the service finds it again: an id, or which one of its kind it is.
    pub key: String,
    pub label: String,
    pub text: String,
    /// The app can change it and leave the rest of the contact as it is.
    pub editable: bool,
}

#[derive(Clone)]
pub struct Card {
    /// The service's own, and never shown.
    pub id: String,
    /// The whole name, as the service shows it.
    pub name: String,
    pub fields: Vec<Field>,
}

/// Something in a contact that belongs in a password manager.
pub struct Find {
    /// Which of the card's fields it is in.
    pub field: usize,
    pub(crate) range: Range<usize>,
    pub kind: Kind,
}

/// Everything in one contact that should be moved.
pub fn find(card: &Card) -> Vec<Find> {
    let mut finds: Vec<Find> = Vec::new();
    let mut add = |field: usize, range: Range<usize>, kind: Kind| {
        if !finds.iter().any(|f| f.field == field && f.range.start < range.end && range.start < f.range.end) {
            finds.push(Find { field, range, kind });
        }
    };
    let named = || card.fields.iter().enumerate().filter(|(_, f)| f.place == Place::Name);
    // "Bank PIN" and "4821" can be two parts of a name, and mean something only together.
    for (range, kind) in spans(&card.name, "", "", Place::Name) {
        let secret = &card.name[range];
        if let Some((at, start)) = named().find_map(|(i, f)| Some((i, f.text.find(secret)?))) {
            add(at, start..start + secret.len(), kind);
            continue;
        }
        for (i, field) in named().filter(|(_, f)| !f.text.trim().is_empty() && secret.contains(f.text.trim())) {
            add(i, trimmed(&field.text, 0..field.text.len()), kind);
        }
    }
    for (i, field) in card.fields.iter().enumerate() {
        let contact = if field.place == Place::Name { "" } else { card.name.as_str() };
        for (range, kind) in spans(&field.text, &field.label, contact, field.place) {
            add(i, range, kind);
        }
    }
    finds.sort_by_key(|f| (f.field, f.range.start));
    finds
}

/// `range` without the blanks around it.
pub(crate) fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let part = &text[range.clone()];
    let start = range.start + part.len() - part.trim_start().len();
    start..start + part.trim().len()
}

/// Longer ones first, as in `LABELS`.
const USERNAMES: &[(&str, Kind)] = &[
    ("username", Kind::Username),
    ("user name", Kind::Username),
    ("user id", Kind::Username),
    ("userid", Kind::Username),
    ("user", Kind::Username),
    ("login name", Kind::Username),
    ("login id", Kind::Username),
    ("login", Kind::Username),
    ("log in", Kind::Username),
    ("sign in", Kind::Username),
    ("email", Kind::Username),
    ("e-mail", Kind::Username),
];

/// Names to sign in with, beside the secrets already found in the same contact.
/// Without one, these say nothing, so no contact is listed for them.
pub(crate) fn usernames(card: &Card, finds: &[Find]) -> Vec<Find> {
    let mut names = Vec::new();
    if finds.is_empty() {
        return names;
    }
    for (at, field) in card.fields.iter().enumerate().filter(|(_, f)| matches!(f.place, Place::Note | Place::Custom)) {
        let text = field.text.as_str();
        let taken = |range: &Range<usize>| finds.iter().any(|f| f.field == at && f.range.start < range.end && range.start < f.range.end);
        let mut add = |range: Range<usize>| {
            if !range.is_empty() && !taken(&range) && !names.iter().any(|n: &Find| n.field == at && n.range.start < range.end && range.start < n.range.end) {
                names.push(Find { field: at, range, kind: Kind::Username });
            }
        };
        let whole = trimmed(text, 0..text.len());
        if USERNAMES.iter().any(|(name, _)| field.label.trim().eq_ignore_ascii_case(name)) && !text[whole.clone()].contains(char::is_whitespace) {
            add(whole);
            continue;
        }
        for (label, _) in words(text, USERNAMES) {
            let rest = &text[label.end..];
            let mark = rest.trim_start_matches([' ', '\t']);
            let Some(value) = mark.strip_prefix([':', '=']) else { continue };
            let value = value.trim_start_matches([' ', '\t']);
            let start = text.len() - value.len();
            let word = value.split(char::is_whitespace).next().unwrap_or("").trim_end_matches([',', ';', '.']);
            add(start..start + word.len());
        }
        // An address alone on the line above a password.
        for secret in finds.iter().filter(|f| f.field == at && f.kind == Kind::Password) {
            let Some(line) = text[..secret.range.start].rfind('\n') else { continue };
            let above = trimmed(text, text[..line].rfind('\n').map_or(0, |n| n + 1)..line);
            if is_address(&text[above.clone()]) {
                add(above);
            }
        }
    }
    names
}

fn is_address(text: &str) -> bool {
    !text.contains(char::is_whitespace) && text.split_once('@').is_some_and(|(name, site)| !name.is_empty() && site.contains('.') && !site.contains('@'))
}

/// How far back on the line a label can be from what it speaks of.
const NEAR: usize = 30;

/// What the text that the person picked most likely is. `others` are the kinds
/// already found or picked in the contact.
pub(crate) fn suggest(field: &Field, range: Range<usize>, others: &[Kind]) -> Kind {
    let text = field.text.as_str();
    let line = text[..range.start].rfind('\n').map_or(0, |n| n + 1);
    let mut near = line.max(range.start.saturating_sub(NEAR));
    while !text.is_char_boundary(near) {
        near += 1;
    }
    let before = &text[near..range.start];
    if let Some((_, kind)) = labels(before).into_iter().chain(words(before, USERNAMES)).max_by_key(|(at, _)| at.end) {
        return kind;
    }
    let value = &text[range];
    if has_ssn_form(value) {
        return Kind::SocialSecurity;
    }
    if is_payment_card(value) {
        return Kind::PaymentCard;
    }
    if is_address(value) {
        return Kind::Username;
    }
    if let Some(kind) = label_in(&field.label) {
        return kind;
    }
    if numbers(value, Kind::Pin) == Some(value.len()) {
        return Kind::Pin;
    }
    if value.contains(char::is_whitespace) {
        return Kind::Other;
    }
    // A word by itself is most likely the half of a sign-in that is missing.
    match (others.contains(&Kind::Username), others.contains(&Kind::Password)) {
        _ if looks_like_password(value) => Kind::Password,
        (false, _) => Kind::Username,
        (true, false) => Kind::Password,
        (true, true) => Kind::Other,
    }
}

fn spans(text: &str, label: &str, contact: &str, place: Place) -> Vec<(Range<usize>, Kind)> {
    // The label of a field, or a contact named after the secret, speaks for all of the text.
    let labeled = label_in(label).filter(|kind| whole(*kind, text, true)).or_else(|| label_in(contact).filter(|kind| whole(*kind, text, false)));
    if let Some(kind) = labeled {
        return vec![(trimmed(text, 0..text.len()), kind)];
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
    if place != Place::Phone {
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

/// Where each of `wanted` stands as a word of its own, in order.
fn words(text: &str, wanted: &[(&str, Kind)]) -> Vec<(Range<usize>, Kind)> {
    // Only ASCII changes, so positions stay the same.
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lower.len() {
        let is_start = lower.is_char_boundary(at) && !lower[..at].chars().next_back().is_some_and(char::is_alphanumeric);
        let word = wanted.iter().filter(|_| is_start).find(|(word, _)| lower[at..].strip_prefix(word).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)));
        match word {
            Some((word, kind)) => {
                found.push((at..at + word.len(), *kind));
                at += word.len();
            }
            None => at += 1,
        }
    }
    found
}

fn labels(text: &str) -> Vec<(Range<usize>, Kind)> {
    words(text, LABELS)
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
        Field { place, key: "k".into(), label: label.into(), text: text.into(), editable: true }
    }
    /// The name is its last field.
    pub(crate) fn card(name: &str, mut fields: Vec<Field>) -> Card {
        fields.push(Field { key: "name".into(), ..field(Place::Name, "Name", name) });
        Card { id: "c1".into(), name: name.into(), fields }
    }
    fn found(card: &Card, finds: &[Find]) -> Vec<(Kind, String)> {
        finds.iter().map(|f| (f.kind, card.fields[f.field].text[f.range.clone()].to_string())).collect()
    }
    fn values(name: &str, place: Place, label: &str, text: &str) -> Vec<(Kind, String)> {
        let card = card(name, vec![field(place, label, text)]);
        found(&card, &find(&card))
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
    }

    #[test]
    fn a_secret_in_a_name_is_tied_to_the_part_that_holds_it() {
        let named = |parts: &[&str]| Card { id: "c1".into(), name: parts.join(" "), fields: parts.iter().map(|p| field(Place::Name, "", p)).collect() };
        let at = |parts: &[&str]| find(&named(parts)).iter().map(|f| (f.field, f.range.clone(), f.kind)).collect::<Vec<_>>();
        assert_eq!(at(&["Bank PIN", "4821"]), [(1, 0..4, Kind::Pin)]);
        assert_eq!(at(&["Bank", "PIN 4821"]), [(1, 4..8, Kind::Pin)]);
        assert_eq!(at(&["123", "45", "6789"]), [(0, 0..3, Kind::SocialSecurity), (1, 0..2, Kind::SocialSecurity), (2, 0..4, Kind::SocialSecurity)]);
        assert_eq!(at(&["Nora", "Whitfield"]), []);
    }

    #[test]
    fn usernames_are_only_suggested_beside_a_secret() {
        let beside = |text: &str| {
            let card = card("Router", vec![field(Place::Note, "", text)]);
            found(&card, &usernames(&card, &find(&card))).into_iter().map(|(_, text)| text).collect::<Vec<_>>()
        };
        assert_eq!(beside("user: nora.w, password: abc def"), ["nora.w"]);
        assert_eq!(beside("Login = nora\npw: x1234"), ["nora"]);
        assert_eq!(beside("nora@mail.example\nPassword: Sunny24"), ["nora@mail.example"]);
        assert_eq!(beside("Ask nora@mail.example\nPassword: Sunny24"), [""; 0]);
        assert_eq!(beside("user:\nPIN: 4821"), [""; 0]);
        assert_eq!(beside("user: nora.w"), [""; 0]);
        assert_eq!(beside("The user list, PIN: 4821"), [""; 0]);
        let fields = card("Router", vec![field(Place::Custom, "Username", "nora"), field(Place::Custom, "Password", "sunshine")]);
        assert_eq!(found(&fields, &usernames(&fields, &find(&fields))), [(Kind::Username, "nora".into())]);
    }

    #[test]
    fn a_label_is_suggested_for_what_the_person_picks() {
        let suggested = |text: &str, picked: &str, others: &[Kind]| {
            let start = text.find(picked).unwrap();
            suggest(&field(Place::Note, "", text), start..start + picked.len(), others)
        };
        for (text, picked, kind) in [
            ("user nora", "nora", Kind::Username), ("pass is\nnora", "nora", Kind::Username), ("password nora", "nora", Kind::Password), ("user x password nora", "nora", Kind::Password),
            ("a 123-45-6789", "123-45-6789", Kind::SocialSecurity), ("4111 1111 1111 1111", "4111 1111 1111 1111", Kind::PaymentCard), ("a@b.example", "a@b.example", Kind::Username),
            ("4821", "4821", Kind::Pin), ("Sunny24", "Sunny24", Kind::Password), ("the back door", "back door", Kind::Other), ("ééééééééééééééééééééé nora", "nora", Kind::Username),
        ] {
            assert_eq!(suggested(text, picked, &[]), kind, "{text}");
        }
        assert_eq!(suggested("nora\nsunshine", "sunshine", &[Kind::Username]), Kind::Password);
        assert_eq!(suggested("nora\nsunshine", "sunshine", &[Kind::Username, Kind::Password]), Kind::Other);
    }

    #[test]
    fn strange_text_does_not_stop_the_check() {
        for text in ["pin\u{301}: 1", "ＰＩＮ 4821", "password:\u{202e}\u{200b}", "pin #", "acct no", "é123-45-6789é", "password -", "pw:\u{1F600}\u{1F600}\u{1F600}", "is ", "pin is", "\u{130}pin 4821"] {
            for place in [Place::Note, Place::Phone] {
                values(text, place, text, text);
                let card = card(text, vec![field(place, text, text)]);
                usernames(&card, &[Find { field: 9, range: 0..0, kind: Kind::Password }]);
                for (at, _) in text.char_indices() {
                    suggest(&card.fields[0], at..text.len(), &[]);
                }
            }
        }
    }
}
