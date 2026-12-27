//! Makes a message fit to show. Everything a sender wrote is hostile until it went
//! through here: only listed tags, attributes and styles are left, and nothing that
//! loads, runs or sends. The page's own content policy says the same once more, and
//! the app shows it without JavaScript.

use ammonia::Builder;
use mail_tidy_core::phishing::Body;
use mail_tidy_core::phone::{shown, site_named_in, site_of};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const TAGS: &[&str] = &[
    "a", "abbr", "address", "article", "b", "big", "blockquote", "br", "caption", "center", "cite", "code", "col", "colgroup", "dd", "del", "details", "div", "dl", "dt",
    "em", "figcaption", "figure", "font", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "i", "img", "ins", "kbd", "li", "main", "mark", "ol", "p", "pre",
    "q", "s", "samp", "section", "small", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "tt", "u", "ul", "wbr",
];
const ATTRIBUTES: &[&str] = &["align", "alt", "bgcolor", "border", "cellpadding", "cellspacing", "color", "colspan", "dir", "face", "height", "lang", "rowspan", "size", "style", "title", "valign", "width"];
/// None of these can load anything or put text over the rest of the page.
const STYLES: &[&str] = &[
    "background-color", "border", "border-bottom", "border-bottom-color", "border-bottom-style", "border-bottom-width", "border-collapse", "border-color", "border-left",
    "border-radius", "border-right", "border-spacing", "border-style", "border-top", "border-width", "color", "direction", "display", "font", "font-family", "font-size",
    "font-style", "font-weight", "height", "letter-spacing", "line-height", "list-style-type", "margin", "margin-bottom", "margin-left", "margin-right", "margin-top",
    "max-width", "min-width", "opacity", "overflow", "padding", "padding-bottom", "padding-left", "padding-right", "padding-top", "table-layout", "text-align",
    "text-decoration", "text-indent", "text-transform", "vertical-align", "visibility", "white-space", "width", "word-break", "word-wrap",
];
const MAX_LINKS: usize = 1_000;
const MAX_ADDRESS: usize = 4_000;
/// Where links in the page seem to go. No such name can exist (RFC 6761), and the
/// app asks what is behind the number before it opens anything.
pub const LINK: &str = "https://link.invalid/";
/// Far more than real messages have. The library that reads HTML takes minutes for
/// some that are nested deeper, and a sender can write one on purpose.
const MAX_DEPTH: usize = 400;
const PATIENCE: Duration = Duration::from_secs(5);
const STACK: usize = 16 * 1024 * 1024;
/// Tags that are often left open, or never closed.
const OFTEN_OPEN: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "wbr", "p", "li", "td", "th", "tr", "dt", "dd", "option", "o:p"];

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Link {
    /// The whole address, only for opening it.
    pub address: String,
    /// The part of the address that its owner registered, or the email address for `mailto:`.
    pub site: String,
    /// The full name of the host.
    pub host: String,
    /// The site that the link's words name, if that is another one.
    pub says: Option<String>,
}

pub struct Page {
    pub html: String,
    pub links: Vec<Link>,
    /// There are pictures that weren't loaded.
    pub pictures_left_out: bool,
}

/// What may be shown besides text.
#[derive(Clone, Default)]
pub struct Allowed {
    /// False for a possible scam: its links stay as text.
    pub links: bool,
    /// Pictures from the web, which tell the sender that the message was opened.
    pub pictures: bool,
    /// Pictures that came with the message, by the name its text uses for them, as `data:` addresses.
    pub inline: HashMap<String, String>,
}

pub fn page(html: &str, plain: &str, body: &Body, allowed: Allowed) -> Page {
    let pictures = allowed.pictures;
    let (content, links, pictures_left_out) = if html.trim().is_empty() { from_text(plain, body, &allowed) } else { from_html(html, body, allowed) };
    // Said once more, for the case that something got past the lists above.
    let policy = format!("default-src 'none'; style-src 'unsafe-inline'; img-src data:{}", if pictures { " https:" } else { "" });
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"referrer\" content=\"no-referrer\">\
         <style>body{{margin:12px;font:16px/1.5 sans-serif;overflow-wrap:anywhere;color:#1b1b1f;background:#fff}}img{{max-width:100%;height:auto}}\
         table{{max-width:100%}}pre{{white-space:pre-wrap}}a:link{{color:#0b57d0}}</style></head><body>{content}</body></html>"
    );
    Page { html, links, pictures_left_out }
}

