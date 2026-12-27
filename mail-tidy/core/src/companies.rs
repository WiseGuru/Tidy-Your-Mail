//! Well-known companies and agencies that scammers pose as, and the domains their
//! real mail comes from.
//!
//! This only ever raises suspicion. Coming from a listed domain earns no trust,
//! because these are the names scams imitate.
//!
//! A domain missing here makes real mail look like a scam, and one the company has
//! let go lets a scam through. So each domain is on the company's own pages or in
//! Sublime Security's open rules (github.com/sublime-security/sublime-rules, MIT),
//! and its DNS records pointed to the company when it was added (2026-12-24).
//! Ones found to be given up are in `ABANDONED`. Senders a company shares with others, such as survey services, are
//! left out as well.

use crate::analyze::normalized;
use crate::phishing::{label, nearly_equal, registered, skeleton, PERSONAL_PROVIDERS};

const MIN_MISREAD: usize = 5;
/// Amazon's site under somebody else's `com.be`, so it can't be told by its registered domain.
const AMAZON_BELGIUM: &str = "amazon.com.be";

struct Company {
    /// Counts wherever it appears in a sender's name.
    names: &'static [&'static str],
    /// Also an everyday word or part of other names, so it counts only alone or
    /// beside words from `HELPERS`.
    common_names: &'static [&'static str],
    /// The same names under a country's ending count as the company's too.
    domains: &'static [&'static str],
}

/// Words that scammers put beside a company's name, and companies do too.
const HELPERS: &[&str] = &[
    "accounts", "account", "administration", "agent", "alerts", "alert", "antivirus", "benefits", "benefit", "billing", "card", "care", "center", "claim", "com", "customer", "delivery", "department",
    "gov", "help", "helpdesk", "id", "inc", "info", "invoice", "login", "mail", "my", "notice", "notifications", "notification", "office", "officer", "official",
    "online", "orders", "order", "package", "parcel", "payments", "payment", "pay", "post", "prize", "protection", "redelivery", "refund", "renewal", "rewards",
    "reward", "safety", "secure", "security", "services", "service", "shipping", "signin", "sign", "in", "statement", "subscription", "support", "team", "tracking",
    "track", "updates", "update", "us", "usa", "verification", "verify", "web",
];

/// Federal agencies write from .gov addresses, or through GovDelivery, the mailing
/// service many of them use.
const AGENCIES: Company = Company {
    names: &[
        "social security administration", "social security office", "social security department", "internal revenue service",
        "centers for medicare", "federal trade commission", "federal bureau of investigation", "department of veterans affairs",
        "department of the treasury", "treasury department", "department of justice", "department of homeland security",
        "customs and border protection", "department of health and human services", "federal reserve", "u s government", "us government",
    ],
    common_names: &["social security", "ssa", "irs", "medicare", "medicaid", "fbi", "ftc", "veterans affairs"],
    domains: &["ssa.gov", "irs.gov", "medicare.gov", "cms.gov", "medicaid.gov", "ftc.gov", "fbi.gov", "va.gov", "govdelivery.com"],
};

