//! Whole links from a message, and how to leave out what in them could name the
//! person. Opening a whole link can confirm that an address is in use, use up a
//! one-time link or approve something, so only what `without_personal_parts`
//! leaves may be sent anywhere without asking.

use crate::analyze::normalized;
use crate::companies;
use crate::phishing::{is_public_name, registered, web_host, SHORTENERS};
use crate::source::Source;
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
}

impl Address {
    pub fn front_page(site: &str) -> Self {
        Address { url: format!("https://{site}/"), cut: true }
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
        let whole = Address { url, cut: false };
        (whole.url.len() <= MAX_ADDRESS && whole.site().is_some()).then_some(whole)
    }

    fn leaves_a_list(&self) -> bool {
        let in_address = percent_decoded(self.url.as_str()).to_lowercase();
        let in_words = normalized(&self.words);
        LEAVES_A_LIST.iter().any(|w| in_address.contains(w) || in_words.contains(w))
    }

    /// The link without what could name the person, whose mail address is `own`.
    /// None if opening even that could tell the sender something, or do something.
    pub fn without_personal_parts(&self, own: &str) -> Option<Address> {
        if self.leaves_a_list() {
            return None;
        }
        let mut url = unwrapped(&self.url);
        let site = web_host(&url).filter(|host| is_public_name(host))?;
        // `nora.whitfield` may also be written `norawhitfield`.
        let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let own = letters(own.split(['@', '+']).next().unwrap_or(""));
        let names_them = |part: &str| own.len() >= MIN_OWN_NAME && letters(part).contains(&own);
        // What the owner registered is the same for everyone. What is before it may not be.
        let before = site.strip_suffix(registered(&site)?)?;
        if names_them(before) || before.split('.').any(looks_personal) {
            return None;
        }

        let whole = url.clone();
        url.set_query(None);
        url.set_fragment(None);
        url.set_username("").ok()?;
        url.set_password(None).ok()?;
        // The code in a short link is all there is to it, and the same for many people.
        let shortened = SHORTENERS.contains(&site.as_str()) || companies::is_short_link(&site);
        let parts: Vec<String> = url.path_segments()?.map(String::from).collect();
        let keep = |(n, part): &(usize, &String)| shortened && *n == 0 || !names_them(&percent_decoded(part)) && !looks_personal(part);
        let kept: Vec<&str> = parts.iter().enumerate().take_while(keep).map(|(_, part)| part.as_str()).collect();
        if kept.len() < parts.len() {
            let path = kept.join("/");
            url.set_path(&if path.is_empty() { path } else { format!("{path}/") });
        }
        let cut = url != whole;
        let url = String::from(url);
        (url.len() <= MAX_ADDRESS).then_some(Address { url, cut })
    }
}

/// The link inside one that Outlook rewrote, which needs no request to find.
fn unwrapped(url: &Url) -> Url {
    let wrapped = web_host(url).is_some_and(|h| h.strip_suffix(SAFE_LINKS).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')));
    let inside = || url.query_pairs().find(|(name, _)| name == "url").and_then(|(_, value)| Url::parse(&value).ok()).filter(|inner| web_host(inner).is_some());
    wrapped.then(inside).flatten().unwrap_or_else(|| url.clone())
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
            ("https://acc.example/secure/login?user=nora%40one.example&t=9f8a7c21", "https://acc.example/secure/login"),
            ("https://acc.example/login#nora@one.example", "https://acc.example/login"),
            ("https://nora:pw@acc.example/login", "https://acc.example/login"),
            ("https://click.example/ls/9f8a7c21b0d4e6/x", "https://click.example/ls/"),
            ("https://acc.example/reset/550e8400-e29b-41d4-a716-446655440000/now", "https://acc.example/reset/"),
            ("https://acc.example/u/nora%40one.example/verify", "https://acc.example/u/"),
            ("https://acc.example/hi/Nora.Whitfield/verify", "https://acc.example/hi/"),
            ("https://acc.example/hi/norawhitfield/verify", "https://acc.example/hi/"),
            ("https://acc.example/c/00412377", "https://acc.example/c/"),
            ("https://acc.example/t/bm9yYUBvbmUuZXhhbXBsZQ%3D%3D", "https://acc.example/t/"),
            ("https://acc.example/t/kJxQwErTbLmZ", "https://acc.example/t/"),
            ("https://acc.example/a;jsessionid=12/b", "https://acc.example/"),
            ("https://acc.example/9f8a7c21", "https://acc.example/"),
        ] {
            assert_eq!(sent(url), Some((expected.into(), true)), "{url}");
        }
    }

    #[test]
    fn links_that_would_do_or_tell_something_are_never_sent() {
        for url in [
            "https://acc.example/unsubscribe", "https://acc.example/x?action=Opt-Out", "https://9f8a7c21.acc.example/login", "https://norawhitfield1.acc.example/", "https://nora.whitfield.acc.example/",
            "https://203.0.113.9/login", "http://localhost/login", "ftp://acc.example/x", "mailto:a@acc.example",
        ] {
            assert_eq!(sent(url), None, "{url}");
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
        assert_eq!(sent("https://safelinks.protection.outlook.com.evil.example/login?url=https%3A%2F%2Fa.example").unwrap().0, "https://safelinks.protection.outlook.com.evil.example/login");
    }

    #[test]
    fn the_link_that_asks_for_something_is_the_main_one() {
        let html = r#"<a href="https://acc.example/news">Our news</a> <p>Please <a href="https://acc.example/go/login?t=1"><img src="x" alt="Verify your account"></a> to sign in</p>
            <p><a href="https://acc.example/go/signin?t=1">Sign in to your account</a> <a href="https://other.example/">x</a>"#;
        let source = Source::new([], html, "");
        assert_eq!(source.links.len(), 4);
        assert_eq!(source.links[1].words, "Verify your account");
        assert_eq!(to_scan(&source, "acc.example", OWN).unwrap(), Address { url: "https://acc.example/go/signin".into(), cut: true });
        assert_eq!(to_scan(&source, "other.example", OWN).unwrap(), Address { url: "https://other.example/".into(), cut: false });
        assert_eq!(to_scan(&source, "in-a-code.example", OWN).unwrap(), Address::front_page("in-a-code.example"));
        let plain = Source::new([], "", "Log in at https://acc.example/a/b.\nBye");
        assert_eq!(to_scan(&plain, "acc.example", OWN).unwrap().url, "https://acc.example/a/b.");
    }
}
