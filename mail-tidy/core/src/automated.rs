//! Tells mail sent by a machine to many people from mail that may be personal.
//!
//! Many advertisers leave out the headers that mark list mail. Gmail's own
//! categories would catch some of them, but the owner doesn't want to depend on
//! Google's sorting, so these are the app's own signs, the same for every
//! service. This is a guess: the phishing rules use `Message::bulk` instead.

use crate::phishing::{domain_of, registered, PERSONAL_PROVIDERS};
use crate::*;

/// One sign alone is common in personal mail: people write often, and a small
/// business may answer from info@.
const ENOUGH_SIGNS: usize = 2;
const OFTEN: usize = 3;

const ROLES: &[&str] = &[
    "news", "newsletter", "newsletters", "info", "marketing", "offer", "offers", "deals", "promo", "promos", "promotion",
    "promotions", "notification", "notifications", "notify", "alert", "alerts", "update", "updates", "hello", "team",
    "mailer", "email", "mail", "store", "shop", "sales", "rewards", "digest",
];
/// More roles that only organizations use. Kept apart from `ROLES`, because those
/// also decide what may be suggested for deletion.
const OFFICE_ROLES: &[&str] = &[
    "account", "accounts", "appointments", "billing", "bookings", "customercare", "customerservice", "feedback", "frontdesk", "help",
    "helpdesk", "invoice", "invoices", "notice", "notices", "office", "order", "orders", "payment", "payments", "receipt", "receipts",
    "reception", "reservations", "returns", "security", "service", "services", "shipping", "statement", "statements", "support", "tracking",
];
/// Roles that people also use at a domain of their own.
const PERSONAL_ROLES: &[&str] = &["mail", "email", "hello"];
const NEWSLETTER_ROLES: &[&str] = &["news", "newsletter", "newsletters", "digest", "daily", "weekly", "marketing", "editor", "editors", "hello"];
/// Looked for anywhere in the address, ignoring punctuation.
const MACHINE_NAMES: &[&str] = &["noreply", "donotreply", "autoreply", "automated"];
/// First part of the host names that mailing services send from.
const MAILING_HOSTS: &[&str] = &[
    "e", "em", "email", "mail", "mailer", "news", "newsletter", "info", "marketing", "m", "t", "click", "go", "send", "sg",
    "mg", "mktg", "promo", "offers", "reply", "updates", "notification", "notifications",
];

#[derive(Default)]
struct Sent {
    all: usize,
    marked: usize,
}

pub(crate) struct Senders<'a> {
    by_address: HashMap<&'a str, Sent>,
    /// Domains that send marked list mail from any address.
    list_domains: HashSet<&'a str>,
}

