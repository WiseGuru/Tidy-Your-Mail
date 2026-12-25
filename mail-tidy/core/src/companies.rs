//! Well-known companies and agencies that scammers pose as, and the domains their
//! real mail comes from.
//!
//! This only ever raises suspicion. Coming from a listed domain earns no trust,
//! because these are the names scams imitate.
//!
//! A domain missing here makes real mail look like a scam. So a company is listed
//! only when its own pages, or several independent ones, say where its mail comes
//! from. Google, Walmart, McAfee, Citi and Capital One were left out because no
//! such list was found.

use crate::analyze::normalized;
use crate::phishing::{label, nearly_equal, registered};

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
    "accounts", "account", "administration", "agent", "alerts", "alert", "benefits", "benefit", "billing", "card", "care", "center", "claim", "com", "customer", "delivery", "department",
    "gov", "help", "helpdesk", "id", "inc", "info", "invoice", "login", "mail", "my", "notice", "notifications", "notification", "office", "officer", "official",
    "online", "orders", "order", "package", "parcel", "payments", "payment", "pay", "post", "prize", "redelivery", "refund", "rewards",
    "reward", "safety", "secure", "security", "services", "service", "shipping", "signin", "sign", "in", "statement", "support", "team", "tracking",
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
    Company { names: &["paypal"], common_names: &[], domains: &["paypal.com"] },
    Company { names: &["venmo"], common_names: &[], domains: &["venmo.com"] },
    Company { names: &["netflix"], common_names: &[], domains: &["netflix.com", "netflixpreviewclub.com"] },
    Company { names: &["coinbase"], common_names: &[], domains: &["coinbase.com"] },
    Company { names: &["docusign"], common_names: &[], domains: &["docusign.com", "docusign.net"] },
    Company { names: &["facebook"], common_names: &["meta", "instagram"], domains: &["facebook.com", "facebookmail.com", "meta.com", "metamail.com", "instagram.com", "fb.com"] },
    Company { names: &["usps", "u s postal service", "united states postal service"], common_names: &[], domains: &["usps.com", "usps.gov"] },
    Company { names: &["fedex"], common_names: &[], domains: &["fedex.com"] },
    Company { names: &["bank of america"], common_names: &[], domains: &["bankofamerica.com", "bofa.com"] },
    Company { names: &["wells fargo"], common_names: &[], domains: &["wellsfargo.com"] },
    Company { names: &["american express"], common_names: &["amex"], domains: &["americanexpress.com", "aexp.com"] },
    Company { names: &["chase bank", "jpmorgan chase"], common_names: &[], domains: &["chase.com"] },
    Company { names: &["geek squad"], common_names: &["best buy"], domains: &["bestbuy.com", "geeksquad.com"] },
    Company { names: &[], common_names: &["amazon"], domains: &["amazon.com"] },
    Company { names: &[], common_names: &["apple", "itunes"], domains: &["apple.com", "itunes.com"] },
    Company { names: &[], common_names: &["microsoft"], domains: &["microsoft.com", "microsoftsupport.com", "onedrive.com"] },
    Company { names: &[], common_names: &["norton", "lifelock"], domains: &["norton.com", "securenorton.com", "lifelock.com", "nortonlifelock.com"] },
    Company { names: &[], common_names: &["ups"], domains: &["ups.com", "upsemail.com"] },
    Company { names: &[], common_names: &["dhl"], domains: &["dhl.com", "dpdhl.com", "dhl-news.com"] },
    Company { names: &[], common_names: &["costco"], domains: &["costco.com"] },
];

/// Whether a sender uses the name of a listed company without being it. `host`
/// is the part of the address after the `@`.
pub(crate) fn is_imitated_by(name: &str, host: &str) -> bool {
    let Some(domain) = registered(host) else { return false };
    if is_theirs(host) {
        return false;
    }
    let name = normalized(name);
    COMPANIES.iter().any(|c| c.is_named_in(&name) || c.is_copied_by(host, label(domain)))
}

/// Whether an address belongs to a listed company or to a government.
pub(crate) fn is_theirs(host: &str) -> bool {
    is_government(host) || registered(host).is_some_and(|domain| COMPANIES.iter().any(|c| c.owns(domain)))
}

/// Only governments can register these names, such as `ssa.gov` and `x.gov.uk`.
fn is_government(host: &str) -> bool {
    psl::suffix_str(host).is_some_and(|ending| ending == "gov" || ending == "mil" || ending.starts_with("gov."))
}

impl Company {
    fn owns(&self, domain: &str) -> bool {
        // Countries have two-letter endings, as in dhl.de.
        let national = domain.rsplit('.').next().is_some_and(|ending| ending.len() == 2);
        self.domains.iter().any(|d| *d == domain || national && label(d) == label(domain))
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
        ] {
            assert!(!is_imitated_by(name, host), "{name} {host}");
        }
    }
}
