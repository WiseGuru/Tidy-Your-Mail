//! Whole links from a message, and how to leave out what in them could name the
//! person. Opening a whole link can confirm that an address is in use, use up a
//! one-time link or approve something, so only what `without_personal_parts`
//! leaves may be sent anywhere without asking. A mail address in it is replaced by
//! `STAND_IN`, because many pages show nothing without one.

use crate::analyze::normalized;
use crate::companies;
use crate::phishing::{is_public_name, registered, web_host, SHORTENERS};
use crate::source::Source;
use base64::alphabet::{Alphabet, STANDARD, URL_SAFE};
use base64::engine::{general_purpose::{GeneralPurpose, NO_PAD, PAD}, Engine};
use reqwest::Url;
use serde::{Deserialize, Serialize};

/// Longer ones are nearly always full of tokens, and no service has to take them.
pub(crate) const MAX_ADDRESS: usize = 2_000;
/// Outlook's own link checker, which puts the real link in its `url` field.
const SAFE_LINKS: &str = "safelinks.protection.outlook.com";
/// In a link or its words. Opening such a page may already do it.
const LEAVES_A_LIST: &[&str] = &["unsubscribe", "unsub", "optout", "opt out", "opt-out", "opt_out"];
/// A name shorter than this is part of too many words.
const MIN_OWN_NAME: usize = 4;

/// Put in place of every mail address. The same for everyone, so it says nothing, and
/// nobody's, because `example.com` is reserved (RFC 2606).
pub const STAND_IN: &str = "johndoe@example.com";
/// How often something in a link may be encoded, or be a link in a link.
const MAX_LAYERS: usize = 3;
/// Shorter text that happens to be valid base64 or hex is only a word.
const MIN_ENCODED: usize = 8;
const MAX_NAME: usize = 20;
/// What says which page to show. Only these may keep one of `PAGES`.
const CHOOSES_PAGE: &[&str] = &[
    "country", "hl", "l", "lang", "language", "locale", "p", "page", "screen", "section", "service", "step", "tab", "theme", "view",
];
/// Words and languages that many links share. None of them does anything.
const PAGES: &[&str] = &[
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "about", "account", "accounts", "auth", "billing", "contact", "dark", "document", "help", "home", "index", "invoice", "light",
    "log-in", "login", "logon", "mail", "main", "password", "payment", "profile", "secure", "security", "settings", "sign-in", "signin", "start", "support", "welcome",
    "ca", "de", "de-de", "en", "en-ca", "en-gb", "en-us", "es", "es-es", "es-mx", "es-us", "fr", "fr-ca", "fr-fr", "gb", "it", "it-it", "ja", "ko", "nl", "pl", "pt", "pt-br", "uk", "us", "zh",
];
/// In the name of a field. Opening a page with one could do it.
const DOES_SOMETHING: &[&str] = &["accept", "agree", "allow", "approve", "authorize", "cancel", "confirm", "consent", "delete", "remove", "yes"];

/// Kept only while a message is looked at, never saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLink {
    pub url: Url,
    /// What the person would click on.
    pub words: String,
    /// Its words, or those just before it, ask for something scammers are after.
    pub asks: bool,
}

/// A link that may be sent to URLScan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub url: String,
    /// Something was left out, so it may not open the page the message leads to.
    pub cut: bool,
    /// `STAND_IN` was put in place of a mail address.
    #[serde(default)]
    pub stand_in: bool,
}

impl Address {
    pub fn front_page(site: &str) -> Self {
        Address { url: format!("https://{site}/"), cut: true, stand_in: false }
    }
    /// The site it opens. None if it isn't an ordinary site on the web.
    pub fn site(&self) -> Option<String> {
        Url::parse(&self.url).ok().as_ref().and_then(web_host).filter(|host| is_public_name(host))
    }
}

impl PageLink {
    /// All of it, for when the person agreed to exactly that.
    pub fn whole(&self) -> Option<Address> {
        let url = String::from(unwrapped(&self.url));
        let whole = Address { url, cut: false, stand_in: false };
        (whole.url.len() <= MAX_ADDRESS && whole.site().is_some()).then_some(whole)
    }