const COMPANIES: &[Company] = &[
    AGENCIES,
    Company { names: &["paypal"], common_names: &[], domains: &["paypal.com", "paypalcorp.com", "paypal-brandsfeedback.com", "paypal-creditsurvey.com", "paypal-customerfeedback.com", "paypal-experience.com", "paypal-prepaid.com", "xoom.com"] },
    Company { names: &["venmo"], common_names: &[], domains: &["venmo.com", "venmo-experience.com"] },
    Company { names: &["netflix"], common_names: &[], domains: &["netflix.com", "netflix.net", "netflix.shop", "netflixpreviewclub.com"] },
    Company { names: &["coinbase"], common_names: &[], domains: &["coinbase.com"] },
    Company { names: &["metamask"], common_names: &[], domains: &["metamask.io"] },
    Company { names: &["ledger wallet", "ledger live", "ledger support"], common_names: &[], domains: &["ledger.com"] },
    Company { names: &[], common_names: &["binance"], domains: &["binance.com", "binance.us"] },
    Company { names: &[], common_names: &["robinhood"], domains: &["robinhood.com"] },
    Company { names: &["docusign"], common_names: &[], domains: &["docusign.com", "docusign.net"] },
    Company { names: &["facebook"], common_names: &["meta", "instagram", "whatsapp"], domains: &["facebook.com", "facebookmail.com", "fbworkmail.com", "messenger.com", "meta.com", "metamail.com", "instagram.com", "threads.net", "whatsapp.com", "fb.com"] },
    Company { names: &[], common_names: &["google", "gmail", "youtube"], domains: &["google.com", "withgoogle.com", "youtube.com"] },
    Company { names: &[], common_names: &["linkedin"], domains: &["linkedin.com"] },
    Company { names: &[], common_names: &["dropbox"], domains: &["dropbox.com", "dropboxsign.com"] },
    Company { names: &[], common_names: &["spotify"], domains: &["spotify.com", "byspotify.com", "fromspotify.com"] },
    Company { names: &[], common_names: &["hulu"], domains: &["hulu.com", "hulumail.com"] },
    Company { names: &[], common_names: &["disney", "disney plus"], domains: &["disney.com", "disneyplus.com", "disneyaccount.com", "disneyonline.com", "disneydestinations.com", "disneystore.com", "disneyrewards.com"] },
    Company { names: &["booking com"], common_names: &[], domains: &["booking.com"] },
    Company { names: &["usps", "u s postal service", "united states postal service"], common_names: &[], domains: &["usps.com", "usps.gov"] },
    Company { names: &["fedex"], common_names: &[], domains: &["fedex.com", "fedexfreight.com"] },
    Company { names: &[], common_names: &["ups"], domains: &["ups.com", "upsemail.com"] },
    Company { names: &[], common_names: &["dhl"], domains: &["dhl.com", "dpdhl.com", "dhl-news.com", "dhlecs.com", "dhlecommerce.co.uk", "dhlparcel.co.uk", "deutschepost.de"] },
    Company { names: &["bank of america"], common_names: &[], domains: &["bankofamerica.com", "bofa.com", "bofamerchantservices.com"] },
    Company { names: &["wells fargo"], common_names: &[], domains: &["wellsfargo.com", "wellsfargoadvisors.com", "wellsfargoemail.com", "wellsfargorewards.com", "wfadvisors.com"] },
    Company { names: &["chase bank", "jpmorgan chase"], common_names: &[], domains: &["chase.com", "jpmorganchase.com", "chasetravel.com", "chaseoffers.com", "shopping-chase.com"] },
    Company { names: &[], common_names: &["citi", "citibank", "citi cards"], domains: &["citi.com", "citibank.com", "citibankonline.com", "accountonline.com"] },
    Company { names: &["capital one bank"], common_names: &["capital one"], domains: &["capitalone.com", "capitaloneshopping.com", "capitalonetravel.com", "capitalonebooking.com", "capitalonesoftware.com", "capitalonetradecredit.com"] },
    Company { names: &["american express"], common_names: &["amex"], domains: &["americanexpress.com", "aexp.com", "aexpfeedback.com", "amexnetwork.com", "amexgiftcard.com"] },
    Company { names: &["pnc bank"], common_names: &["pnc"], domains: &["pnc.com", "pncbank.com"] },
    Company { names: &["charles schwab"], common_names: &["schwab"], domains: &["schwab.com", "aboutschwab.com"] },
    Company { names: &[], common_names: &["vanguard"], domains: &["vanguard.com", "vanguardretirement.com", "vanguardretirement-mail.com", "e-vanguard.com", "m-vanguard.com"] },
    Company { names: &["turbotax"], common_names: &["intuit", "quickbooks"], domains: &["intuit.com", "turbotax.com", "quickbooks.com", "quickbooksonline.com"] },
    Company { names: &[], common_names: &["square"], domains: &["square.com", "squareup.com", "block.com"] },
    Company { names: &[], common_names: &["aarp"], domains: &["aarp.org"] },
    Company { names: &[], common_names: &["state farm"], domains: &["statefarm.com", "statefarmbank.com", "statefarmclaims.com", "statefarmfeedback.com", "statefarmservice.com"] },
    Company { names: &["geek squad"], common_names: &["best buy"], domains: &["bestbuy.com", "geeksquad.com"] },
    Company { names: &[], common_names: &["amazon"], domains: &["amazon.com", "amazonpay.com", "amazonmusic.com", "amazonsellerservices.com", "amazon.jobs", "amazon.work"] },
    Company { names: &[], common_names: &["walmart"], domains: &["walmart.com"] },
    Company { names: &[], common_names: &["costco"], domains: &["costco.com"] },
    Company { names: &[], common_names: &["apple", "itunes"], domains: &["apple.com", "itunes.com", "appleid.com"] },
    Company { names: &[], common_names: &["microsoft"], domains: &["microsoft.com", "microsoftonline.com", "microsoftstoreemail.com", "microsoftsupport.com", "microsoftadvertising.com", "microsoftrewards.com", "office.com", "office365.com", "onedrive.com", "sharepointonline.com", "skype.com", "xbox.com"] },
    Company { names: &["norton antivirus", "norton lifelock", "norton 360"], common_names: &["norton", "lifelock"], domains: &["norton.com", "lifelock.com", "nortonlifelock.com"] },
    Company { names: &["mcafee antivirus", "mcafee total protection"], common_names: &["mcafee"], domains: &["mcafee.com", "mcafeemobilesecurity.com"] },
];

