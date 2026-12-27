//! What the app says about the page behind a link. URLScan opened it, an AI model
//! may have described its picture, and the fixed rules here compare that with whose
//! site it is. Every sentence is the app's own, and none of them calls a page safe,
//! because scam pages can show a scanner something else.

use crate::companies::{self, Named};
use crate::phishing::{registered, SHORTENERS};
use serde::{Deserialize, Serialize};

/// A site this new is worth a mention.
const YOUNG_DAYS: u64 = 60;

/// What URLScan found out about a page. Only what it measured, and nothing that
/// whoever made the page wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub malicious: bool,
    /// Where the link ended up. None if nothing opened.
    pub site: Option<String>,
    pub status: Option<u16>,
    /// How long ago the site's name was registered.
    pub age_days: Option<u64>,
    pub password_box: bool,
}

/// What a page wants from whoever opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wants {
    Nothing,
    Password,
    Code,
    Card,
    Personal,
    Call,
    Download,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shows {
    Page,
    /// It asks whether the visitor is a person.
    Puzzle,
    Error,
    Blank,
    /// A browser or a security company warns about the page.
    Warning,
}

/// What a model said the picture of a page shows. It is told neither the address nor
/// anything about the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub company: String,
    pub wants: Wants,
    pub shows: Shows,
}

/// Saved with the message. The first and the last were all there was before the app
/// looked at pages, and are still read from files of that time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Finding {
    Malicious,
    /// Something else in between blocked the page as dangerous.
    Reported,
    /// Poses as a listed company to get a password, a code or a card.
    LoginTheft { company: String, site: String },
    /// Poses as one to get a call or a download.
    Poses { company: String, site: String, wants: Wants },
    /// Asks for a secret, and nothing shows whose page it is.
    AsksForSecret { wants: Wants, site: String, days: Option<u64> },
    Genuine { company: String, site: String },
    Unknown(Why),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Without the personal part there is nothing to look at.
    Personal,
    Puzzle,
    Gone,
    Blank,
    /// The scanner was sent to a well-known site, which is a way to hide from it.
    Elsewhere,
    /// URLScan didn't finish, or the app was closed meanwhile.
    Unfinished,
    /// No model looked at the picture.
    Unseen,
}

/// How the window shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warning,
    Caution,
    Plain,
}

fn is_secret(wants: Wants) -> bool {
    matches!(wants, Wants::Password | Wants::Code | Wants::Card)
}

/// `asked` is the site the link names. `senders_own` is whether that is also the
/// confirmed site of whoever sent the message.
pub fn judge(asked: &str, page: &Page, seen: Option<&Seen>, senders_own: bool) -> Finding {
    if page.malicious {
        return Finding::Malicious;
    }
    if seen.is_some_and(|s| s.shows == Shows::Warning) {
        return Finding::Reported;
    }
    let Some(site) = page.site.as_deref() else { return Finding::Unknown(Why::Gone) };
    let says: Option<Named> = seen.and_then(|s| companies::named(&s.company)).or_else(|| companies::imitated(site));
    let wants = match seen.map(|s| s.wants) {
        // A model can overlook a box, but URLScan counts them.
        Some(Wants::Nothing | Wants::Personal) | None if page.password_box => Wants::Password,
        wants => wants.unwrap_or(Wants::Nothing),
    };
    let official = companies::is_a_companys_page(site);
    let own = says.is_some_and(|c| c.owns_page(site));
    let named = |c: Named| (c.title(), site.to_string());
    // SharePoint asks for a code before it shows a shared file, on a site with anyone's pages.
    if let Some((company, site)) = says.filter(|c| !c.has_site(site) && !official).map(named) {
        if is_secret(wants) {
            return Finding::LoginTheft { company, site };
        }
        if matches!(wants, Wants::Call | Wants::Download) {
            return Finding::Poses { company, site, wants };
        }
    }
    // A survey or a store's own partner can carry a company's name too, so personal
    // details are only a caution.
    let details = wants == Wants::Personal && says.is_some() && !own;
    let settled = senders_own && registered(site) == registered(asked) && page.age_days.is_some_and(|days| days >= YOUNG_DAYS);
    // Another company's name on a listed company's site is odd, but no proof.
    if (is_secret(wants) || details) && !settled && (!official || says.is_some() && !own) {
        return Finding::AsksForSecret { wants, site: site.to_string(), days: page.age_days.filter(|days| *days < YOUNG_DAYS) };
    }
    let expected = registered(site) == registered(asked)
        || registered(asked).is_some_and(|d| SHORTENERS.contains(&d))
        || registered(site).is_some_and(|d| companies::shortens(asked, d));
    match seen.map(|s| s.shows) {
        _ if official && !expected => Finding::Unknown(Why::Elsewhere),
        Some(Shows::Puzzle) => Finding::Unknown(Why::Puzzle),
        Some(Shows::Error) => Finding::Unknown(Why::Gone),
        Some(Shows::Blank) => Finding::Unknown(Why::Blank),
        _ if page.status.is_some_and(|s| s >= 400) => Finding::Unknown(Why::Gone),
        _ => match says.filter(|_| own) {
            Some(company) => { let (company, site) = named(company); Finding::Genuine { company, site } }
            None if seen.is_none() => Finding::Unknown(Why::Unseen),
            None => Finding::Nothing,
        },
    }
}