impl<'a> Senders<'a> {
    pub fn new(messages: &[&'a Message]) -> Self {
        let mut senders = Senders { by_address: HashMap::new(), list_domains: HashSet::new() };
        for m in messages {
            let sent = senders.by_address.entry(&m.from_email).or_default();
            sent.all += 1;
            sent.marked += m.bulk as usize;
            if m.bulk {
                senders.list_domains.extend(domain_of(&m.from_email));
            }
        }
        senders
    }

    pub fn automated(&self, m: &Message) -> bool {
        if m.bulk {
            return true;
        }
        let Some((user, host)) = m.from_email.rsplit_once('@') else { return false };
        let Some(domain) = registered(host) else { return false };
        if PERSONAL_PROVIDERS.contains(&domain) {
            return false;
        }
        let sent = self.by_address.get(m.from_email.as_str());
        // From an address that usually marks its list mail, an unmarked message
        // is more likely a receipt or an answer.
        if sent.is_some_and(|s| s.marked * 2 > s.all) {
            return false;
        }
        let signs = [
            sent.is_some_and(|s| s.all >= OFTEN),
            is_role(user),
            self.list_domains.contains(domain),
            host != domain && host.split('.').next().is_some_and(|first| MAILING_HOSTS.contains(&without_number(first))),
            m.padded,
        ];
        signs.into_iter().filter(|sign| *sign).count() >= ENOUGH_SIGNS
    }
}

fn is_role(user: &str) -> bool {
    is_machine(user) || roles(user).any(|word| ROLES.contains(&word))
}

/// Whether the address itself says that an organization writes from it, and not a
/// person. Only the address counts: a friend may write often, or through a list.
pub(crate) fn is_organization(email: &str) -> bool {
    let Some((user, host)) = email.rsplit_once('@') else { return false };
    let personal = registered(host).is_none_or(|domain| PERSONAL_PROVIDERS.contains(&domain));
    let is_office = |word: &str| OFFICE_ROLES.contains(&word) || ROLES.contains(&word) && !PERSONAL_ROLES.contains(&word);
    !personal && (is_machine(user) || roles(user).any(is_office))
}

pub(crate) fn is_newsletter(m: &Message) -> bool {
    m.bulk && m.from_email.rsplit_once('@').is_some_and(|(user, _)| roles(user).any(|word| NEWSLETTER_ROLES.contains(&word)))
}

fn is_machine(user: &str) -> bool {
    let joined: String = user.chars().filter(char::is_ascii_alphanumeric).collect();
    MACHINE_NAMES.iter().any(|name| joined.contains(name))
}

fn roles(user: &str) -> impl Iterator<Item = &str> {
    user.split(['.', '_', '+', '-']).map(without_number)
}

fn without_number(word: &str) -> &str {
    word.trim_end_matches(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(email: &str) -> Message {
        Message { from_email: email.into(), ..Default::default() }
    }
    /// Whether the first message counts as automated, given the rest.
    fn automated(messages: &[Message]) -> bool {
        Senders::new(&messages.iter().collect::<Vec<_>>()).automated(&messages[0])
    }

    #[test]
    fn it_takes_two_signs() {
        let often = |email: &str| vec![from(email); 3];
        let company_list = Message { bulk: true, ..from("weekly@shop.example") };
        let padded = |email: &str| Message { padded: true, ..from(email) };

        assert!(!automated(&often("maria@shop.example")));
        assert!(!automated(&[from("no-reply@shop.example")]));
        assert!(!automated(&[from("maria@email.shop.example")]));
        assert!(!automated(&[from("maria@shop.example"), company_list.clone()]));
        assert!(!automated(&[padded("maria@shop.example")]));

        assert!(automated(&often("do_not_reply@shop.example")));
        assert!(automated(&[from("info2@e3.shop.example")]));
        assert!(automated(&[from("news@shop.example"), company_list]));
        assert!(automated(&[padded("maria@mail.shop.example")]));
    }

    #[test]
    fn personal_providers_are_never_automated() {
        assert!(!automated(&vec![Message { padded: true, ..from("info@gmail.com") }; 5]));
    }

    #[test]
    fn a_company_that_hosts_other_peoples_pages_still_sends_automated_mail() {
        assert!(automated(&vec![from("no-reply@accounts.google.com"); 3]));
        assert!(!automated(&[from("maria@google.com")]));
    }

    #[test]
    fn an_automatic_reply_address_is_a_role() {
        assert!(automated(&vec![from("auto-reply@post.example"); 3]));
        assert!(!automated(&[from("auto-reply@post.example")]), "one sign isn't enough");
    }

    #[test]
    fn an_exception_from_a_sender_that_marks_its_mail_stands_out() {
        let marked = Message { bulk: true, ..from("info@shop.example") };
        assert!(!automated(&[from("info@shop.example"), marked.clone(), marked.clone()]));
        // One marked message among many unmarked ones says little.
        assert!(automated(&[vec![from("info@shop.example"); 4], vec![marked]].concat()));
    }

    #[test]
    fn an_organization_is_told_by_its_address_alone() {
        for email in ["billing@host.example", "customer-service@shop.example", "no-reply@shop.example", "frontdesk@dentist.example", "alerts2@bank.example"] {
            assert!(is_organization(email), "{email}");
        }
        for email in ["maria@shop.example", "hello@maria.example", "mail@maria.example", "billing@gmail.com", "maria@mail.school.example", "", "support"] {
            assert!(!is_organization(email), "{email}");
        }
    }

    #[test]
    fn ordinary_words_are_not_roles() {
        assert!(["informer", "teamster", "mailman.joe", "newsome"].iter().all(|u| !is_role(u)));
    }
}