/// Still named as a company's own on its pages or in Sublime's rules, but given up
/// by 2026-12-24, so anyone could buy one and pose as the company.
const ABANDONED: &[&str] = &[
    "securenorton.com", // on Norton's list of its senders; parked, and refuses mail
    "dropbox.net",      // parked with a company that sells domains
    "dhltariff.co.uk",  // not registered
    "paypal.co.br",     // doesn't exist
];

/// Sites with a company's own sign-in pages that aren't in its `domains`, because
/// anyone can have a mail address there. By a name of the company. Checked like `domains`,
/// on 2026-12-27.
const PAGES_ONLY: &[(&str, &[&str])] = &[
    ("microsoft", &["live.com", "outlook.com", "hotmail.com", "msn.com", "microsoft365.com", "sharepoint.com"]),
    ("apple", &["icloud.com"]),
    ("google", &["gmail.com", "googlemail.com"]),
    ("facebook", &["threads.com"]),
    ("disney", &["go.com"]),
    // The agencies let people sign in through this company.
    ("irs", &["id.me"]),
];

/// Banks behind the cards of many stores, whose sign-in pages carry the store's name.
const CARD_ISSUERS: &[&str] = &["syf.com", "synchrony.com", "synchronybank.com", "syncbank.com", "comenity.net"];

/// Parts of a listed company's site where anyone can put a page, even one that asks
/// for a password.
const ANYONES_PAGES: &[&str] = &[
    "sites.google.com", "docs.google.com", "drive.google.com", "script.google.com", "forms.office.com", "sway.office.com", "sharepoint.com",
    "customervoice.microsoft.com", "powerappsportals.com",
];

/// What people also call a company, or what it sells. A page may show only this.
const PRODUCTS: &[(&str, &[&str])] = &[
    ("microsoft", &["outlook", "office 365", "office365", "microsoft 365", "onedrive", "one drive", "sharepoint", "microsoft teams", "hotmail", "xbox", "skype"]),
    ("apple", &["icloud", "apple id", "app store"]),
    ("google", &["google drive", "google docs", "google workspace", "google account"]),
    ("amazon", &["amazon prime", "amazon web services", "prime video"]),
    ("chase bank", &["chase"]),
    ("wells fargo", &["wells fargo bank"]),
    ("facebook", &["messenger", "whatsapp web"]),
    ("usps", &["usps com", "united states post office", "us postal service"]),
    ("irs", &["id me"]),
];

/// Names that aren't written with one capital letter for each word.
const SPELLINGS: &[(&str, &str)] = &[
    ("paypal", "PayPal"), ("fedex", "FedEx"), ("docusign", "DocuSign"), ("linkedin", "LinkedIn"), ("metamask", "MetaMask"), ("turbotax", "TurboTax"),
    ("youtube", "YouTube"), ("whatsapp", "WhatsApp"), ("mcafee", "McAfee"), ("lifelock", "LifeLock"), ("quickbooks", "QuickBooks"), ("booking com", "Booking.com"),
    ("jpmorgan chase", "JPMorgan Chase"), ("itunes", "iTunes"), ("disney plus", "Disney+"), ("aarp", "AARP"), ("usps", "USPS"), ("ups", "UPS"), ("dhl", "DHL"),
    ("pnc", "PNC"), ("pnc bank", "PNC Bank"), ("irs", "IRS"), ("ssa", "SSA"), ("fbi", "FBI"), ("ftc", "FTC"), ("u s postal service", "U.S. Postal Service"),
    ("u s government", "U.S. government"), ("us government", "U.S. government"),
];

