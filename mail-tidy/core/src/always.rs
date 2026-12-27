//! Mail the person asked to always see under "Worth reading": the USPS daily digest,
//! anything medical, and what matches a rule of theirs in `custom_rules`.
//!
//! This decides only which page lists a message, and that it isn't suggested for
//! deletion. Scams copy such mail, USPS most of all, so it lowers no suspicion:
//! `analyze::Sorter` still looks for scams first, and a message from someone the app
//! doesn't know keeps its "Not sure".

use crate::analyze::normalized;
use crate::custom_rules::{CustomRule, Match, RuleList};
use crate::phishing::{registered, Auth};
use crate::Message;
use std::collections::BTreeSet;

pub(crate) struct Always {
    pub reason: String,
    /// The address is confirmed and belongs to the organization itself.
    pub from_them: bool,
    /// The name of the person's own rule, if that is why.
    pub rule: Option<String>,
}

const USPS_DOMAINS: &[&str] = &["usps.com", "usps.gov"];
const USPS_DIGEST: &[&str] = &["daily digest", "informed delivery"];

const MEDICAL: &[&str] = &[
    "medical", "medicare", "medicaid", "medication", "medications", "prescription", "prescriptions", "pharmacy", "pharmacist", "refill",
    "test results", "lab results", "lab test", "blood test", "blood work", "biopsy", "x ray", "mri", "ct scan", "mammogram", "colonoscopy", "radiology",
    "doctor", "doctors", "physician", "nurse", "surgeon", "surgery", "cardiologist", "cardiology", "dermatologist", "dermatology", "ophthalmologist",
    "optometrist", "dental", "dentist", "clinic", "hospital", "urgent care", "telehealth", "physical therapy", "vaccine", "vaccination", "immunization",
    "diagnosis", "mychart", "patients", "patient portal", "patient statement", "patient account", "new patient", "explanation of benefits",
    "health insurance", "health plan", "health record", "health records",
];
/// Also a haircut, and in advertising a sales pitch, so list mail needs more.
const VISIT: &[&str] = &["appointment", "appointments"];

/// In a sender's name or address.
const CARE: &[&str] = &[
    "medical", "medicine", "hospital", "clinic", "dental", "dentistry", "dentist", "orthodontics", "physicians", "mychart", "dermatology", "cardiology",
    "radiology", "oncology", "pediatrics", "orthopedics", "optometry",
];
/// Shops and magazines have these names too.
const MAYBE_CARE: &[&str] = &["health", "healthcare", "pharmacy"];

/// Offers of cures use the same words as real medical mail.
const CURES: &[&str] = &["miracle", "miracle cure", "doctors hate", "one weird trick", "lose weight fast", "melt fat", "burn fat", "you have been selected"];

/// What of a message rules look at, as `normalized` writes it.
struct Texts {
    name: String,
    subject: String,
    preview: String,
}

impl Texts {
    fn of(m: &Message) -> Self {
        Texts { name: normalized(&m.from_name), subject: normalized(&m.subject), preview: normalized(&m.preview) }
    }

    /// Advertising mentions things in passing, so for list mail only the subject and the sender count.
    fn first_lines(&self, m: &Message) -> &str {
        if m.auth == Auth::Pass && !m.bulk {
            &self.preview
        } else {
            ""
        }
    }
}

fn matching<'a>(m: &Message, texts: &Texts, rules: &'a BTreeSet<CustomRule>, list: RuleList, counts: impl Fn(Match) -> bool) -> Option<(&'a CustomRule, Match)> {
    let looked_at = [texts.name.as_str(), texts.subject.as_str(), texts.first_lines(m)];
    rules.iter().filter(|r| r.list == list).find_map(|r| Some((r, r.matches(m, &looked_at).filter(|how| counts(*how))?)))
}

pub(crate) fn matches_rule(name: &str) -> String {
    format!("Matches your rule \"{name}\"")
}

/// The rule that lists this message under Ads. Whether it may is for the caller to check:
/// `why` counts for more, and so does everything that shows the mail matters. A theme says
/// what the sender's mail is mostly about, so it is no reason to hide a message that
/// `may_matter` by what it says itself.
pub(crate) fn ads_rule<'a>(m: &Message, rules: &'a BTreeSet<CustomRule>, may_matter: bool) -> Option<&'a CustomRule> {
    if m.auth == Auth::Fail || !rules.iter().any(|r| r.list == RuleList::Ads) {
        return None;
    }
    matching(m, &Texts::of(m), rules, RuleList::Ads, |how| how != Match::Theme || !may_matter).map(|(rule, _)| rule)
}