    fn leaves_a_list(&self) -> bool {
        let in_words = normalized(&self.words);
        LEAVES_A_LIST.iter().any(|w| in_words.contains(w)) || leads_off_a_list(&self.url, 0)
    }

    /// The link without what could name the person, whose mail address is `own`.
    /// None if opening even that could tell the sender something, or do something.
    pub fn without_personal_parts(&self, own: &str) -> Option<Address> {
        if self.leaves_a_list() {
            return None;
        }
        Cleaner { own: letters(own.split(['@', '+']).next().unwrap_or("")) }.address(&unwrapped(&self.url), 0)
    }
}

/// `nora.whitfield` may also be written `norawhitfield`.
fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Keeps what it fully understands and says nothing about the person, and drops the rest.
struct Cleaner {
    /// The letters of the person's name in their mail address.
    own: String,
}

/// A part of a link that may stay, as it may be written.
struct Kept {
    text: String,
    cut: bool,
    stand_in: bool,
}

impl Kept {
    fn as_it_is(text: &str) -> Self {
        Kept { text: text.into(), cut: false, stand_in: false }
    }
}

impl Cleaner {
    fn names_them(&self, part: &str) -> bool {
        self.own.len() >= MIN_OWN_NAME && letters(part).contains(&self.own)
    }

    /// `layer` is how many others this one was found in.
    fn address(&self, whole: &Url, layer: usize) -> Option<Address> {
        let site = web_host(whole).filter(|host| is_public_name(host))?;
        // What the owner registered is the same for everyone. What is before it may not be.
        let before = site.strip_suffix(registered(&site)?)?;
        if self.names_them(before) || before.split('.').any(looks_personal) {
            return None;
        }

        let mut url = whole.clone();
        url.set_query(None);
        url.set_fragment(None);
        url.set_username("").ok()?;
        url.set_password(None).ok()?;
        let mut cut = !whole.username().is_empty() || whole.password().is_some();
        let mut stand_in = false;

        // The code in a short link is all there is to it, and the same for many people.
        let shortened = SHORTENERS.contains(&site.as_str()) || companies::is_short_link(&site);
        let mut path: Vec<String> = Vec::new();
        let mut path_cut = false;
        for (n, part) in whole.path_segments()?.enumerate() {
            let Some(kept) = (if shortened && n == 0 { Some(Kept::as_it_is(part)) } else { self.path_part(part, layer) }) else {
                path_cut = true;
                break;
            };
            cut |= kept.cut;
            stand_in |= kept.stand_in;
            path.push(kept.text);
        }
        if path_cut && !path.is_empty() {
            path.push(String::new());
        }
        url.set_path(&path.join("/"));

        // Without the rest of the path it is another page, which has no use for these.
        let rest = [whole.query(), whole.fragment()].map(|part| part.filter(|p| !p.is_empty()));
        if path_cut || shortened {
            cut |= path_cut || rest.iter().any(Option::is_some);
        } else {
            let [query, fragment] = rest.map(|part| part.map(|p| self.fields(p, layer)));
            for kept in [&query, &fragment].into_iter().flatten() {
                cut |= kept.cut;
                stand_in |= kept.stand_in;
            }
            let text = |kept: Option<Kept>| kept.map(|k| k.text).filter(|t| !t.is_empty());
            url.set_query(text(query).as_deref());
            url.set_fragment(text(fragment).as_deref());
        }
        let url = String::from(url);
        (url.len() <= MAX_ADDRESS).then_some(Address { url, cut, stand_in })
    }

    fn path_part(&self, part: &str, layer: usize) -> Option<Kept> {
        let plain = percent_decoded(part);
        if let Some(kept) = self.value(&plain, layer) {
            return Some(Kept { text: percent_encoded(&kept.text), ..kept });
        }
        (!self.names_them(&plain) && !looks_personal(part)).then(|| Kept::as_it_is(part))
    }

    /// What may stay of `a=1&b=2`, or of a single value without a name.
    fn fields(&self, text: &str, layer: usize) -> Kept {
        let mut all = Kept::as_it_is("");
        for field in text.split('&').filter(|f| !f.is_empty()) {
            let Some(kept) = self.field(field, layer) else {
                all.cut = true;
                continue;
            };
            if !all.text.is_empty() {
                all.text.push('&');
            }
            all.text.push_str(&kept.text);
            all.cut |= kept.cut;
            all.stand_in |= kept.stand_in;
        }
        all
    }