/// Where companies have pages of their own, and where their apps are.
const SOCIAL: &[&str] = &[
    "facebook.com", "instagram.com", "threads.net", "threads.com", "x.com", "twitter.com", "linkedin.com", "youtube.com", "tiktok.com", "pinterest.com",
    "apps.apple.com", "itunes.apple.com", "play.google.com",
];

/// Whether a host is a social site's own front door. Other names below these can
/// pass a visitor on to any site, as `l.facebook.com` does.
pub(crate) fn is_social(host: &str) -> bool {
    let host = ["www.", "m.", "mobile."].iter().find_map(|start| host.strip_prefix(start)).unwrap_or(host);
    SOCIAL.contains(&host)
}

/// Whether a site is, or is part of, one that a company has given up.
pub(crate) fn is_abandoned(host: &str) -> bool {
    ABANDONED.iter().any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

/// A company's own short links, and the sites they normally lead to.
///
/// They are no reason for trust: some lead to what the company's users put there,
/// and scams have been sent through Google's own notices with `c.gle` links. Ones
/// that open any site at all, such as `lnkd.in` and `t.co`, are ordinary
/// shorteners instead. `apple.news` is left out, since it opens other publishers.
struct ShortLinks {
    hosts: &'static [&'static str],
    sites: &'static [&'static str],
}

const SHORT_LINKS: &[ShortLinks] = &[
    ShortLinks { hosts: &["c.gle", "g.co", "youtu.be"], sites: &["google.com", "youtube.com", "gmail.com"] },
    ShortLinks { hosts: &["aka.ms", "1drv.ms"], sites: &["microsoft.com", "office.com", "onedrive.com", "live.com", "xbox.com"] },
    ShortLinks { hosts: &["amzn.to", "a.co", "amzn.com", "amzn.eu"], sites: &["amazon.com"] },
    ShortLinks {
        hosts: &["fb.me", "m.me", "fb.watch", "ig.me", "wa.me"],
        sites: &["facebook.com", "facebookmail.com", "messenger.com", "instagram.com", "whatsapp.com", "meta.com"],
    },
    ShortLinks { hosts: &["apple.co"], sites: &["apple.com", "itunes.com"] },
];

/// Whether a link through `host`, a company's short link, belongs with one of its
/// sites, given as a registered domain.
pub(crate) fn shortens(host: &str, site: &str) -> bool {
    SHORT_LINKS.iter().any(|s| s.hosts.contains(&host) && s.sites.iter().any(|listed| is_or_national(listed, site)))
}

pub(crate) fn is_short_link(host: &str) -> bool {
    SHORT_LINKS.iter().any(|s| s.hosts.contains(&host))
}

/// Whether a domain is the listed one, or the same name under a country's ending.
fn is_or_national(listed: &str, domain: &str) -> bool {
    // Countries have two-letter endings, as in dhl.de.
    let national = domain.rsplit('.').next().is_some_and(|ending| ending.len() == 2);
    listed == domain || national && label(listed) == label(domain)
}

/// Whether a sender uses the name of a listed company without being it. `host`
/// is the part of the address after the `@`.
pub(crate) fn is_imitated_by(name: &str, host: &str) -> bool {
    let Some(domain) = registered(host) else { return false };
    if is_theirs(host) {
        return false;
    }
    let name = normalized(name);
    // `googlemail.com` is no imitation, but anyone there can use Google's name.
    let personal = PERSONAL_PROVIDERS.contains(&domain);
    COMPANIES.iter().any(|c| c.is_named_in(&name) || !personal && c.is_copied_by(host, label(domain)))
}

/// Whether a site's own name imitates a listed company's.
pub(crate) fn is_imitation(host: &str) -> bool {
    is_imitated_by("", host)
}

/// Who has this host, if it is a listed company or a government. That says who
/// could have sent the mail, and is no reason to trust it.
pub(crate) fn owner(host: &str) -> Option<&'static str> {
    if is_government(host) {
        return Some("a government office");
    }
    let company = COMPANIES.iter().find(|c| registered(host).is_some_and(|d| c.owns(d)))?;
    company.names.iter().chain(company.common_names).next().copied()
}

/// Whether an address belongs to a listed company or to a government.
pub(crate) fn is_theirs(host: &str) -> bool {
    is_amazon_belgium(host) || is_government(host) || registered(host).is_some_and(|domain| COMPANIES.iter().any(|c| c.owns(domain)))
}