/// Why she always wants to see a message, or None if nothing says so.
pub(crate) fn why(m: &Message, rules: &BTreeSet<CustomRule>) -> Option<Always> {
    if m.auth == Auth::Fail {
        return None;
    }
    let confirmed = m.auth == Auth::Pass;
    let texts = Texts::of(m);
    let Texts { name, subject, preview } = &texts;
    let domain = m.from_email.rsplit_once('@').and_then(|(_, host)| registered(host)).unwrap_or("");
    let has = |text: &str, phrases: &[&str]| phrases.iter().any(|p| text.contains(&format!(" {p} ")));

    if confirmed && USPS_DOMAINS.contains(&domain) && (m.from_email.contains("informeddelivery") || has(subject, USPS_DIGEST)) {
        return Some(Always { reason: "The USPS daily digest, which you always want to see".into(), from_them: true, rule: None });
    }

    let first_lines = texts.first_lines(m);
    if let Some((rule, how)) = matching(m, &texts, rules, RuleList::Read, |_| true) {
        return Some(Always { reason: matches_rule(&rule.name), from_them: how == Match::Website, rule: Some(rule.name.clone()) });
    }

    let sender = format!("{name}{}", normalized(&m.from_email));
    let is_doctor = name.starts_with(" dr ") || name.ends_with(" md ") || name.ends_with(" dds ");
    let personal_signs = || is_doctor || has(&sender, MAYBE_CARE) || has(subject, VISIT) || has(first_lines, VISIT) || has(first_lines, MEDICAL);
    let medical = has(subject, MEDICAL) || has(&sender, CARE) || !m.bulk && personal_signs();
    let cure = has(subject, CURES) || has(preview, CURES);
    (medical && !cure).then_some(Always { reason: "May be medical, which you always want to see".into(), from_them: false, rule: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom_rules::Rules;

    /// With the rule that the app comes with.
    fn why(m: &Message) -> Option<Always> {
        super::why(m, &Rules::default().0)
    }
    fn mail(name: &str, email: &str, subject: &str) -> Message {
        Message { from_name: name.into(), from_email: email.into(), subject: subject.into(), auth: Auth::Pass, bulk: true, ..Default::default() }
    }
    fn is_wanted(m: &Message) -> bool {
        why(m).is_some()
    }

    #[test]
    fn only_the_postal_service_sends_the_usps_digest() {
        let digest = mail("USPS Informed Delivery", "digest@email.informeddelivery.usps.com", "Your Daily Digest for Sat, 12/26 is ready to view");
        assert!(why(&digest).unwrap().from_them);
        assert!(is_wanted(&Message { from_email: "news@usps.com".into(), ..digest.clone() }));
        assert!(!is_wanted(&mail("USPS", "news@usps.com", "New holiday stamps")), "other mail from USPS");
        for email in ["digest@usps-informeddelivery.example", "digest@informeddelivery.usps.com.track.example"] {
            assert!(!is_wanted(&Message { from_email: email.into(), ..digest.clone() }), "{email}");
        }
        for auth in [Auth::Fail, Auth::Missing, Auth::Untrusted, Auth::Unclear] {
            assert!(!is_wanted(&Message { auth, ..digest.clone() }), "{auth:?}");
        }
    }

    #[test]
    fn a_rule_tells_the_porsche_club_by_its_address_or_name() {
        let club = why(&mail("PCA", "news@pca.org", "This month")).unwrap();
        assert!(club.from_them && club.rule.as_deref() == Some("Porsche Club") && club.reason.contains("Porsche Club"));
        assert!(super::why(&mail("PCA", "news@pca.org", "This month"), &BTreeSet::new()).is_none(), "without the rule");
        let region = why(&mail("Lakeside Region, Porsche Club of America", "news@lakeside.example", "Autocross on Sunday")).unwrap();
        assert!(!region.from_them, "anyone can write that name");
        assert!(is_wanted(&mail("Ann", "ann@stranger.example", "Porsche Club dinner")));
        assert!(!is_wanted(&mail("Porsche Lakeside", "news@dealer.example", "Lease a new Porsche")), "a dealer");
        assert!(!is_wanted(&Message { auth: Auth::Fail, ..mail("PCA", "news@pca.org", "This month") }));
    }

    #[test]
    fn medical_mail_is_told_by_its_subject_or_sender() {
        for m in [
            mail("Portal", "no-reply@portal.example", "You have new test results"),
            mail("Larkspur Dental", "frontdesk@larkspur.example", "See you Tuesday"),
            mail("Updates", "no-reply@mychart.example", "New message"),
            Message { bulk: false, ..mail("Dr. Ann Lee", "ann@lee.example", "Tuesday") },
            Message { bulk: false, ..mail("Scheduling", "no-reply@visits.example", "Your appointment on Tuesday") },
            Message { bulk: false, preview: "Your prescription is ready".into(), ..mail("Store", "no-reply@store.example", "Ready for pickup") },
        ] {
            assert!(is_wanted(&m), "{} / {}", m.from_name, m.subject);
        }
    }

    #[test]
    fn advertising_with_medical_words_is_not_medical() {
        for m in [
            mail("Dr. Boots", "news@boots.example", "Extra 20% off"),
            mail("Glow Health", "news@glow.example", "Vitamins on sale"),
            mail("Salon", "news@salon.example", "Book your appointment today"),
            mail("Offers", "news@offers.example", "Doctors hate this trick"),
            Message { preview: "Ask your doctor".into(), ..mail("Tea Shop", "news@tea.example", "New blends") },
        ] {
            assert!(!is_wanted(&m), "{} / {}", m.from_name, m.subject);
        }
    }
}