impl Finding {
    pub fn level(&self) -> Level {
        match self {
            Finding::Malicious | Finding::Reported | Finding::LoginTheft { .. } | Finding::Poses { .. } => Level::Warning,
            Finding::AsksForSecret { .. } => Level::Caution,
            Finding::Genuine { .. } | Finding::Unknown(_) | Finding::Nothing => Level::Plain,
        }
    }

    pub fn is_warning(&self) -> bool {
        self.level() == Level::Warning
    }

    /// `cut` is whether something was left out of the link, and `stand_in` whether a
    /// made-up mail address was put into it.
    pub fn text(&self, cut: bool, stand_in: bool) -> String {
        match self {
            Finding::Malicious => "Dangerous: URLScan calls this page malicious. Don't open it.".into(),
            Finding::Reported => "Dangerous: this page is blocked because others reported it. Don't open it.".into(),
            Finding::LoginTheft { company, site } => {
                format!("Likely login theft: the page looks like it's from {company}, but it's on {site}. Don't type a password, a code or a card number there.")
            }
            Finding::Poses { company, site, wants } => {
                let what = match wants {
                    Wants::Call => "Don't call the number on it.",
                    _ => "Don't download anything from it.",
                };
                format!("Likely scam page: it looks like it's from {company}, but it's on {site}. {what}")
            }
            Finding::AsksForSecret { wants, site, days } => {
                let what = match wants {
                    Wants::Code => "a code",
                    Wants::Card => "a card number",
                    Wants::Personal => "personal details",
                    _ => "a password",
                };
                let young = days.map(|days| match days {
                    0 | 1 => format!(" {site} was only registered in the last day or two, which is common for scams."),
                    days => format!(" {site} was only registered {days} days ago, which is common for scams."),
                });
                let whose = if companies::anyone_can_publish(site) { format!("anyone can make a page on {site}") } else { format!("the app can't tell whose site {site} is") };
                format!("Be careful: the page asks for {what}, and {whose}.{}", young.unwrap_or_default())
            }
            Finding::Genuine { company, site } => format!("The page is on {site}, which belongs to {company}. The message can still be a scam."),
            Finding::Unknown(why) => {
                let why = match why {
                    Why::Personal => "the link only works with its personal part, which the app didn't send.",
                    Why::Puzzle => "the page wants proof that a person is looking, so the scanner didn't get in.",
                    Why::Gone if cut => "nothing opened without the personal part of the link.",
                    Why::Gone if stand_in => "nothing opened with the made-up address that the app used in place of yours.",
                    Why::Gone => "the page didn't open. It may be gone.",
                    Why::Blank => "the page was empty for the scanner.",
                    Why::Elsewhere => "the scanner was sent on to a well-known site. Scams do that to hide.",
                    Why::Unfinished => "URLScan didn't finish.",
                    Why::Unseen => "URLScan found nothing wrong, but no AI could look at the page.",
                };
                format!("Couldn't tell: {why}")
            }
            Finding::Nothing if cut => "Found nothing wrong, but the app left out the personal part of the link, so you may see another page. It isn't proof that it's safe.".into(),
            Finding::Nothing if stand_in => "Found nothing wrong, but the app used a made-up address in place of yours, so you may see another page. It isn't proof that it's safe.".into(),
            Finding::Nothing => "Found nothing wrong. That isn't proof that it's safe.".into(),
        }
    }

