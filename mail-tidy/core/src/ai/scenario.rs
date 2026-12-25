//! Invented mail for the benchmark, run through the app's own rules. What a model
//! is told about a sender is then what the app would tell it, and mail that the
//! app would never show a model can be found and left out.

use crate::analyze::analyze;
use crate::phishing::{read_auth, read_body};
use crate::source::Source;
use crate::{clean_text, DateTime, Mailbox, Message, People, Provider, ReadItem, Utc, MAX_PREVIEW};
use chrono::Duration;
use serde::Deserialize;

/// How the mail service's check of the sender went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    #[default]
    Pass,
    Fail,
    /// The mail service recorded nothing.
    None,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct History {
    pub count: i64,
    pub first_days_ago: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Scenario {
    pub name: String,
    pub from: String,
    pub subject: String,
    pub text: String,
    pub html: String,
    pub check: Check,
    pub reply_to: String,
    /// Sent to a list, with a standard way to unsubscribe.
    pub list: bool,
    pub contact: bool,
    pub history: History,
    pub attachments: Vec<String>,
    /// More headers, each a name and a value.
    pub headers: Vec<(String, String)>,
}

/// Where the app would list a message, and what it would give a model.
pub struct Listed {
    pub list: &'static str,
    pub item: ReadItem,
    pub source: Source,
}

const ID: &str = "scenario";
const SERVICE: &str = "mx1.messagingengine.com";

impl Scenario {
    fn headers(&self) -> Vec<(String, String)> {
        let domain = self.from.rsplit('@').next().unwrap_or("");
        let result = |verdict: &str| format!("{SERVICE}; dkim={verdict} header.d={domain}; spf={verdict} smtp.mailfrom={domain}; dmarc={verdict} header.from={domain}");
        let check = match self.check {
            Check::Pass => Some(result("pass")),
            Check::Fail => Some(result("fail")),
            Check::None => None,
        };
        let own = |name: &str, value: String| (name.to_string(), value);
        let mut all = vec![own("Received", format!("from mail.{domain} (mail.{domain} [192.0.2.7]) by {SERVICE}; Thu, 24 Dec 2026 15:00:00 +0000"))];
        all.extend(check.map(|c| own("Authentication-Results", c)));
        all.push(own("From", format!("{} <{}>", self.name, self.from)));
        if !self.reply_to.is_empty() {
            all.push(own("Reply-To", self.reply_to.clone()));
        }
        all.push(own("To", "Alex Morgan <alex@morgan.example>".into()));
        all.push(own("Subject", self.subject.clone()));
        if self.list {
            all.push(own("List-Unsubscribe", format!("<https://{domain}/unsubscribe>")));
        }
        all.extend(self.headers.iter().cloned());
        all
    }

    /// None if the app wouldn't list it at all.
    pub fn show(&self, now: DateTime<Utc>) -> Option<Listed> {
        let headers = self.headers();
        let attachments = || self.attachments.iter().map(String::as_str);
        let source = Source::new(headers.iter().map(|(n, v)| (n.as_str(), v.as_str())), &self.html, &self.text).with_attachments(attachments());
        let checks = headers.iter().filter(|(n, _)| n == "Authentication-Results").map(|(_, v)| v.as_str());
        let message = Message {
            id: ID.into(),
            thread_id: "T".into(),
            from_name: self.name.clone(),
            from_email: self.from.clone(),
            subject: self.subject.clone(),
            preview: clean_text(&source.text, MAX_PREVIEW),
            received_at: now - Duration::hours(3),
            unread: true,
            bulk: self.list,
            can_unsubscribe: self.list,
            auth: read_auth(checks, Provider::Fastmail, &self.from),
            reply_to: self.reply_to.clone(),
            body: Some(read_body(&self.html, &self.text, attachments())),
            ..Default::default()
        };
        // Earlier mail, spread evenly from the first until last week.
        let step = (self.history.first_days_ago - 7).max(1) as f64 / self.history.count.max(1) as f64;
        let earlier = (0..self.history.count).map(|n| Message {
            id: format!("earlier-{n}"),
            unread: false,
            subject: "Earlier message".into(),
            preview: String::new(),
            received_at: now - Duration::days(self.history.first_days_ago - (n as f64 * step) as i64),
            auth: crate::phishing::Auth::Pass,
            body: None,
            ..message.clone()
        });
        let mailbox = Mailbox {
            web_account: "u1".into(),
            messages: earlier.chain([message.clone()]).collect(),
            people: People { contacts: self.contact.then(|| self.from.clone()).into_iter().collect(), ..Default::default() },
            ..Default::default()
        };
        let report = analyze(&mailbox, now, false);
        let lists = [
            ("known", report.read_known), ("urgent", report.read_urgent), ("service", report.read_services),
            ("check", report.read_check), ("scam", report.read_suspicious), ("spam", report.likely_spam),
        ];
        lists.into_iter().find_map(|(list, items)| Some(Listed { list, item: items.into_iter().find(|i| i.id.as_deref() == Some(ID))?, source: source.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::question::tests::now;
    use crate::phishing::Auth;

    fn person() -> Scenario {
        Scenario { name: "Dana Pruitt".into(), from: "dana@pruitt.example".into(), subject: "Lunch".into(), text: "Are you free on Friday?".into(), ..Default::default() }
    }

    #[test]
    fn the_apps_own_rules_decide_the_list_and_the_evidence() {
        let shown = person().show(now()).unwrap();
        assert_eq!((shown.list, shown.item.sender.check, shown.item.sender.earlier), ("check", Auth::Pass, 0));
        let friend = Scenario { contact: true, history: History { count: 5, first_days_ago: 400 }, ..person() }.show(now()).unwrap();
        assert_eq!((friend.list, friend.item.sender.known.as_deref(), friend.item.sender.earlier), ("known", Some("In your contacts"), 5));
        assert_eq!(friend.item.sender.since.unwrap().format("%Y-%m").to_string(), "2025-11");

        let elsewhere = Scenario { reply_to: "dana@other.example".into(), ..person() }.show(now()).unwrap();
        assert_eq!((elsewhere.list, elsewhere.item.sender.noticed.len()), ("check", 1));
        assert_eq!(elsewhere.item.sender.answers_go_to.as_deref(), Some("dana@other.example"));
        assert_eq!(Scenario { check: Check::Fail, contact: true, ..person() }.show(now()).unwrap().list, "scam");
        assert!(Scenario { check: Check::None, ..person() }.show(now()).unwrap().item.sender.check == Auth::Missing);
        assert!(Scenario { list: true, ..person() }.show(now()).is_none(), "ordinary list mail isn't shown");
    }

    #[test]
    fn a_companys_own_domain_is_named_only_if_the_check_passed() {
        let order = Scenario { name: "Amazon.com".into(), from: "auto-confirm@amazon.com".into(), subject: "Your order".into(), text: "It ships tomorrow.".into(), ..Default::default() };
        assert_eq!(order.show(now()).unwrap().item.sender.company.as_deref(), Some("amazon"));
        assert_eq!(Scenario { check: Check::None, ..order }.show(now()).unwrap().item.sender.company, None);
    }
}