    fn field(&self, field: &str, layer: usize) -> Option<Kept> {
        let is_page = |word: &str| PAGES.contains(&word.to_lowercase().replace('_', "-").as_str());
        // Whole first, because base64 can end in `=`.
        let plain = percent_decoded(field);
        if let Some(kept) = self.value(&plain, layer) {
            return Some(Kept { text: percent_encoded(&kept.text), ..kept });
        }
        let Some((name, value)) = field.split_once('=') else {
            return is_page(&plain).then(|| Kept::as_it_is(&plain));
        };
        let (name, value) = (percent_decoded(name), percent_decoded(value));
        let lower = name.to_lowercase();
        let ordinary = (1..=MAX_NAME).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        if !ordinary || looks_personal(&name) || self.names_them(&name) || DOES_SOMETHING.iter().any(|w| lower.contains(w)) {
            return None;
        }
        let kept = self.value(&value, layer).or_else(|| (CHOOSES_PAGE.contains(&lower.as_str()) && is_page(&value)).then(|| Kept::as_it_is(&value)))?;
        Some(Kept { text: format!("{name}={}", percent_encoded(&kept.text)), ..kept })
    }

    /// A mail address or a link, however it is encoded. None for anything else.
    fn value(&self, text: &str, layer: usize) -> Option<Kept> {
        if is_mail_address(text) {
            return Some(Kept { text: STAND_IN.into(), cut: false, stand_in: true });
        }
        if layer >= MAX_LAYERS {
            return None;
        }
        if let Some(link) = as_link(text) {
            return self.address(&link, layer + 1).map(|a| Kept { text: a.url, cut: a.cut, stand_in: a.stand_in });
        }
        decoded(text).into_iter().find_map(|(plain, form)| {
            let kept = self.value(&plain, layer + 1)?;
            Some(Kept { text: form.write(&kept.text), ..kept })
        })
    }
}

/// How a part of a link was written, so that its replacement can be written the same way.
enum Form {
    Percent,
    Hex { capitals: bool },
    Base64(Box<GeneralPurpose>),
}

impl Form {
    fn write(&self, text: &str) -> String {
        match self {
            Form::Percent => percent_encoded(text),
            Form::Hex { capitals: true } => text.bytes().map(|b| format!("{b:02X}")).collect(),
            Form::Hex { capitals: false } => text.bytes().map(|b| format!("{b:02x}")).collect(),
            Form::Base64(engine) => engine.encode(text),
        }
    }
}

/// Everything that `text` could say if it is encoded.
fn decoded(text: &str) -> Vec<(String, Form)> {
    let mut found = Vec::new();
    if text.contains('%') {
        found.push((percent_decoded(text).into_bytes(), Form::Percent));
    }
    if text.len() >= MIN_ENCODED && text.len() % 2 == 0 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        let bytes = (0..text.len()).step_by(2).filter_map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect();
        found.push((bytes, Form::Hex { capitals: text.bytes().any(|b| b.is_ascii_uppercase()) }));
    }
    let bare = text.trim_end_matches('=');
    if bare.len() >= MIN_ENCODED && text.len() - bare.len() <= 2 {
        let alphabet: &Alphabet = if bare.contains(['-', '_']) { &URL_SAFE } else { &STANDARD };
        if let Ok(bytes) = GeneralPurpose::new(alphabet, NO_PAD).decode(bare) {
            let without = bare.len() == text.len() && bare.len() % 4 != 0;
            found.push((bytes, Form::Base64(Box::new(GeneralPurpose::new(alphabet, if without { NO_PAD } else { PAD })))));
        }
    }
    let readable = |bytes: Vec<u8>| String::from_utf8(bytes).ok().filter(|t| !t.is_empty() && t != text && t.bytes().all(|b| b.is_ascii_graphic()));
    found.into_iter().filter_map(|(bytes, form)| Some((readable(bytes)?, form))).collect()
}