    /// Why the message is suspicious, for the list of reasons.
    pub fn reason(&self) -> Option<String> {
        Some(match self {
            Finding::Malicious => "A link goes to a site that URLScan calls malicious. Don't open it".into(),
            Finding::Reported => "A link goes to a page that is blocked because others reported it. Don't open it".into(),
            Finding::LoginTheft { company, site } => format!("A link leads to likely login theft: a page that looks like it's from {company}, on {site}"),
            Finding::Poses { company, site, .. } => format!("A link leads to a likely scam page that looks like it's from {company}, on {site}"),
            _ => return None,
        })
    }

    /// The same for an AI model that reads the message again.
    pub(crate) fn for_model(&self) -> Option<&'static str> {
        match self {
            Finding::Malicious => Some("URLScan calls this site malicious"),
            Finding::Reported => Some("This page is blocked as reported"),
            Finding::LoginTheft { .. } | Finding::Poses { .. } => Some("This page poses as a well-known company"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(site: &str) -> Page {
        Page { site: Some(site.into()), status: Some(200), ..Default::default() }
    }
    fn seen(company: &str, wants: Wants) -> Seen {
        Seen { company: company.into(), wants, shows: Shows::Page }
    }
    fn verdict(site: &str, company: &str, wants: Wants) -> Finding {
        judge(site, &page(site), Some(&seen(company, wants)), false)
    }
    fn theft(company: &str, site: &str) -> Finding {
        Finding::LoginTheft { company: company.into(), site: site.into() }
    }

    #[test]
    fn a_company_page_on_a_strange_site_is_login_theft() {
        for wants in [Wants::Password, Wants::Code, Wants::Card] {
            assert_eq!(verdict("acc.example", "Google", wants), theft("Google", "acc.example"));
        }
        assert_eq!(verdict("docs.google.com", "Microsoft Outlook", Wants::Password), theft("Microsoft", "docs.google.com"));
        // URLScan counts the boxes, so a model that overlooks one doesn't matter.
        let boxed = Page { password_box: true, ..page("acc.example") };
        assert_eq!(judge("acc.example", &boxed, Some(&seen("PayPal", Wants::Nothing)), false), theft("PayPal", "acc.example"));
        assert_eq!(judge("paypal-secure.example", &Page { password_box: true, ..page("paypal-secure.example") }, None, false), theft("PayPal", "paypal-secure.example"), "without a model");
        let text = theft("Google", "acc.example").text(false, false);
        assert!(text.starts_with("Likely login theft: ") && text.contains("Google") && text.contains("acc.example"));
    }

    #[test]
    fn a_companys_own_sign_in_is_never_login_theft() {
        for (site, company) in [("accounts.google.com", "Google"), ("login.live.com", "Outlook"), ("login.microsoftonline.com", "Microsoft 365"), ("www.icloud.com", "Apple"), ("www.chase.com", "Chase"), ("secure.login.gov", "Social Security")] {
            let found = judge(site, &Page { password_box: true, ..page(site) }, Some(&seen(company, Wants::Password)), false);
            assert!(matches!(found, Finding::Genuine { .. }), "{site}: {found:?}");
            assert_eq!(found.level(), Level::Plain);
        }
        assert!(matches!(verdict("www.linkedin.com", "Google", Wants::Password), Finding::AsksForSecret { .. }), "odd, but no proof");
    }

    #[test]
    fn other_wishes_of_a_fake_page_are_a_scam_and_a_name_in_passing_is_nothing() {
        let found = verdict("alert.example", "Microsoft", Wants::Call);
        assert!(found.is_warning() && found.text(false, false).contains("Don't call"));
        assert!(verdict("alert.example", "Norton", Wants::Download).text(false, false).contains("Don't download"));
        let survey = verdict("survey.example", "Walmart", Wants::Personal);
        assert!(survey.level() == Level::Caution && survey.text(false, false).contains("personal details"));
        assert_eq!(verdict("news.example", "Google", Wants::Nothing), Finding::Nothing);
    }

    #[test]
    fn a_secret_asked_for_by_nobody_known_is_only_a_caution() {
        let young = Page { password_box: true, age_days: Some(6), ..page("shop.example") };
        let found = judge("shop.example", &young, Some(&seen("Nora's shop", Wants::Password)), true);
        assert_eq!(found, Finding::AsksForSecret { wants: Wants::Password, site: "shop.example".into(), days: Some(6) }, "a scammer can confirm a new site of their own");
        assert!(found.level() == Level::Caution && found.reason().is_none() && found.text(false, false).contains("6 days"));
        let old = Page { age_days: Some(900), ..young };
        assert!(matches!(judge("shop.example", &old, Some(&seen("", Wants::Password)), false), Finding::AsksForSecret { days: None, .. }));
        assert_eq!(judge("shop.example", &old, Some(&seen("", Wants::Password)), true), Finding::Nothing, "the sender's own shop");
        for (site, company, wants) in [("docs.google.com", "Google", Wants::Password), ("acme.sharepoint.com", "Microsoft", Wants::Code)] {
            let found = verdict(site, company, wants);
            assert!(found.level() == Level::Caution && found.text(false, false).contains("anyone can make a page"), "{site}");
        }
    }

    #[test]
    fn what_a_scanner_may_have_missed_is_never_called_fine() {
        let shows = |shows| judge("acc.example", &page("acc.example"), Some(&Seen { shows, ..seen("", Wants::Nothing) }), false);
        assert_eq!(shows(Shows::Puzzle), Finding::Unknown(Why::Puzzle));
        assert_eq!(shows(Shows::Error), Finding::Unknown(Why::Gone));
        assert_eq!(shows(Shows::Blank), Finding::Unknown(Why::Blank));
        assert_eq!(shows(Shows::Warning), Finding::Reported);
        assert_eq!(judge("acc.example", &Page::default(), None, false), Finding::Unknown(Why::Gone));
        assert_eq!(judge("acc.example", &page("acc.example"), None, false), Finding::Unknown(Why::Unseen));
        assert_eq!(judge("acc.example", &Page { status: Some(404), ..page("acc.example") }, Some(&seen("", Wants::Nothing)), false), Finding::Unknown(Why::Gone));
        let hidden = judge("acc.example", &page("www.google.com"), Some(&seen("Google", Wants::Nothing)), false);
        assert_eq!(hidden, Finding::Unknown(Why::Elsewhere));
        for asked in ["bit.ly", "g.co"] {
            assert!(matches!(judge(asked, &page("www.google.com"), Some(&seen("Google", Wants::Nothing)), false), Finding::Genuine { .. }), "{asked}");
        }
        let malicious = Page { malicious: true, ..page("www.google.com") };
        assert_eq!(judge("www.google.com", &malicious, Some(&seen("Google", Wants::Nothing)), true), Finding::Malicious);
    }

    #[test]
    fn no_sentence_promises_safety_and_old_files_are_read() {
        let all = [Finding::Nothing, Finding::Unknown(Why::Unseen), verdict("accounts.google.com", "Google", Wants::Password)];
        for text in all.iter().flat_map(|f| [f.text(true, false), f.text(false, true), f.text(false, false)]) {
            assert!(!text.contains("is safe") && !text.contains("it's safe.") || text.contains("isn't proof"), "{text}");
        }
        assert_eq!(serde_json::from_str::<Vec<Finding>>(r#"["malicious","nothing"]"#).unwrap(), [Finding::Malicious, Finding::Nothing]);
        let saved = serde_json::to_string(&theft("Google", "a.example")).unwrap();
        assert_eq!(serde_json::from_str::<Finding>(&saved).unwrap(), theft("Google", "a.example"));
    }
}