/// How deep the tags are nested, roughly.
fn depth(html: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0);
    for tag in html.split('<').skip(1) {
        let (closes, tag) = tag.strip_prefix('/').map_or((false, tag), |rest| (true, rest));
        let name = tag.split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or_default().to_ascii_lowercase();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || OFTEN_OPEN.contains(&name.as_str()) {
            continue;
        }
        depth = if closes { depth.saturating_sub(1) } else { depth + 1 };
        deepest = deepest.max(depth);
    }
    deepest
}

fn from_html(html: &str, body: &Body, allowed: Allowed) -> (String, Vec<Link>, bool) {
    let not_safe = || ("<p>This message is written in a way that this app can't show safely.</p>".to_string(), Vec::new(), false);
    if depth(html) > MAX_DEPTH {
        return not_safe();
    }
    let found = Arc::new(Mutex::new((Vec::new(), false)));
    let (seen, says) = (found.clone(), names(body));
    let readable = html.to_string();
    let (done, wait) = mpsc::channel();
    let work = move || {
        let clean = Builder::empty()
            .tags(TAGS.iter().copied().collect())
            .clean_content_tags(["script", "style", "title", "template", "noscript", "svg", "math", "object", "iframe"].into())
            .generic_attributes(ATTRIBUTES.iter().copied().collect())
            .tag_attributes(HashMap::from([("a", HashSet::from(["href"])), ("img", HashSet::from(["src"])), ("ol", HashSet::from(["start", "type"]))]))
            .url_schemes(["http", "https", "mailto", "cid", "data"].into())
            .filter_style_properties(STYLES.iter().copied().collect())
            .link_rel(None)
            .attribute_filter(move |tag, attribute, value| match (tag, attribute) {
                ("a", "href") if allowed.links => {
                    let mut seen = seen.lock().ok()?;
                    let number = add_link(&mut seen.0, value, &says)?;
                    Some(Cow::Owned(format!("{LINK}{number}")))
                }
                ("a", "href") => None,
                ("img", "src") => {
                    let inline = value.trim().strip_prefix("cid:").map(|name| allowed.inline.get(name));
                    match inline {
                        Some(Some(data)) => Some(Cow::Owned(data.clone())),
                        None if allowed.pictures && value.trim().starts_with("https://") => Some(Cow::Borrowed(value)),
                        _ => {
                            seen.lock().ok()?.1 = true;
                            None
                        }
                    }
                }
                (_, "style") if value.to_lowercase().contains("url") || value.contains('\\') => None,
                _ => Some(Cow::Borrowed(value)),
            })
            .clean(&readable)
            .to_string();
        // Nobody waits any more if it took too long.
        let _ = done.send(clean);
    };
    let started = std::thread::Builder::new().stack_size(STACK).spawn(work).is_ok();
    let Some(clean) = started.then(|| wait.recv_timeout(PATIENCE).ok()).flatten() else { return not_safe() };
    let mut found = found.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    (clean, std::mem::take(&mut found.0), found.1)
}

fn from_text(plain: &str, body: &Body, allowed: &Allowed) -> (String, Vec<Link>, bool) {
    let (mut out, mut links, says) = (String::from("<pre style=\"font:inherit\">"), Vec::new(), names(body));
    for line in plain.lines() {
        for word in line.split_inclusive(' ') {
            let address = word.trim_start_matches(|c: char| "<([\"".contains(c)).trim_end_matches(|c: char| c.is_whitespace() || ">)]\",.;:!?".contains(c));
            let number = Some(address).filter(|a| allowed.links && (a.starts_with("https://") || a.starts_with("http://"))).and_then(|a| add_link(&mut links, a, &says));
            match (number, word.split_once(address)) {
                (Some(number), Some((before, after))) => out += &format!("{}<a href=\"{LINK}{number}\">{}</a>{}", escaped(before), escaped(address), escaped(after)),
                _ => out += &escaped(word),
            }
        }
        out.push('\n');
    }
    out += "</pre>";
    (out, links, false)
}