fn as_link(text: &str) -> Option<Url> {
    text.contains("//").then(|| Url::parse(text).ok()).flatten().filter(|url| web_host(url).is_some())
}

fn is_mail_address(text: &str) -> bool {
    text.split_once('@').is_some_and(|(name, site)| {
        !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+'".contains(&b)) && is_public_name(&site.to_lowercase())
    })
}

/// Also in a link in the link, and in what is encoded.
fn leads_off_a_list(url: &Url, layer: usize) -> bool {
    let says = |text: &str| LEAVES_A_LIST.iter().any(|w| text.to_lowercase().contains(w));
    fn hides(text: &str, layer: usize, says: &dyn Fn(&str) -> bool) -> bool {
        says(text)
            || layer <= MAX_LAYERS && (as_link(text).is_some_and(|url| leads_off_a_list(&url, layer + 1)) || decoded(text).iter().any(|(plain, _)| hides(plain, layer + 1, says)))
    }
    let path = url.path_segments().into_iter().flatten();
    let fields = [url.query(), url.fragment()].into_iter().flatten().flat_map(|part| part.split('&'));
    let values = fields.clone().filter_map(|field| Some(field.split_once('=')?.1));
    says(&percent_decoded(url.as_str())) || path.chain(fields).chain(values).any(|part| hides(&percent_decoded(part), layer, &says))
}

/// The link inside one that Outlook rewrote, which needs no request to find.
fn unwrapped(url: &Url) -> Url {
    let wrapped = web_host(url).is_some_and(|h| h.strip_suffix(SAFE_LINKS).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')));
    let inside = || url.query_pairs().find(|(name, _)| name == "url").and_then(|(_, value)| Url::parse(&value).ok()).filter(|inner| web_host(inner).is_some());
    wrapped.then(inside).flatten().unwrap_or_else(|| url.clone())
}

/// `@` may stand in every part of a link, and an address is easier to recognize with it.
fn percent_encoded(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~@".contains(&b);
    text.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while at < bytes.len() {
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether part of an address could stand for one person: an id, a token or a mail
/// address. It is better to cut too much, which only makes a check less certain.
fn looks_personal(part: &str) -> bool {
    let part = percent_decoded(part);
    part.len() > 60 || !part.is_ascii() || part.contains(['@', '=', ';', '&', '%', '+', '~', ':', ',']) || part.split(['-', '_', '.', ' ']).any(is_code)
}

/// `9f8a7c21` and `00412377`, but not `office365` or `verify2`.
fn is_code(word: &str) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let kinds: Vec<u8> = word.bytes().map(|b| if b.is_ascii_digit() { 0 } else if b.is_ascii_uppercase() { 1 } else { 2 }).collect();
    let letters_to_digits = kinds.windows(2).filter(|w| (w[0] == 0) != (w[1] == 0)).count();
    // `SignIn` has one change from small to capital, `kJxQwErTb` many.
    let rises = kinds.windows(2).filter(|w| w[0] == 2 && w[1] == 1).count();
    digits >= 6 || letters_to_digits >= 2 && word.len() >= 6 || rises >= 3 && word.len() >= 8 || word.len() >= 25
}

/// The link a message wants opened on one of its sites: one that asks for something,
/// or else the first.
pub fn main_link<'a>(source: &'a Source, site: &str) -> Option<&'a PageLink> {
    let on_site = || source.links.iter().filter(|l| web_host(&l.url).as_deref() == Some(site));
    on_site().find(|l| l.asks).or_else(|| on_site().next())
}