fn is_amazon_belgium(host: &str) -> bool {
    host.strip_suffix(AMAZON_BELGIUM).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// A listed company that a page says it belongs to.
#[derive(Clone, Copy)]
pub(crate) struct Named {
    company: &'static Company,
    name: &'static str,
}

/// The listed company that somebody calls `name`. A name that only contains a
/// company's, such as Apple Valley Dental, is another's.
pub(crate) fn named(name: &str) -> Option<Named> {
    let name = normalized(name);
    let found = COMPANIES.iter().find(|c| c.is_named_in(&name)).or_else(|| {
        // The product alone, or with words that belong beside it, as in Microsoft Outlook.
        let is_it = |company: &str, product: &str| {
            let (before, after) = name.split_once(&format!(" {product} "))?;
            before.split_whitespace().chain(after.split_whitespace()).all(|word| word == company || HELPERS.contains(&word)).then_some(())
        };
        let (company, _) = PRODUCTS.iter().find(|(company, products)| products.iter().any(|p| is_it(company, p).is_some()))?;
        COMPANIES.iter().find(|c| c.is_called(company))
    })?;
    let own = found.names.iter().chain(found.common_names);
    let used = own.clone().find(|n| name.contains(&format!(" {n} "))).or_else(|| own.clone().next())?;
    Some(Named { company: found, name: used })
}

/// The listed company whose name a site's own name imitates.
pub(crate) fn imitated(host: &str) -> Option<Named> {
    let domain = registered(host).filter(|_| !is_theirs(host))?;
    let company = COMPANIES.iter().find(|c| c.is_copied_by(host, label(domain)))?;
    Some(Named { company, name: company.names.iter().chain(company.common_names).next()? })
}

impl Named {
    /// In the app's own spelling, whatever the page wrote.
    pub fn title(self) -> String {
        let spelled = SPELLINGS.iter().find(|(name, _)| *name == self.name).map(|(_, spelled)| spelled.to_string());
        let small = ["of", "the", "and", "for"];
        spelled.unwrap_or_else(|| {
            let words = self.name.split(' ').map(|w| if small.contains(&w) { w.to_string() } else { w[..1].to_uppercase() + &w[1..] });
            words.collect::<Vec<_>>().join(" ")
        })
    }

    /// Whether the site is the company's, whoever decides what is on it.
    pub fn has_site(self, host: &str) -> bool {
        self.company.has_page(host)
    }

    /// Whether the company decides what is on this site.
    pub fn owns_page(self, host: &str) -> bool {
        !anyone_can_publish(host) && self.company.has_page(host)
    }
}

/// Whether some listed company or a government decides what is on this site.
pub(crate) fn is_a_companys_page(host: &str) -> bool {
    !anyone_can_publish(host) && (is_theirs(host) || registered(host).is_some_and(|d| CARD_ISSUERS.contains(&d)) || COMPANIES.iter().any(|c| c.has_page(host)))
}

pub(crate) fn anyone_can_publish(host: &str) -> bool {
    ANYONES_PAGES.iter().any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

/// Only governments can register these names, such as `ssa.gov` and `x.gov.uk`.
fn is_government(host: &str) -> bool {
    psl::suffix_str(host).is_some_and(|ending| ending == "gov" || ending == "mil" || ending.starts_with("gov."))
}

impl Company {
    fn is_called(&self, name: &str) -> bool {
        self.names.iter().chain(self.common_names).any(|n| *n == name)
    }

    fn has_page(&self, host: &str) -> bool {
        let Some(domain) = registered(host) else { return false };
        // Every agency's page is under one of the endings only governments have.
        let agency = is_government(host) && self.is_called("irs");
        let amazon_belgium = self.is_called("amazon") && is_amazon_belgium(host);
        agency || amazon_belgium || self.owns(domain) || PAGES_ONLY.iter().any(|(name, sites)| self.is_called(name) && sites.contains(&domain))
    }

    fn owns(&self, domain: &str) -> bool {
        self.domains.iter().any(|d| is_or_national(d, domain))
    }

    fn is_named_in(&self, normalized: &str) -> bool {
        self.names.iter().any(|n| normalized.contains(&format!(" {n} ")))
            || self.common_names.iter().any(|n| {
                normalized.split_once(&format!(" {n} ")).is_some_and(|(before, after)| {
                    before.split_whitespace().chain(after.split_whitespace()).all(|word| HELPERS.contains(&word))
                })
            })
    }

    /// `paypa1.example`, `paypal-support.example` or `paypal.com.example.net`.
    fn is_copied_by(&self, host: &str, label_used: &str) -> bool {
        // Real companies have names close to "norton" and the like.
        let distinctive = |d: &&&str| self.names.contains(&label(d));
        let letters = label_used.replace(|c: char| !c.is_ascii_alphabetic(), "");
        self.domains.iter().filter(distinctive).any(|d| nearly_equal(label_used, label(d)))
            || self.domains.iter().any(|d| reads_the_same(label_used, label(d)))
            || self.domains.iter().any(|d| format!(".{host}").contains(&format!(".{d}.")))
            || self.names.iter().chain(self.common_names).any(|n| {
                letters.split_once(&n.replace(' ', "")).is_some_and(|(before, after)| {
                    // Alone, a common name may be anyone's: many groups share the letters SSA.
                    let alone = before.is_empty() && after.is_empty() && self.common_names.contains(n);
                    !alone && made_of_helpers(before) && made_of_helpers(after)
                })
            })
    }
}

/// Whether a name was made to be misread as another, as `capital0ne` is. A hyphen
/// alone doesn't count, and short names are alike by chance.
fn reads_the_same(label_used: &str, real: &str) -> bool {
    let joined = |l: &str| l.replace('-', "");
    real.len() >= MIN_MISREAD && joined(label_used) != joined(real) && skeleton(label_used) == skeleton(real)
}

fn made_of_helpers(letters: &str) -> bool {
    letters.is_empty() || HELPERS.iter().any(|h| letters.strip_prefix(h).is_some_and(made_of_helpers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_company_name_on_a_strange_address_is_noticed() {
        for (name, host) in [
            ("PayPal", "mail.example"), ("Your PayPal receipt", "gmail.com"), ("U.S. Postal Service", "parcel.example"),
            ("Apple Support", "help.example"), ("Amazon.com", "deals.example"), ("IRS Refund Department", "refunds.example"),
            ("", "paypa1.com"), ("", "usps-redelivery.example"), ("", "mail.paypal-secure.example"), ("", "apple-id-verify.example"),
            ("", "paypal.com.signin.example"), ("Social Security Administration", "gmail.com"),
            ("Social Security Benefits", "alerts.example"), ("SSA", "notices.example"), ("", "ssa-gov.example"),
            ("", "ssa.gov.statement.example"), ("Medicare Card Department", "health.example"), ("US Government", "grants.example"), ("Netflix", "netflix.top"),
            ("McAfee Renewal", "gmail.com"), ("Citi Alerts", "notices.example"), ("Capital One", "secure.example"), ("Google Support", "help.example"),
            ("", "capital0ne.example"), ("", "wa1mart.example"), ("Google Support", "googlemail.com"), ("Norton Subscription", "securenorton.com"),
        ] {
            assert!(is_imitated_by(name, host), "{name} {host}");
        }
    }

    #[test]
    fn real_companies_and_unrelated_names_are_not() {
        for (name, host) in [
            ("PayPal", "mail.paypal.com"), ("DHL", "dhl.de"), ("Amazon", "amazon.co.uk"), ("IRS", "service.govdelivery.com"),
            ("Medicare", "subscriptions.medicare.gov"), ("Instagram", "facebookmail.com"), ("Social Security", "cms.gov"),
            ("Social Security Administration", "subscriptions.ssa.gov"), ("Department of Veterans Affairs", "messages.va.gov"),
            ("Social Security Disability Lawyers", "lawfirm.example"), ("", "ssa.example"), ("", "social.example"),
            // Names that only contain a common word.
            ("Apple Valley Dental", "applevalley.example"), ("Chase Miller", "gmail.com"), ("Norton Simon Museum", "nortonsimon.example"),
            ("Amazon River Tours", "rivertours.example"), ("Medicare Plans by Cedar Health", "cedarhealth.example"),
            // Addresses that only look related.
            ("", "groups.com.example"), ("", "morton.example"), ("", "backups.example"), ("", "applepie.example"), ("Ann", "gmail.com"),
            ("John McAfee", "gmail.com"), ("Citizens Bank", "citizensbank.example"), ("City Bank", "citybank.example"), ("Capital One Arena", "arena.example"),
            ("The Ledger", "news.example"), ("State Farm Classic", "tickets.example"), ("Disney Planning by Ann", "trips.example"), ("", "wal-mart.com"),
            ("Citi Cards", "info6.citi.com"), ("PayPal", "paypal-experience.com"), ("Walmart", "walmart.ca"),
            // Apple's relay for hidden addresses passes on anyone's mail, so nothing can be told from it.
            ("PayPal", "privaterelay.appleid.com"), ("Amazon", "mail.amazon.com.be"), ("Pat", "googlemail.com"),
        ] {
            assert!(!is_imitated_by(name, host), "{name} {host}");
        }
    }

    #[test]
    fn what_a_page_calls_itself_leads_to_a_listed_company() {
        for (name, title) in [
            ("Google", "Google"), ("Gmail", "Gmail"), ("Microsoft Outlook", "Microsoft"), ("Outlook", "Microsoft"), ("Office 365", "Microsoft"), ("iCloud", "Apple"),
            ("Apple ID", "Apple"), ("PayPal", "PayPal"), ("Chase", "Chase Bank"), ("Bank of America", "Bank of America"), ("U.S. Postal Service", "U.S. Postal Service"),
            ("Instagram", "Instagram"), ("Social Security Administration", "Social Security Administration"), ("DHL Express", ""), ("Apple Valley Dental", ""), ("Nora's shop", ""), ("", ""),
        ] {
            assert_eq!(named(name).map(Named::title).unwrap_or_default(), title, "{name}");
        }
        for c in COMPANIES {
            for n in c.names.iter().chain(c.common_names) {
                assert!(named(n).is_some_and(|found| found.company.is_called(n)), "{n}");
            }
        }
        for (name, _) in PAGES_ONLY.iter().chain(PRODUCTS) {
            assert!(COMPANIES.iter().any(|c| c.is_called(name)), "{name}");
        }
    }

    #[test]
    fn a_companys_pages_are_told_from_those_anyone_can_make() {
        for (name, host) in [
            ("Google", "accounts.google.com"), ("Microsoft", "login.live.com"), ("Microsoft", "login.microsoftonline.com"), ("Outlook", "outlook.live.com"),
            ("Apple", "www.icloud.com"), ("Amazon", "www.amazon.de"), ("Amazon", "www.amazon.com.be"), ("IRS", "sa.www4.irs.gov"), ("Social Security", "secure.login.gov"), ("IRS", "api.id.me"),
        ] {
            assert!(named(name).unwrap().owns_page(host) && is_a_companys_page(host), "{name} {host}");
        }
        for (name, host) in [
            ("Google", "docs.google.com"), ("Google", "sites.google.com"), ("Microsoft", "acme.sharepoint.com"), ("Microsoft", "forms.office.com"), ("Google", "google.com.evil.example"),
            ("Microsoft", "live.example"), ("PayPal", "accounts.google.com"), ("Google", "irs.gov"), ("Amazon", "shop.com.be"),
        ] {
            assert!(!named(name).unwrap().owns_page(host), "{name} {host}");
        }
        assert!(!is_a_companys_page("docs.google.com") && !is_a_companys_page("shop.example"));
        assert_eq!(imitated("paypal-secure.example").map(Named::title).as_deref(), Some("PayPal"));
        assert!(imitated("www.paypal.com").is_none() && imitated("shop.example").is_none());
    }

    #[test]
    fn an_abandoned_domain_is_nobodys() {
        for host in ["securenorton.com", "mail.dropbox.net", "paypal.co.br"] {
            assert!(is_abandoned(host) && !is_theirs(host), "{host}");
        }
        assert!(ABANDONED.iter().all(|d| COMPANIES.iter().all(|c| !c.domains.contains(d))));
        assert!(!is_abandoned("notdropbox.net") && !is_abandoned("dropbox.com"));
    }

    #[test]
    fn short_links_belong_only_with_their_own_companys_sites() {
        for (host, site) in [("c.gle", "google.com"), ("aka.ms", "microsoft.com"), ("amzn.to", "amazon.co.uk"), ("fb.me", "facebook.com"), ("apple.co", "apple.com")] {
            assert!(shortens(host, site) && is_short_link(host), "{host} {site}");
        }
        for (host, site) in [("aka.ms", "google.com"), ("amzn.to", "amazon-refund.example"), ("lnkd.in", "linkedin.com"), ("microsoft.com", "microsoft.com")] {
            assert!(!shortens(host, site), "{host} {site}");
        }
    }
}