/// Without characters that would hide or reorder what a person reads.
fn escaped(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).fold(String::new(), |mut out, c| {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c => out.push(c),
        }
        out
    })
}

/// The site each host is said to be, where a link's words name another one.
fn names(body: &Body) -> HashMap<String, String> {
    let other = |l: &mail_tidy_core::phishing::Link| {
        let says = site_named_in(l.shown.as_deref()?)?;
        let (site, _) = site_of(&format!("https://{}/", l.host))?;
        (says != site).then(|| (l.host.clone(), says))
    };
    body.links.iter().filter_map(other).collect()
}

/// None for an address that can't be opened from a message.
fn add_link(links: &mut Vec<Link>, address: &str, says: &HashMap<String, String>) -> Option<usize> {
    let address = address.trim();
    if links.len() >= MAX_LINKS || address.len() > MAX_ADDRESS || address.chars().any(char::is_control) {
        return None;
    }
    let link = if let Some(rest) = address.strip_prefix("mailto:") {
        let to = shown(rest.split('?').next().unwrap_or_default(), 200);
        Link { address: address.into(), site: to.clone(), host: to, says: None }
    } else {
        let (site, host) = site_of(address)?;
        Link { address: address.into(), says: says.get(&host).cloned(), site, host }
    };
    let there = links.iter().position(|l| *l == link);
    Some(there.unwrap_or_else(|| {
        links.push(link);
        links.len() - 1
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown_as(html: &str, allowed: Allowed) -> Page {
        page(html, "", &Body::default(), allowed)
    }
    fn body_of(page: &Page) -> &str {
        page.html.split_once("<body>").unwrap().1.strip_suffix("</body></html>").unwrap()
    }
    fn all() -> Allowed {
        Allowed { links: true, pictures: true, inline: HashMap::new() }
    }

    #[test]
    fn nothing_that_runs_loads_or_sends_is_left() {
        let hostile = [
            "<script>steal()</script>", "<img src=x onerror=alert(1)>", "<svg onload=alert(1)><a href='https://evil.example'>x</a></svg>", "<iframe src='https://evil.example'></iframe>",
            "<form action='https://evil.example'><input name=password type=password><button>Go</button></form>", "<a href='javascript:alert(1)'>x</a>",
            "<a href='intent://scan/#Intent;scheme=x;end'>x</a>", "<a href='file:///data/data/app'>x</a>", "<a href='content://sms'>x</a>", "<meta http-equiv=refresh content='0;url=https://evil.example'>",
            "<link rel=stylesheet href='https://evil.example/a.css'>", "<style>@import url(https://evil.example/a.css)</style>", "<div style='background:url(https://evil.example/a)'>x</div>",
            "<div style='background-color:u\\72l(https://evil.example)'>x</div>", "<div style='position:fixed;top:0'>x</div>", "<object data='https://evil.example'></object>", "<base href='https://evil.example'>",
            "<video src='https://evil.example' autoplay></video>", "<math><mtext><img src=x onerror=1></mtext></math>", "<table background='https://evil.example/a'><tr><td>x</td></tr></table>",
            "<img srcset='https://evil.example/a 2x'>", "<a href='https://good.example' ping='https://evil.example'>x</a>", "<img src='http://evil.example/a'>", "<img src='data:text/html,x'>",
        ];
        for html in hostile {
            let page = shown_as(html, all());
            let body = body_of(&page).to_lowercase();
            for bad in ["evil.example", "script", "onerror", "onload", "<form", "<input", "<iframe", "javascript:", "intent:", "file:", "content:", "url(", "fixed", "data:", "ping", "<meta", "<base", "<style"] {
                assert!(!body.contains(bad), "{bad} in {body}");
            }
        }
    }

    #[test]
    fn a_link_shows_where_it_goes_and_is_not_in_the_page_itself() {
        let html = "<a href='https://login.evil.example/a?b=1&amp;c'>www.bank.com</a> <a href='mailto:Ann@x.example?subject=Hi'>Ann</a> <a href='https://login.evil.example/a?b=1&amp;c'>again</a>";
        let body = Body { links: vec![mail_tidy_core::phishing::Link { host: "login.evil.example".into(), shown: Some("www.bank.com".into()), asks: false }], ..Default::default() };
        let page = page(html, "", &body, all());
        assert_eq!(body_of(&page), "<a href=\"https://link.invalid/0\">www.bank.com</a> <a href=\"https://link.invalid/1\">Ann</a> <a href=\"https://link.invalid/0\">again</a>");
        assert_eq!(page.links[0], Link { address: "https://login.evil.example/a?b=1&c".into(), site: "evil.example".into(), host: "login.evil.example".into(), says: Some("bank.com".into()) });
        assert_eq!((page.links.len(), page.links[1].site.as_str()), (2, "Ann@x.example"));
    }

    #[test]
    fn links_in_a_possible_scam_are_only_text() {
        let allowed = Allowed::default();
        let page = shown_as("<a href='https://evil.example'>Sign in</a><img src='https://evil.example/a'>", allowed.clone());
        assert_eq!((body_of(&page), page.links.len()), ("<a>Sign in</a><img>", 0));
        let text = super::page("", "Go to https://evil.example/x now", &Body::default(), allowed);
        assert!(!text.html.contains("href=\"https") && text.links.is_empty());
    }

    #[test]
    fn pictures_load_only_when_they_are_allowed() {
        let html = "<img src='https://shop.example/a.png' alt='Logo'><img src='cid:b@x'>";
        let without = shown_as(html, Allowed { links: true, ..Default::default() });
        assert!(without.pictures_left_out && !without.html.contains("shop.example") && without.html.contains("img-src data:\"") && without.html.contains("alt=\"Logo\""));
        let with = shown_as(html, Allowed { inline: HashMap::from([("b@x".into(), "data:image/png;base64,AA".into())]), ..all() });
        assert!(!with.pictures_left_out && with.html.contains("src=\"https://shop.example/a.png\"") && with.html.contains("src=\"data:image/png;base64,AA\"") && with.html.contains("img-src data: https:"));
    }

    #[test]
    fn ordinary_formatting_survives() {
        let html = "<table width=600 cellpadding=4><tr><td style='color:red;position:absolute;padding:4px' align=center><b>Hi</b></td></tr></table><p style='display:none'>preview</p>";
        let page = shown_as(html, all());
        for kept in ["width=\"600\"", "color:red", "padding:4px", "<b>Hi</b>", "display:none"] {
            assert!(page.html.replace(": ", ":").contains(kept), "{kept} in {}", page.html);
        }
        assert!(!page.html.contains("absolute"));
    }

    #[test]
    fn plain_text_is_only_ever_text() {
        let page = page("", "1 < 2 & <b>x</b>\nSee (https://shop.example/a?b=1&c=2). \u{202e}evil", &Body::default(), all());
        assert_eq!(body_of(&page), "<pre style=\"font:inherit\">1 &lt; 2 &amp; &lt;b&gt;x&lt;/b&gt;\nSee (<a href=\"https://link.invalid/0\">https://shop.example/a?b=1&amp;c=2</a>). evil\n</pre>");
        assert_eq!(page.links[0].address, "https://shop.example/a?b=1&c=2");
    }

    #[test]
    fn a_message_nested_without_end_does_not_end_the_app() {
        for (html, shows) in [("<div>".repeat(50_000), false), ("<b><i>".repeat(5_000), false), ("<div>".repeat(300) + "deep", true), ("<p>one<br><li>two".repeat(5_000), true)] {
            let started = std::time::Instant::now();
            assert_eq!(!shown_as(&html, all()).html.contains("can't show safely"), shows, "{}", &html[..20]);
            assert!(started.elapsed() < PATIENCE);
        }
    }
}