/// What may be sent about a site without asking. The front page if only a code in a
/// picture leads there.
pub fn to_scan(source: &Source, site: &str, own: &str) -> Option<Address> {
    match main_link(source, site) {
        Some(link) => link.without_personal_parts(own),
        None => PageLink { url: Url::parse(&format!("https://{site}/")).ok()?, words: String::new(), asks: false }
            .without_personal_parts(own)
            .map(|address| Address { cut: true, ..address }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "nora.whitfield@one.example";

    fn link(url: &str) -> PageLink {
        PageLink { url: Url::parse(url).unwrap(), words: "Sign in".into(), asks: true }
    }
    fn sent(url: &str) -> Option<(String, bool)> {
        link(url).without_personal_parts(OWN).map(|a| (a.url, a.cut))
    }
    fn base64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }
    fn hex(text: &str) -> String {
        text.bytes().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn a_page_keeps_its_path_when_nothing_in_it_is_personal() {
        for url in [
            "https://acc.example/", "https://acc.example/secure/login.php", "http://acc.example/office365/verify2/", "https://a-b.example/wp-content/themes/bank/SignIn",
            "https://www.acc.example/en-us/account-update/step_1.html", "https://xn--pypal-4ve.example/login", "https://login.secure.acc.example/2026/12/",
        ] {
            assert_eq!(sent(url), Some((url.into(), false)), "{url}");
        }
    }

    #[test]
    fn whatever_could_name_the_person_is_left_out() {
        for (url, expected) in [
            ("https://acc.example/secure/login?user=nora%40one.example&t=9f8a7c21", "https://acc.example/secure/login?user=johndoe@example.com"),
            ("https://nora:pw@acc.example/login", "https://acc.example/login"),
            ("https://click.example/ls/9f8a7c21b0d4e6/x", "https://click.example/ls/"),
            ("https://acc.example/reset/550e8400-e29b-41d4-a716-446655440000/now", "https://acc.example/reset/"),
            ("https://acc.example/hi/Nora.Whitfield/verify", "https://acc.example/hi/"),
            ("https://acc.example/hi/norawhitfield/verify", "https://acc.example/hi/"),
            ("https://acc.example/c/00412377", "https://acc.example/c/"),
            ("https://acc.example/u/nora%40one.example/9f8a7c21/x?page=login", "https://acc.example/u/johndoe@example.com/"),
            ("https://acc.example/login?user=nora&page=login&lang=en_US", "https://acc.example/login?page=login&lang=en_US"),
            ("https://acc.example/login?id=48213&page=48213&ref=login", "https://acc.example/login"),
            ("https://acc.example/login?qzkfjwpt&qzkfjwpt=", "https://acc.example/login"),
            ("https://acc.example/login?norawhitfield=nora@one.example&9f8a7c21=nora@one.example", "https://acc.example/login"),
            ("https://acc.example/login?approve=1&confirm_mail=nora@one.example&page=delete", "https://acc.example/login"),
            ("https://acc.example/login#/9f8a7c21", "https://acc.example/login"),
            ("https://u1.ct.sendgrid.net/ls/click?upn=u001.CqWsMmF4np8-2BkJxQwErTbLmZ-3D-3D", "https://u1.ct.sendgrid.net/ls/click"),
            // Not only an address, so there is something in it that the app doesn't know.
            ("https://acc.example/login?d=eyJlIjoibm9yYUBvbmUuZXhhbXBsZSJ9", "https://acc.example/login"),
            ("https://acc.example/login?d=nora@one.example,48213", "https://acc.example/login"),
            ("https://acc.example/go?url=https://9f8a7c21.b.example/&to=http://203.0.113.9/&u=javascript:alert(1)", "https://acc.example/go"),
            ("https://acc.example/t/kJxQwErTbLmZ", "https://acc.example/t/"),
            ("https://acc.example/a;jsessionid=12/b", "https://acc.example/"),
            ("https://acc.example/9f8a7c21", "https://acc.example/"),
        ] {
            assert_eq!(sent(url), Some((expected.into(), true)), "{url}");
        }
    }

    #[test]
    fn a_mail_address_is_replaced_in_the_form_it_had() {
        let (own, stand_in) = ("nora@one.example", STAND_IN);
        let url_safe = |text: &str| base64(text).replace('=', "").replace('+', "-").replace('/', "_");
        for (from, to) in [
            (format!("?email={own}"), format!("?email={stand_in}")),
            (format!("?email={own}&lang=en&page=login"), format!("?email={stand_in}&lang=en&page=login")),
            ("?email=nora%2540one.example".into(), format!("?email={stand_in}")),
            ("?email=Nora.Whitfield%2Bx@One.Example".into(), format!("?email={stand_in}")),
            ("?to=somebody.else@two.example".into(), format!("?to={stand_in}")),
            (format!("?{own}"), format!("?{stand_in}")),
            (format!("#{own}"), format!("#{stand_in}")),
            (format!("#email={own}"), format!("#email={stand_in}")),
            (format!("/{own}/verify"), format!("/{stand_in}/verify")),
            (format!("?u={}", base64(own)), format!("?u={}", percent_encoded(&base64(stand_in)))),
            (format!("?{}", base64(own)), format!("?{}", percent_encoded(&base64(stand_in)))),
            (format!("#{}", url_safe(own)), format!("#{}", url_safe(stand_in))),
            (format!("/{}/x", url_safe(own)), format!("/{}/x", url_safe(stand_in))),
            (format!("?u={}", hex(own)), format!("?u={}", hex(stand_in))),
            (format!("?u={}", hex(own).to_uppercase()), format!("?u={}", hex(stand_in).to_uppercase())),
            (format!("?u={}", percent_encoded(&base64(&base64(own)))), format!("?u={}", percent_encoded(&base64(&base64(stand_in))))),
        ] {
            let address = link(&format!("https://acc.example/login{from}")).without_personal_parts(OWN).unwrap();
            assert_eq!(address, Address { url: format!("https://acc.example/login{to}"), cut: false, stand_in: true }, "{from}");
        }
        let four_times = (0..4).fold(own.to_string(), |text, _| base64(&text));
        assert_eq!(sent(&format!("https://acc.example/login?u={}", percent_encoded(&four_times))), Some(("https://acc.example/login".into(), true)));
    }

    #[test]
    fn a_link_in_a_link_is_cleaned_too_but_never_opened_instead() {
        let inner = "https://b.example/login?e=nora@one.example&t=9f8a7c21";
        let clean = "https://b.example/login?e=johndoe@example.com";
        for (from, to) in [(percent_encoded(inner), percent_encoded(clean)), (percent_encoded(&base64(inner)), percent_encoded(&base64(clean))), (hex(inner), hex(clean))] {
            let address = link(&format!("https://acc.example/go?url={from}")).without_personal_parts(OWN).unwrap();
            assert_eq!(address, Address { url: format!("https://acc.example/go?url={to}"), cut: true, stand_in: true });
        }
        assert_eq!(sent("https://evil.example/go?url=https://google.com"), Some(("https://evil.example/go?url=https%3A%2F%2Fgoogle.com%2F".into(), false)));
        let deep = (0..5).fold(inner.to_string(), |url, n| format!("https://s{n}.example/go?url={}", percent_encoded(&url)));
        let address = link(&deep).without_personal_parts(OWN).unwrap();
        assert!(address.cut && !address.stand_in && !address.url.contains("b.example"), "{}", address.url);
    }

    /// The name and the address, however often what is sent is decoded.
    fn tells(text: &str, layer: usize) -> bool {
        let lower = text.to_lowercase();
        let pieces = || text.split(['/', '?', '&', '#']).flat_map(|p| [p, p.split_once('=').map_or("", |(_, value)| value)]);
        lower.contains("nora") || lower.contains("whitfield") || lower.contains("one.example") || lower.contains("9f8a7c21")
            || layer < 6 && pieces().any(|p| decoded(p).iter().any(|(plain, _)| tells(plain, layer + 1)))
    }

    #[test]
    fn nothing_personal_is_left_however_it_is_put_in() {
        let mut values: Vec<String> = ["nora@one.example", OWN, "nora.whitfield", "9f8a7c21", "nora@one.example|9f8a7c21", "https://b.example/nora@one.example?t=9f8a7c21#Nora.Whitfield"].map(String::from).to_vec();
        for _ in 0..3 {
            let last = values.clone();
            values.extend(last.iter().flat_map(|v| [base64(v), base64(v).replace('=', ""), hex(v), percent_encoded(v), format!("https://b.example/x?u={}", percent_encoded(v))]));
            values.sort();
            values.dedup();
        }
        assert!(tells(&base64(&hex(OWN)), 0) && tells(&format!("https://acc.example/?u={}", percent_encoded(&base64(OWN))), 0));
        for value in values.iter().map(|v| percent_encoded(v)) {
            for url in [format!("/x?u={value}"), format!("/x?{value}"), format!("/x?{value}=1"), format!("/x?page={value}"), format!("/x#{value}"), format!("/x#u={value}"), format!("/{value}/x")] {
                let whole = format!("https://acc.example{url}");
                if let Some((url, _)) = sent(&whole) {
                    assert!(!tells(&url, 0), "{url} from {whole}");
                }
            }
        }
    }

    #[test]
    fn an_address_saved_before_there_was_a_stand_in_still_loads() {
        let saved: Address = serde_json::from_str(r#"{"url":"https://acc.example/","cut":true}"#).unwrap();
        assert_eq!(saved, Address::front_page("acc.example"));
    }

    #[test]
    fn links_that_would_do_or_tell_something_are_never_sent() {
        for url in [
            "https://acc.example/unsubscribe", "https://acc.example/x?action=Opt-Out", "https://9f8a7c21.acc.example/login", "https://norawhitfield1.acc.example/", "https://nora.whitfield.acc.example/",
            "https://203.0.113.9/login", "http://localhost/login", "ftp://acc.example/x", "mailto:a@acc.example",
        ] {
            assert_eq!(sent(url), None, "{url}");
        }
        let leave = "https://acc.example/unsubscribe?u=1";
        for hidden in [base64(leave), hex(leave), base64(&base64(leave)), base64("{\"do\":\"unsubscribe\"}"), format!("https://b.example/?u={}", base64(leave))].map(|h| percent_encoded(&h)) {
            for url in [format!("https://acc.example/x?u={hidden}"), format!("https://acc.example/x#{hidden}"), format!("https://acc.example/{hidden}")] {
                assert_eq!(sent(&url), None, "{url}");
            }
        }
        let words = PageLink { words: "Click to UNSUBSCRIBE".into(), ..link("https://acc.example/u") };
        assert_eq!(words.without_personal_parts(OWN), None);
    }

    #[test]
    fn a_short_link_keeps_its_code_and_outlooks_are_undone() {
        assert_eq!(sent("https://bit.ly/3kJxQw9?x=1"), Some(("https://bit.ly/3kJxQw9".into(), true)));
        let wrapped = "https://nam02.safelinks.protection.outlook.com/?url=https%3A%2F%2Facc.example%2Flogin%3Fu%3Dnora&data=05%7C01%7Cnora%40one.example";
        assert_eq!(sent(wrapped), Some(("https://acc.example/login".into(), true)));
        assert_eq!(link(wrapped).whole().unwrap().url, "https://acc.example/login?u=nora");
        let inner = "https://safelinks.protection.outlook.com/?url=javascript%3Aalert(1)";
        assert_eq!(sent(inner).unwrap().0, "https://safelinks.protection.outlook.com/");
        assert_eq!(sent("https://safelinks.protection.outlook.com.evil.example/login?url=https%3A%2F%2Fa.example").unwrap().0, "https://safelinks.protection.outlook.com.evil.example/login?url=https%3A%2F%2Fa.example%2F");
    }

    #[test]
    fn the_link_that_asks_for_something_is_the_main_one() {
        let html = r#"<a href="https://acc.example/news">Our news</a> <p>Please <a href="https://acc.example/go/login?t=1"><img src="x" alt="Verify your account"></a> to sign in</p>
            <p><a href="https://acc.example/go/signin?t=1">Sign in to your account</a> <a href="https://other.example/">x</a>"#;
        let source = Source::new([], html, "");
        assert_eq!(source.links.len(), 4);
        assert_eq!(source.links[1].words, "Verify your account");
        assert_eq!(to_scan(&source, "acc.example", OWN).unwrap(), Address { url: "https://acc.example/go/signin".into(), cut: true, stand_in: false });
        assert_eq!(to_scan(&source, "other.example", OWN).unwrap(), Address { url: "https://other.example/".into(), cut: false, stand_in: false });
        assert_eq!(to_scan(&source, "in-a-code.example", OWN).unwrap(), Address::front_page("in-a-code.example"));
        let plain = Source::new([], "", "Log in at https://acc.example/a/b.\nBye");
        assert_eq!(to_scan(&plain, "acc.example", OWN).unwrap().url, "https://acc.example/a/b.");
    }
}
