//! Turns messages into suggestions. Protections run first and always win.

use crate::always::{self, Always};
use crate::automated::{is_newsletter, is_organization, Senders};
use crate::phishing::{self, domain_of, Known, Sign, PERSONAL_PROVIDERS};
use crate::themes::own_site;
use crate::*;
use chrono::Duration;
use std::collections::{BTreeMap, BTreeSet};

const RECENT_DAYS: i64 = 14;
const READ_KNOWN_DAYS: i64 = 60;
const READ_CHECK_DAYS: i64 = 30;
const MIN_GROUP: usize = 3;
/// For long cards: possible scams, and senders that look like spam.
const MAX_READ_ITEMS: usize = 25;
/// For the lists shown one line each.
const MAX_REVIEW_ITEMS: usize = 200;
/// Fewer than this in Trash says too little about her habits.
const MIN_TRASH: usize = 10;
const MAX_HABIT_DAYS: i64 = 365;
const VOLUME: usize = 20;
const RULE_WINDOW_DAYS: i64 = 90;
const RULE_MIN_RECENT: usize = 3;
/// Real newsletters often show one of these signs, such as being new here.
const MIN_SPAM_SIGNS: usize = 2;
const NEW_SENDER_DAYS: i64 = 30;
const UNCONFIRMED: &str = "Your mail service couldn't confirm who sent it";

/// Wording of prizes and miracle offers. Easy to reword, so it's only one sign.
const TOO_GOOD: &[&str] = &[
    "you have been selected", "you ve been selected", "you have been chosen", "you ve been chosen", "you have won", "you ve won",
    "you are a winner", "you re a winner", "claim your prize", "claim your reward", "claim your gift", "claim your free",
    "congratulations you", "free gift inside", "miracle cure", "miracle", "doctors hate", "one weird trick", "lose weight fast",
    "melt fat", "burn fat", "work from home and earn", "make money fast", "guaranteed income", "risk free offer",
];

const DELIVERIES: &str = "an order, booking or delivery";

/// Phrases, not single words, where the single word is common in marketing
/// ("order now", "statement necklace"). A miss here is possible, which is why
/// deletion must stay behind a person's approval.
const SENSITIVE: &[(&str, &[&str])] = &[
    ("a bill, payment or bank account", &[
        "invoice", "receipt", "your bill", "bill is", "payment due", "payment received",
        "your payment", "payment reminder", "payment profile", "monthly statement", "autopay", "past due", "your statement", "e statement", "estatement",
        "statement is ready", "statement is available", "refund", "bank account", "credit card statement",
        "direct deposit", "wire transfer", "mortgage", "loan", "escrow", "pension", "social security",
        "did you make", "did you authorize", "this purchase", "this transaction", "this charge", "recent transaction",
        "transaction alert", "purchase alert", "unrecognized", "card was used", "card ending", "was declined", "card declined",
        "payment declined", "payment failed", "fraud alert", "suspected fraud", "low balance", "withdrawal",
    ]),
    ("taxes, insurance or legal matters", &[
        "tax return", "tax document", "tax form", "w 2", "1099", "irs", "insurance", "policy renewal",
        "your claim", "attorney", "lawyer", "court", "subpoena", "settlement", "jury duty", "deed", "power of attorney",
    ]),
    ("health or an appointment", &[
        "appointment", "prescription", "pharmacy", "medicare", "medicaid", "test results", "lab results",
        "doctor", "dr", "dental", "dentist", "clinic", "hospital", "patient", "explanation of benefits",
    ]),
    (DELIVERIES, &[
        "your order", "order confirmation", "order number", "has shipped", "your package", "out for delivery",
        "tracking number", "itinerary", "boarding pass", "reservation", "booking", "your trip", "your tickets",
        "warranty", "recall",
    ]),
    ("an account or password", &[
        "password", "verification code", "security alert", "security code", "sign in attempt", "new sign in",
        "account locked", "suspended", "expires soon", "will be closed", "unusual activity",
        "suspicious activity", "suspicious sign in", "new device", "action required", "action needed",
    ]),
];

const CRITICAL: &str = "a sign-in, a locked card or account, or a security problem";

/// Wording of events that can't wait, and that companies really write about.
const CRITICAL_PHRASES: &[&str] = &[
    "unusual activity", "suspicious activity", "from a new device", "new device signed in", "new device added", "unrecognized device",
    "suspected fraud", "possible fraud", "fraud alert", "did you make this purchase", "did you authorize", "data breach", "security breach",
];
/// Words that mean such an event when they are close together, in either order, and
/// how many words apart they may be: "your card ending in 1234 has been locked".
const CRITICAL_PAIRS: &[(&[&str], &[&str], usize)] = &[
    (&["signin", "login"], &["new", "unexpected", "unusual", "suspicious", "unrecognized", "unknown", "attempt", "attempts"], 1),
    (&["password"], &["reset", "change", "changed"], 4),
    (&["card", "account"], &["locked", "frozen", "suspended", "blocked", "compromised"], 6),
    (&["card", "transaction", "payment"], &["declined"], 6),
    (&["key", "token", "secret", "credentials", "password"], &["exposed", "leaked", "compromised"], 4),
];
const VULNERABILITY: (&[&str], &[&str], usize) = (&["vulnerability", "vulnerabilities"], &["critical", "high"], 3);

fn are_close(words: &[&str], (some, others, apart): (&[&str], &[&str], usize)) -> bool {
    let at = |wanted: &[&str]| words.iter().enumerate().filter(|(_, w)| wanted.contains(w)).map(|(n, _)| n).collect::<Vec<_>>();
    let others = at(others);
    at(some).iter().any(|a| others.iter().any(|b| a.abs_diff(*b) <= apart))
}

fn names_a_critical_event(m: &Message, text: &str) -> bool {
    let text = normalized(text);
    if CRITICAL_PHRASES.iter().any(|p| text.contains(&format!(" {p} "))) {
        return true;
    }
    let text = text.replace(" sign in ", " signin ").replace(" log in ", " login ");
    let words: Vec<&str> = text.split_whitespace().collect();
    // Security newsletters write about vulnerabilities in other people's software.
    CRITICAL_PAIRS.iter().any(|pair| are_close(&words, *pair)) || !is_newsletter(m) && are_close(&words, VULNERABILITY)
}

/// First lines say what an alert is about. Advertising mentions the same things in
/// passing, so for list mail and unconfirmed mail only the subject counts.
fn first_lines_count(m: &Message) -> bool {
    !m.bulk && m.auth == Auth::Pass
}

/// Whether a message says that something happened that can't wait. Scams say so
/// too, so this is no reason to trust it.
fn is_critical(m: &Message) -> bool {
    names_a_critical_event(m, &m.subject) || first_lines_count(m) && names_a_critical_event(m, &m.preview)
}

/// Lowercase words with one space around each, ready for whole-word matching.
pub(crate) fn normalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// Whole-word match, so "irs" does not match "first" or "deed" "indeed".
fn topics_in(m: &Message, text: &str) -> impl Iterator<Item = &'static str> {
    let critical = names_a_critical_event(m, text).then_some(CRITICAL);
    let text = normalized(text);
    SENSITIVE
        .iter()
        .filter(move |(_, phrases)| phrases.iter().any(|p| text.contains(&format!(" {p} "))))
        .map(|(topic, _)| *topic)
        .chain(critical)
}

fn topic_in(m: &Message, text: &str) -> Option<&'static str> {
    topics_in(m, text).next()
}

fn sensitive_topic(m: &Message) -> Option<&'static str> {
    topic_in(m, &format!("{} {}", m.subject, m.preview))
}

/// What automated mail says it is about, if that makes it worth listing.
fn topic_worth_listing(m: &Message) -> Option<&'static str> {
    // Delivery updates say what happened in their first lines too, but there are
    // many of those and few need her.
    let in_first_lines = || topics_in(m, &m.preview).find(|topic| first_lines_count(m) && *topic != DELIVERIES);
    topic_in(m, &m.subject).or_else(in_first_lines)
}

fn protected_domain(email: &str) -> bool {
    let domain = email.rsplit('@').next().unwrap_or("");
    [".gov", ".mil"].iter().any(|s| domain.ends_with(s)) || domain.contains(".gov.")
}

/// Why this message must stay, or None if it may be suggested.
fn hold_reason(m: &Message, people: &People, automated: bool, now: DateTime<Utc>) -> Option<String> {
    if m.pinned {
        return Some("are pinned".into());
    }
    if m.answered {
        return Some("were replied to".into());
    }
    if m.filed {
        return Some("have one of your folders or labels".into());
    }
    if !automated {
        return Some("don't look like mailing list mail".into());
    }
    if let Some(topic) = sensitive_topic(m) {
        return Some(format!("may be about {topic}"));
    }
    if always::why(m, &people.rules).is_some() {
        return Some("are about something you always want to see".into());
    }
    if now - m.received_at < Duration::days(RECENT_DAYS) {
        return Some(format!("arrived in the last {RECENT_DAYS} days"));
    }
    None
}

/// When to start measuring deletions. Trash gets emptied, so older deletions
/// are gone while older kept mail remains; comparing the two over all time
/// would make every sender look kept. Start where Trash starts, ignoring the
/// oldest tenth so one stray old message can't stretch the window.
pub(crate) fn habits_since(messages: &[&Message], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let mut dates: Vec<_> = messages.iter().filter(|m| m.trashed).map(|m| m.received_at).collect();
    if dates.len() < MIN_TRASH {
        return None;
    }
    dates.sort();
    Some(dates[dates.len() / 10].max(now - Duration::days(MAX_HABIT_DAYS)))
}

fn basis(deleted: usize, arrived: usize, still_there: usize, filed: bool) -> Option<Basis> {
    let share = deleted as f64 / arrived.max(1) as f64;
    if deleted >= 3 && share >= 0.6 {
        Some(Basis::Usually)
    } else if deleted >= 2 && share >= 0.3 {
        Some(Basis::Sometimes)
    } else if still_there >= VOLUME && !filed {
        Some(Basis::Volume)
    } else {
        None
    }
}

pub fn analyze(mailbox: &Mailbox, now: DateTime<Utc>, sample: bool) -> Report {
    // Spam says nothing about her habits, and nothing in it needs tidying.
    let (spam, messages): (Vec<&Message>, Vec<&Message>) = mailbox.messages.iter().partition(|m| m.spam);
    let since = habits_since(&messages, now);
    let senders = Senders::new(&messages);
    let mut by_sender: BTreeMap<&str, Vec<&Message>> = BTreeMap::new();
    for &m in &messages {
        by_sender.entry(&m.from_email).or_default().push(m);
    }

    let mut delete_groups = Vec::new();
    let mut rules = Vec::new();
    for (email, mut messages) in by_sender {
        if email.is_empty() || mailbox.people.know(email) || protected_domain(email) {
            continue;
        }
        messages.sort_by_key(|m| std::cmp::Reverse(m.received_at));

        let mut go: Vec<&Message> = Vec::new();
        let mut held_reasons = BTreeSet::new();
        let mut mixed = false; // sender also sends mail she may need
        let (mut deleted, mut arrived) = (0, 0);
        for m in &messages {
            let automated = senders.automated(m);
            mixed |= m.pinned || m.answered || !automated || sensitive_topic(m).is_some() || always::why(m, &mailbox.people.rules).is_some();
            if since.is_some_and(|s| m.received_at >= s) {
                arrived += 1;
                deleted += m.trashed as usize;
            }
            if m.trashed {
                continue; // evidence only: it is already deleted
            }
            match hold_reason(m, &mailbox.people, automated, now) {
                None => go.push(m),
                Some(reason) => {
                    held_reasons.insert(reason);
                }
            }
        }
        let kept = messages.iter().filter(|m| !m.trashed).count();
        let filed = messages.iter().any(|m| m.filed);
        let Some(basis) = basis(deleted, arrived, go.len(), filed) else { continue };

        let from_name = messages
            .iter()
            .map(|m| m.from_name.trim())
            .find(|n| !n.is_empty())
            .unwrap_or(email)
            .to_string();

        let theme = messages.iter().find_map(|m| m.theme.clone());

        // Before the group-size check: someone who deletes everything promptly
        // has nothing left to clean up, but gains the most from a rule.
        let recent_count = messages
            .iter()
            .filter(|m| now - m.received_at < Duration::days(RULE_WINDOW_DAYS))
            .count();
        let search = search_for(email);
        if let Some(search) = search.clone().filter(|_| recent_count >= RULE_MIN_RECENT) {
            // A rule catches everything from the address, so it may only send
            // mail to Trash when nothing from this sender was worth keeping.
            let (action, why) = if mixed {
                (RuleAction::Folder, "Some mail from this sender looks important, so file it instead of deleting it.")
            } else if filed {
                (RuleAction::Folder, "You've put some of this sender's mail in a folder, so file it instead of deleting it.")
            } else if deleted * 5 >= arrived * 4 && basis == Basis::Usually {
                (RuleAction::Trash, "You delete nearly all of it, and nothing from this sender looked important.")
            } else if basis == Basis::Volume {
                (RuleAction::Folder, "There's a lot of it, so move it out of the inbox instead of deleting it.")
            } else {
                (RuleAction::Folder, "You keep some of it, so move it out of the inbox instead of deleting it.")
            };
            rules.push(RuleIdea {
                from_name: from_name.clone(),
                from_email: email.to_string(),
                search,
                action,
                recent_count,
                basis,
                reason: why.to_string(),
                folder: folder_of_most(&messages, &mailbox.folders).filter(|_| action == RuleAction::Folder)
                    .map(|f| FolderIdea { path: f.path.clone(), reason: "Most of the mail you kept from this sender is there.".into(), by_ai: false }),
                theme: theme.clone(),
                theme_folder: None,
                website: own_site(email).map(str::to_string),
                site: None,
            });
        }
        if go.len() < MIN_GROUP {
            continue;
        }

        delete_groups.push(DeleteGroup {
            from_name,
            from_email: email.to_string(),
            count: go.len(),
            deleted,
            arrived,
            oldest: go.last().unwrap().received_at,
            newest: go[0].received_at,
            basis,
            held_back: kept - go.len(),
            held_reasons: held_reasons.into_iter().collect(),
            search,
            theme,
            samples: go
                .iter()
                .take(6)
                .map(|m| Sample { subject: m.subject.clone(), received_at: m.received_at, places: m.places.clone() })
                .collect(),
        });
    }
    delete_groups.sort_by_key(|g| (g.basis as u8, std::cmp::Reverse(g.count)));
    name_sites(&mut rules, &messages, &senders, &mailbox.people);
    rules.sort_by_key(|r| (r.basis as u8, std::cmp::Reverse(r.recent_count)));

    let known = Known::new(&mailbox.messages, &mailbox.people, now);
    let sorter = Sorter::new(mailbox, &messages, &known, &senders, since);
    let mut lists = reading_lists(&sorter, &messages, &spam, now);
    let (mut likely_spam, is_spam) = likely_spam(&sorter, &messages, &delete_groups, now);
    let mut ads_by_rule = one_per_sender(std::mem::take(&mut lists.ads).into_iter().filter(|(id, _)| !is_spam.contains(id)).map(|(_, item)| item).collect());
    let mut new_list_mail = fold_new_list_mail(std::mem::take(&mut lists.new_list_mail).into_iter().filter(|(id, _)| !is_spam.contains(id)).map(|(_, item)| item).collect());
    let unverified = std::mem::take(&mut lists.unverified).into_iter().filter(|(id, _)| !is_spam.contains(id)).map(|(_, item)| item);
    let (aside, mut unverified): (Vec<_>, Vec<_>) = unverified.partition(|item| item.set_aside.is_some());
    lists.set_aside.extend(aside);
    lists.set_aside.sort_by_key(|item| std::cmp::Reverse(item.received_at));
    let scanned = messages.iter().filter(|m| !m.trashed).count();
    let mut notices = [mailbox.notices.as_slice(), &mailbox.text_notices].concat();
    for (list, limit, what) in [
        (&mut lists.known, MAX_REVIEW_ITEMS, "unread messages from people you know"),
        (&mut lists.urgent, MAX_REVIEW_ITEMS, "alerts to act on soon"),
        (&mut lists.services, MAX_REVIEW_ITEMS, "messages from services you use"),
        (&mut lists.check, MAX_REVIEW_ITEMS, "messages the app isn't sure about"),
        (&mut unverified, MAX_REVIEW_ITEMS, "messages with an unverified sender"),
        (&mut lists.suspicious, MAX_READ_ITEMS, "possible scams"),
        (&mut lists.rescues, MAX_REVIEW_ITEMS, "messages in Spam that look genuine"),
        (&mut lists.set_aside, MAX_REVIEW_ITEMS, "messages you cleared"),
        (&mut likely_spam, MAX_READ_ITEMS, "senders that look like spam"),
        (&mut ads_by_rule, MAX_READ_ITEMS, "senders your rules list under Ads"),
        (&mut new_list_mail, MAX_REVIEW_ITEMS, "senders of new list mail"),
    ] {
        if list.len() > limit {
            notices.push(format!("Showing {limit} of {} {what}.", list.len()));
            list.truncate(limit);
        }
        if sample {
            // Made-up mail has nothing to open.
            list.iter_mut().for_each(|item| (item.id, item.web_address) = (None, None));
        }
    }
    if since.is_none() {
        notices.push(format!(
            "Trash holds only {} messages, too few to show what you usually delete. If you empty Trash often, leave it for a couple of weeks and check again.",
            messages.len() - scanned
        ));
    }
    Report {
        scanned,
        notices,
        habits_since: since,
        read_known: lists.known,
        read_urgent: lists.urgent,
        read_services: lists.services,
        read_check: lists.check,
        read_unverified: unverified,
        read_suspicious: lists.suspicious,
        spam_rescues: lists.rescues,
        set_aside: lists.set_aside,
        delete_groups,
        likely_spam,
        ads_by_rule,
        new_list_mail,
        rules,
    }
}

/// Finds the website for each filter that files mail, and what else a filter for the
/// whole site would file.
fn name_sites(rules: &mut [RuleIdea], messages: &[&Message], senders: &Senders, people: &People) {
    let mut sites: BTreeMap<String, BTreeMap<&str, Vec<&Message>>> = rules.iter().filter(|r| r.action == RuleAction::Folder)
        .filter_map(|r| own_site(&r.from_email)).map(|site| (site.to_string(), BTreeMap::new())).collect();
    for &m in messages {
        if let Some(there) = own_site(&m.from_email).and_then(|site| sites.get_mut(site)) {
            there.entry(&m.from_email).or_default().push(m);
        }
    }
    for rule in rules.iter_mut().filter(|r| r.action == RuleAction::Folder) {
        let Some((site, there)) = own_site(&rule.from_email).and_then(|site| sites.get_key_value(site)) else { continue };
        let theme = rule.theme.as_ref().map(|t| t.name.as_str());
        let others = there.iter().filter_map(|(email, mail)| Some(SiteSender {
            from_name: mail.iter().map(|m| m.from_name.trim()).find(|n| !n.is_empty()).unwrap_or(email).to_string(),
            from_email: email.to_string(),
            why: why_not_along(email, mail, theme, senders, people)?,
        }));
        rule.site = Some(SiteIdea { site: site.clone(), addresses: there.keys().map(|a| a.to_string()).collect(), others: others.collect() });
    }
}

/// Why a filter for this theme, or for a sender without one, shouldn't take along
/// everything from this sender.
fn why_not_along(email: &str, mail: &[&Message], theme: Option<&str>, senders: &Senders, people: &People) -> Option<String> {
    if people.know(email) {
        return Some("You know this sender".into());
    }
    if mail.iter().any(|m| m.pinned || m.answered) {
        return Some("You pinned or answered some of it".into());
    }
    if let Some(topic) = mail.iter().find_map(|m| sensitive_topic(m)) {
        return Some(format!("Some may be about {topic}"));
    }
    if mail.iter().any(|m| always::why(m, &people.rules).is_some()) {
        return Some("Some is about something you always want to see".into());
    }
    if !mail.iter().all(|m| senders.automated(m)) {
        return Some("Some doesn't look like mailing list mail".into());
    }
    match mail.iter().find_map(|m| m.theme.as_ref()) {
        its if its.map(|t| t.name.as_str()) == theme => None,
        Some(its) => Some(format!("Topic: {}", its.name)),
        None => Some("No topic".into()),
    }
}

/// Fastmail passes unusual addresses through, and one could make the search find more.
fn search_for(email: &str) -> Option<String> {
    (!email.is_empty() && clean_address(email) == email).then(|| format!("from:{email}"))
}

/// Fewer could be there by accident.
const MIN_IN_FOLDER: usize = 3;

/// The folder with more than half of the mail that she kept from one sender.
pub(crate) fn folder_of_most<'a>(messages: &[&Message], folders: &'a [KnownFolder]) -> Option<&'a KnownFolder> {
    let kept: Vec<_> = messages.iter().filter(|m| !m.trashed).collect();
    folders.iter().find(|f| {
        let here = kept.iter().filter(|m| m.folders.contains(&f.id)).count();
        here >= MIN_IN_FOLDER && here * 2 > kept.len()
    })
}

#[derive(Default)]
struct Lists<'a> {
    known: Vec<ReadItem>,
    urgent: Vec<ReadItem>,
    services: Vec<ReadItem>,
    check: Vec<ReadItem>,
    suspicious: Vec<ReadItem>,
    rescues: Vec<ReadItem>,
    set_aside: Vec<ReadItem>,
    /// What her rules list under Ads, with the ids of the messages.
    ads: Vec<(&'a str, ReadItem)>,
    /// Recent list mail that no other list has, from a sender that nothing confirms, with
    /// the ids of the messages. Also what she set aside.
    unverified: Vec<(&'a str, ReadItem)>,
    /// The same from confirmed senders.
    new_list_mail: Vec<(&'a str, ReadItem)>,
}

impl Lists<'_> {
    /// Takes out what she set aside, so that it makes room for the rest. A possible
    /// scam stays where it is, whatever she said before the app suspected it.
    fn take_set_aside(&mut self) {
        for list in [&mut self.known, &mut self.urgent, &mut self.services, &mut self.check, &mut self.rescues] {
            let (aside, left) = std::mem::take(list).into_iter().partition(|item| item.set_aside.is_some());
            *list = left;
            self.set_aside.extend::<Vec<_>>(aside);
        }
        // Only the reading lists put personal mail first.
        self.set_aside.iter_mut().for_each(|item| item.personal = false);
        self.set_aside.sort_by_key(|item| std::cmp::Reverse(item.received_at));
    }
}

/// Unread, and recent enough for the reading list.
pub(crate) fn could_be_listed(m: &Message, people: &People, now: DateTime<Utc>) -> bool {
    let days = if people.know(&m.from_email) { READ_KNOWN_DAYS } else { READ_CHECK_DAYS };
    m.unread && !m.trashed && !m.spam && !m.from_email.is_empty() && now - m.received_at < Duration::days(days)
}

/// Too old for what is listed only while it is recent.
pub(crate) fn is_old(m: &Message, now: DateTime<Utc>) -> bool {
    now - m.received_at >= Duration::days(RECENT_DAYS)
}

/// Whether an organization sent it, as far as the app can tell. Someone she wrote to
/// or has in her contacts may write often or through a list, so for them only the
/// address counts.
fn is_from_organization(m: &Message, people: &People, senders: &Senders) -> bool {
    let anyones = domain_of(&m.from_email).is_none_or(|d| PERSONAL_PROVIDERS.contains(&d));
    is_organization(&m.from_email) || !anyones && !people.has_contact_with(&m.from_email) && senders.automated(m)
}

/// Newsletters in her contacts that she usually deletes. Address books
/// hold such addresses too, so being a contact doesn't make one a person. Having
/// answered does keep it among people. Having pinned or filed a message doesn't:
/// that says the message mattered, not who sent it.
fn unwanted_lists<'a>(messages: &[&'a Message], people: &People, since: Option<DateTime<Utc>>) -> HashSet<&'a str> {
    let Some(since) = since else { return HashSet::new() };
    let mut by_sender: HashMap<&str, Vec<&Message>> = HashMap::new();
    for &m in messages {
        let email = m.from_email.as_str();
        let only_a_contact = people.contacts.contains(email) && !people.written_to.contains(email) && !people.marked.contains(email);
        if only_a_contact && domain_of(email).is_some_and(|d| !PERSONAL_PROVIDERS.contains(&d)) {
            by_sender.entry(email).or_default().push(m);
        }
    }
    by_sender.retain(|_, mail| {
        let recent = || mail.iter().filter(|m| m.received_at >= since);
        let deleted = recent().filter(|m| m.trashed).count();
        mail.iter().all(|m| m.bulk && !m.answered) && basis(deleted, recent().count(), 0, false) == Some(Basis::Usually)
    });
    by_sender.into_keys().collect()
}

const HISTORY: &str = "You've opened and kept earlier mail from this sender";

/// Why an organization's alert can be put before other mail, or None if it can't.
/// Scams copy these alerts, so the address must be confirmed and nothing may speak
/// against the message.
fn why_alert_checks_out(m: &Message, people: &People, known: &Known, signs: &[Sign]) -> Option<&'static str> {
    let well_known = companies::is_theirs(m.from_email.rsplit('@').next().unwrap_or(""));
    // Real alerts sound urgent, and only a history keeps that from being a sign.
    let harmless = |sign: &Sign| well_known && *sign == Sign::Urgent;
    if m.auth != Auth::Pass || m.cleared || !signs.iter().all(harmless) {
        return None;
    }
    if people.know(&m.from_email) {
        Some(how_known(people, &m.from_email))
    } else if known.has_history(m) {
        Some(HISTORY)
    } else {
        well_known.then_some("Your mail service confirmed that this address belongs to a well-known company or a government office")
    }
}

/// She flagged other mail from this sender as spam, and did nothing with this message
/// that says otherwise.
fn sender_is_spam(people: &People, m: &Message) -> bool {
    let kept = m.pinned || m.answered || m.filed || m.cleared || people.has_contact_with(&m.from_email);
    !kept && people.flagged.get(&m.from_email) == Some(&Flag::Spam)
}

/// Her rule that lists this message under Ads. Not if anything says that the message
/// matters: who sent it, what she did with it, or what it is about.
pub(crate) fn ads_rule_for<'a>(people: &'a People, m: &Message) -> Option<&'a CustomRule> {
    let rule = always::ads_rule(m, &people.rules, sensitive_topic(m).is_some())?;
    let matters = people.know(&m.from_email) || m.pinned || m.answered || m.filed || m.cleared || is_critical(m) || always::why(m, &people.rules).is_some();
    (!matters).then_some(rule)
}

/// Which list a message belongs in, whether or not it is read or recent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// People she knows.
    Known,
    Urgent,
    Services,
    /// Nobody she is known to know, and maybe from a person.
    Personal,
    /// The same, from a machine, but about something that may matter.
    Automated,
    Suspicious,
    /// Mail to many people that mentions nothing important, and what one of her rules
    /// lists under Ads.
    Rest,
}

/// Where a message belongs, and how it is shown there.
pub(crate) struct Placed {
    pub place: Place,
    pub item: ReadItem,
    /// Nothing says that it matters, except that a person may have written it.
    pub only_while_recent: bool,
}

/// Decides about one message at a time. The desktop's lists and the phone's inbox
/// both go by this, so that a scam in one is a scam in the other.
///
/// Strangers are kept apart: scam mail is written to look urgent, so "important"
/// from an unknown address must never be presented as trusted. Neither must a known
/// address that failed its check, one known only by her mark that the mail service
/// didn't confirm, nor anyone who tries to instruct an AI assistant. Organizations
/// are kept apart from people, so that their notices don't crowd out personal mail.
pub(crate) struct Sorter<'a> {
    mailbox: &'a Mailbox,
    known: &'a Known<'a>,
    senders: &'a Senders<'a>,
    /// Contacts that are only newsletters she deletes.
    unwanted: HashSet<&'a str>,
}

impl<'a> Sorter<'a> {
    /// `messages` is all mail outside Spam, and `since` is when deletions can be counted from.
    pub(crate) fn new(mailbox: &'a Mailbox, messages: &[&'a Message], known: &'a Known<'a>, senders: &'a Senders<'a>, since: Option<DateTime<Utc>>) -> Self {
        Sorter { mailbox, known, senders, unwanted: unwanted_lists(messages, &mailbox.people, since) }
    }

    pub(crate) fn place(&self, m: &Message) -> Placed {
        let people = &self.mailbox.people;
        let signs = if m.cleared { Vec::new() } else { self.known.signs(m) };
        let (place, reason, only_while_recent) = self.decide(m, &signs);
        let mut item = ReadItem { sites: self.known.sites_to_check(m, &signs), linked: self.known.unvouched_sites(m), ..read_item(self.mailbox, self.known, m, reason.text(), &signs) };
        if let Reason::About(topic, because) = &reason {
            item.topic = Some(*topic);
            item.reasons.splice(1..1, because.map(String::from));
        }
        if let Reason::AdsRule(name) = &reason {
            item.rule = Some(name.clone());
        }
        // Neither a possible scam nor what she called spam, whatever it says it is about.
        let always = self.always(m, &signs).filter(|_| !matches!(place, Place::Suspicious | Place::Rest));
        item.always = always.is_some();
        if let Some(always) = always {
            if !item.reasons.contains(&always.reason) {
                item.reasons.insert(item.reasons.len().min(1), always.reason);
            }
            item.rule = always.rule;
        }
        let stranger = !people.know(&m.from_email);
        item.personal = place == Place::Personal;
        // Marking someone known again would change nothing, and a possible scam isn't worth keeping.
        item.can_mark = stranger && !matches!(place, Place::Known | Place::Suspicious);
        item.theme = item.theme.filter(|_| place != Place::Suspicious);
        item.can_file = place != Place::Suspicious;
        item.search = item.search.filter(|_| place != Place::Suspicious);
        item.can_set_aside = place != Place::Suspicious;
        item.can_clear = place == Place::Suspicious;
        item.can_say_real = !m.cleared && matches!(place, Place::Suspicious | Place::Personal | Place::Automated);
        item.clears_sender = item.can_say_real && m.auth == Auth::Pass && stranger;
        Placed { place, only_while_recent: only_while_recent && !item.always, item }
    }

    /// Why she always wants to see it. Not if it tries to instruct an AI assistant:
    /// then it is only listed where any other message would be.
    fn always(&self, m: &Message, signs: &[Sign]) -> Option<Always> {
        always::why(m, &self.mailbox.people.rules).filter(|_| !signs.contains(&Sign::AimedAtAi))
    }

    /// The place, the first reason to show, and whether it is only listed while recent.
    fn decide(&self, m: &Message, signs: &[Sign]) -> (Place, Reason, bool) {
        let people = &self.mailbox.people;
        let organization = is_from_organization(m, people, self.senders) || self.unwanted.contains(m.from_email.as_str());
        let critical = organization && is_critical(m);
        let familiar = organization && signs.is_empty() && self.known.has_history(m);
        let always = |place, reason| (place, reason, false);
        // What she said about this very message comes before any rule.
        match m.flag {
            Some(Flag::Scam) => return always(Place::Suspicious, Reason::None),
            Some(Flag::Spam) => return always(Place::Rest, Reason::None),
            _ => {}
        }
        if phishing::score(signs) >= phishing::LIST_AS_SCAM {
            return always(Place::Suspicious, Reason::None);
        }
        if sender_is_spam(people, m) {
            return always(Place::Rest, Reason::None);
        }
        if let Some(rule) = ads_rule_for(people, m) {
            return always(Place::Rest, Reason::AdsRule(rule.name.clone()));
        }
        if let Some(why) = why_alert_checks_out(m, people, self.known, signs).filter(|_| critical) {
            return always(Place::Urgent, Reason::About(CRITICAL, Some(why)));
        }
        if people.know(&m.from_email) {
            let known = Reason::Is(how_known(people, &m.from_email));
            return always(
                if m.auth == Auth::Fail || people.only_marked(&m.from_email) && m.auth != Auth::Pass || signs.contains(&Sign::AimedAtAi) || critical {
                    Place::Personal
                } else if organization {
                    Place::Services
                } else {
                    Place::Known
                },
                if m.auth == Auth::Fail {
                    // Only list mail gets here. Lists break the check, but so could a forger posing as one.
                    Reason::Is("Says it's from someone you know, but that couldn't be confirmed. Mailing lists can cause this")
                } else if people.only_marked(&m.from_email) && m.auth != Auth::Pass {
                    Reason::Is("You marked this sender as known, but nothing confirms this message is from them. Someone could be using their address")
                } else {
                    known
                },
            );
        }
        if m.cleared {
            // Always listed, so she can take it back.
            return always(Place::Personal, Reason::None);
        }
        let wanted = self.always(m, signs);
        if let Some(theirs) = wanted.as_ref().filter(|w| w.from_them && organization && signs.is_empty()) {
            return always(Place::Services, Reason::Wanted(theirs.reason.clone()));
        }
        let because = familiar.then_some(HISTORY);
        if self.senders.automated(m) {
            return match topic_worth_listing(m) {
                Some(topic) => always(if familiar { Place::Services } else { Place::Automated }, Reason::About(topic, because)),
                None => match wanted {
                    Some(wanted) => always(if familiar { Place::Services } else { Place::Automated }, Reason::Wanted(wanted.reason)),
                    None => always(Place::Rest, Reason::None),
                },
            };
        }
        let place = if familiar { Place::Services } else { Place::Personal };
        match sensitive_topic(m) {
            Some(topic) => always(place, Reason::About(topic, because)),
            None => (place, Reason::Is(because.unwrap_or("Doesn't look like a mailing list")), true),
        }
    }
}

/// Why a message is where it is, in the app's own words.
#[derive(Clone)]
enum Reason {
    None,
    Is(&'static str),
    /// Something she always wants to see, as `Always` puts it.
    Wanted(String),
    /// The name of her rule that lists it under Ads.
    AdsRule(String),
    /// Its topic, and what else speaks for it.
    About(&'static str, Option<&'static str>),
}

impl Reason {
    fn text(&self) -> Option<String> {
        match self {
            Reason::None => None,
            Reason::Is(reason) => Some(reason.to_string()),
            Reason::Wanted(reason) => Some(reason.clone()),
            Reason::AdsRule(name) => Some(always::matches_rule(name)),
            Reason::About(topic, _) => Some(format!("May be about {topic}")),
        }
    }
}

/// Unread mail worth her time, as `Sorter` places it.
fn reading_lists<'a>(sorter: &Sorter, messages: &[&'a Message], spam: &[&Message], now: DateTime<Utc>) -> Lists<'a> {
    let mailbox = sorter.mailbox;
    let mut unread: Vec<&'a Message> = messages.iter().copied().filter(|m| could_be_listed(m, &mailbox.people, now)).collect();
    unread.sort_by_key(|m| std::cmp::Reverse(m.received_at));

    let mut lists = Lists { rescues: spam_rescues(mailbox, spam, sorter.known).into_iter().map(|(_, item)| item).collect(), ..Default::default() };
    // Mail that may be personal goes above automated mail.
    let (mut personal, mut automated) = (Vec::new(), Vec::new());
    for m in unread {
        let Placed { place, item, only_while_recent } = sorter.place(m);
        // Such as an ad that she put in Trash, which she can take back until the next check.
        if place == Place::Rest && matches!(item.set_aside, Some(SetAside::Filed { .. })) {
            lists.set_aside.push(item);
            continue;
        }
        if only_while_recent && is_old(m, now) {
            continue;
        }
        match place {
            Place::Suspicious => lists.suspicious.push(item),
            Place::Urgent => lists.urgent.push(item),
            Place::Services => lists.services.push(item),
            Place::Known => lists.known.push(item),
            Place::Personal => personal.push(item),
            Place::Automated => automated.push(item),
            Place::Rest if item.rule.is_some() && item.set_aside.is_none() => {
                // Out of the way already, and a list the AI doesn't read.
                lists.ads.push((&m.id, ReadItem { can_set_aside: false, can_trash: true, ..item }));
            }
            // Real senders may lack what the check needs, so it isn't called advertising.
            Place::Rest if item.rule.is_none() && m.auth != Auth::Pass && !is_old(m, now) => lists.unverified.push((&m.id, item)),
            // Too new to suggest deleting, so without this it would be nowhere.
            Place::Rest if item.set_aside.is_none() && !is_old(m, now) => lists.new_list_mail.push((&m.id, new_list_item(item))),
            Place::Rest => {}
        }
    }
    personal.append(&mut automated);
    // First, so that they are the last to be left out of a long list.
    personal.sort_by_key(|item| !item.always);
    lists.check = personal;
    // Contacts come first, so that they are the last to be left out of a long list.
    lists.known.sort_by_key(|item| !item.contact);
    lists.take_set_aside();
    lists
}

/// List mail to look at or throw away. Any reason on it is a caution.
fn new_list_item(item: ReadItem) -> ReadItem {
    ReadItem { can_set_aside: false, can_file: false, can_trash: true, ..item }
}

/// One entry for each sender, except that mail with a caution stands by itself, so that
/// it can't hide under mail without one.
fn fold_new_list_mail(items: Vec<ReadItem>) -> Vec<ReadItem> {
    let (plain, mut all): (Vec<_>, Vec<_>) = items.into_iter().partition(|item| item.reasons.is_empty());
    all.extend(one_per_sender(plain));
    all.sort_by_key(|item| std::cmp::Reverse(item.received_at));
    all
}

/// Folds each sender's messages into the first, so a busy one can't crowd out
/// the rest. One that wasn't confirmed can't hide under one that was.
fn one_per_sender(items: Vec<ReadItem>) -> Vec<ReadItem> {
    let mut out: Vec<ReadItem> = Vec::new();
    for item in items {
        match out.iter_mut().find(|first| first.from_email == item.from_email && first.confirmed == item.confirmed && first.rule == item.rule) {
            Some(first) => first.more.push(Sample { subject: item.subject, received_at: item.received_at, places: item.places }),
            None => out.push(item),
        }
    }
    out
}

/// Mail in Spam that looks genuine, newest first. Spam is where forgeries land,
/// so the sender's address must have passed its check, and one sign of a scam
/// is enough to leave a message out. That takes reading its text, which can't have
/// happened yet if she came to know the sender since the last scan. An
/// important-sounding topic is no evidence, but automated mail without one isn't
/// worth her time.
pub(crate) fn spam_rescues<'a>(mailbox: &Mailbox, spam: &[&'a Message], known: &Known) -> Vec<(&'a Message, ReadItem)> {
    let wanted = Wanted::new(&mailbox.messages, &mailbox.people);
    let is_unwanted = |m: &Message| m.flag.as_ref().is_some_and(Flag::is_unwanted) || sender_is_spam(&mailbox.people, m) || ads_rule_for(&mailbox.people, m).is_some();
    let mut genuine: Vec<&Message> = spam.iter().copied().filter(|m| wanted.could_be_rescued(m) && m.body.is_some() && known.signs(m).is_empty() && !is_unwanted(m)).collect();
    genuine.sort_by_key(|m| std::cmp::Reverse(m.received_at));
    let item = |m| {
        let always = always::why(m, &mailbox.people.rules);
        Some(ReadItem { linked: known.unvouched_sites(m), can_set_aside: true, can_rescue: true, always: always.is_some(), rule: always.and_then(|a| a.rule), ..read_item(mailbox, known, m, Some(wanted.reason(m)?.into()), &[]) })
    };
    genuine.into_iter().filter_map(|m| Some((m, item(m)?))).collect()
}

/// Which senders' mail she would miss if it landed in Spam.
pub(crate) struct Wanted<'a> {
    people: &'a People,
    /// For each address, how many more of its messages she kept than deleted.
    kept: HashMap<&'a str, isize>,
    senders: Senders<'a>,
}

impl<'a> Wanted<'a> {
    pub(crate) fn new(messages: &'a [Message], people: &'a People) -> Self {
        let mut kept: HashMap<&str, isize> = HashMap::new();
        // Mail she never opened doesn't show that she wanted it.
        for m in messages.iter().filter(|m| !m.spam && (m.trashed || m.opened())) {
            *kept.entry(&m.from_email).or_default() += if m.trashed { -1 } else { 1 };
        }
        let senders = Senders::new(&messages.iter().filter(|m| !m.spam).collect::<Vec<_>>());
        Wanted { people, kept, senders }
    }

    fn reason(&self, m: &Message) -> Option<&'static str> {
        if self.people.know(&m.from_email) {
            return Some(how_known(self.people, &m.from_email));
        }
        self.kept.get(m.from_email.as_str()).filter(|n| **n > 0).map(|_| "You've kept other mail from this address")
    }

    /// Whether a message in Spam is worth a closer look. Real advertising isn't,
    /// even from a shop whose mail she once kept.
    pub(crate) fn could_be_rescued(&self, m: &Message) -> bool {
        let may_matter = || self.people.know(&m.from_email) || !self.senders.automated(m) || topic_worth_listing(m).is_some() || always::why(m, &self.people.rules).is_some();
        !m.from_email.is_empty() && m.auth == Auth::Pass && self.reason(m).is_some() && may_matter()
    }
}

/// Tells which bulk mail is unwanted: from senders she has no history with, and
/// with at least two signs of spam. Anything that may matter, or may be a scam, is
/// left to the other lists.
pub(crate) struct SpamSigns<'a> {
    sorter: &'a Sorter<'a>,
    /// How many of each organization's messages she showed an interest in.
    wanted: HashMap<&'a str, usize>,
    not_new: HashSet<&'a str>,
    can_tell_new: bool,
}

impl<'a> SpamSigns<'a> {
    pub(crate) fn new(sorter: &'a Sorter<'a>, messages: &[&'a Message], now: DateTime<Utc>) -> Self {
        let recently = |m: &Message| now - m.received_at < Duration::days(NEW_SENDER_DAYS);
        let mut wanted: HashMap<&str, usize> = HashMap::new();
        for m in messages.iter().filter(|m| Self::is_wanted(m)) {
            *wanted.entry(organization(&m.from_email)).or_default() += 1;
        }
        SpamSigns {
            sorter,
            wanted,
            not_new: messages.iter().filter(|m| !recently(m)).map(|m| organization(&m.from_email)).collect(),
            // A scan that reaches back less than a month can't tell who is new.
            can_tell_new: messages.iter().any(|m| !m.trashed && !recently(m)),
        }
    }

    fn is_wanted(m: &Message) -> bool {
        !m.trashed && (m.opened() || m.pinned || m.answered || m.filed)
    }

    /// Why a message looks like spam, or None if it doesn't. That it was opened says
    /// nothing about this message itself, only about others from the same sender.
    pub(crate) fn reasons(&self, m: &Message) -> Option<Vec<String>> {
        let (people, known) = (&self.sorter.mailbox.people, self.sorter.known);
        match m.flag {
            Some(Flag::Scam) => return None,
            // The signs of a scam still show, though she said it isn't one.
            Some(Flag::Spam) => return Some(flag_reason(m).into_iter().chain(known.signs(m).iter().map(|s| s.reason().to_string())).collect()),
            _ => {}
        }
        let flagged = sender_is_spam(people, m);
        let others_wanted = self.wanted.get(organization(&m.from_email)).copied().unwrap_or(0) > usize::from(Self::is_wanted(m));
        let left_alone = m.pinned || m.answered || m.filed || m.cleared || !self.sorter.senders.automated(m)
            || people.know(&m.from_email) || people.not_spam.contains(&m.from_email) || protected_domain(&m.from_email)
            || others_wanted || sensitive_topic(m).is_some() || self.sorter.always(m, &known.signs(m)).is_some();
        if left_alone && !flagged {
            return None;
        }
        let signs = known.signs(m);
        if phishing::score(&signs) >= phishing::LIST_AS_SCAM {
            return None;
        }
        if flagged {
            return Some(vec!["You flagged this sender as spam".into()]);
        }
        let text = normalized(&format!("{} {}", m.subject, m.preview));
        let found: Vec<String> = [
            (m.auth != Auth::Pass, UNCONFIRMED),
            (m.bulk && !m.can_unsubscribe, "It's a mailing list with no standard way to unsubscribe"),
            (self.can_tell_new && !self.not_new.contains(organization(&m.from_email)), "The first mail from this sender came in the last month"),
            (!m.reply_to.is_empty() && domain_of(&m.reply_to) != domain_of(&m.from_email), "Answers would go to a different address"),
            (signs.contains(&Sign::AimedAtAi), Sign::AimedAtAi.reason()),
            (TOO_GOOD.iter().any(|p| text.contains(&format!(" {p} "))), "Offers a prize or something too good to be true"),
        ]
        .into_iter()
        .filter(|(present, _)| *present)
        .map(|(_, reason)| reason.to_string())
        .collect();
        (found.len() >= MIN_SPAM_SIGNS).then(|| flag_reason(m).into_iter().chain(found).collect())
    }
}

/// One entry for each sender, and the ids of all the messages in them.
fn likely_spam<'a>(sorter: &Sorter, messages: &[&'a Message], groups: &[DeleteGroup], now: DateTime<Utc>) -> (Vec<ReadItem>, HashSet<&'a str>) {
    let mailbox = sorter.mailbox;
    let spam_signs = SpamSigns::new(sorter, messages, now);
    let mut found: Vec<(&'a Message, Vec<String>)> = messages
        .iter()
        .filter(|m| could_be_listed(m, &mailbox.people, now) && !matches!(m.set_aside, Some(SetAside::Filed { .. })))
        // One she flagged herself is always there, so that she can take it back.
        .filter(|m| m.flag == Some(Flag::Spam) || !groups.iter().any(|g| g.from_email == m.from_email))
        .filter_map(|m| Some((*m, spam_signs.reasons(m)?)))
        .collect();
    found.sort_by_key(|(m, _)| std::cmp::Reverse(m.received_at));
    let ids = found.iter().map(|(m, _)| m.id.as_str()).collect();
    let item = |(m, reasons): (&Message, _)| {
        let item = read_item(mailbox, sorter.known, m, None, &[]);
        // She may have called spam what the rules still suspect.
        let search = item.search.clone().filter(|_| sorter.known.signs(m).is_empty());
        ReadItem { reasons, can_mark: !mailbox.people.know(&m.from_email), can_say_not_spam: true, can_trash: true, search, ..item }
    };
    let items = found.into_iter().map(item).collect();
    (one_per_sender(items), ids)
}

/// The mail outside Spam that this rule lists. It has to be among those in `mailbox`.
pub(crate) fn listed_by<'a>(mailbox: &'a Mailbox, rule: &CustomRule, now: DateTime<Utc>) -> Vec<&'a Message> {
    let only = [rule.clone()].into();
    let matches = |m: &Message| always::ads_rule(m, &only, false).is_some() || always::why(m, &only).is_some_and(|a| a.rule.is_some());
    let messages: Vec<&Message> = mailbox.messages.iter().filter(|m| !m.spam).collect();
    let (senders, known) = (Senders::new(&messages), Known::new(&mailbox.messages, &mailbox.people, now));
    let sorter = Sorter::new(mailbox, &messages, &known, &senders, habits_since(&messages, now));
    messages.iter().copied().filter(|m| matches(m) && sorter.place(m).item.rule.as_ref() == Some(&rule.name)).collect()
}

/// Mail that an AI model may be told about in her mail history: from a confirmed address
/// that isn't hers, and nothing that may be a scam, spam or an attempt to steer an AI.
/// The text of old mail was never read, so a scam in it may go unnoticed.
pub(crate) fn fit_to_describe(mailbox: &Mailbox, now: DateTime<Utc>) -> Vec<&Message> {
    let messages: Vec<&Message> = mailbox.messages.iter().filter(|m| !m.spam).collect();
    let (senders, known) = (Senders::new(&messages), Known::new(&mailbox.messages, &mailbox.people, now));
    let sorter = Sorter::new(mailbox, &messages, &known, &senders, habits_since(&messages, now));
    let spam_signs = SpamSigns::new(&sorter, &messages, now);
    let is_fit = |m: &Message| {
        let aimed_at_ai = m.hidden_text || m.body.as_ref().is_some_and(|b| b.aimed_at_ai);
        let plain = !m.from_email.is_empty() && clean_address(&m.from_email) == m.from_email && !mailbox.people.own.contains(&m.from_email);
        let unwanted = m.flag.as_ref().is_some_and(Flag::is_unwanted) || m.listed_site.is_some() || sender_is_spam(&mailbox.people, m);
        m.auth == Auth::Pass && plain && !aimed_at_ai && !unwanted && sorter.place(m).place != Place::Suspicious && spam_signs.reasons(m).is_none()
    };
    messages.iter().copied().filter(|m| is_fit(m)).collect()
}

/// Who a sender's history belongs to: the whole domain, or just the address
/// where anyone can have one.
fn organization(email: &str) -> &str {
    domain_of(email).filter(|d| !PERSONAL_PROVIDERS.contains(d)).unwrap_or(email)
}

fn how_known(people: &People, email: &str) -> &'static str {
    if people.contacts.contains(email) {
        "In your contacts"
    } else if people.written_to.contains(email) {
        "You've written to this address before"
    } else {
        "You marked this sender as known"
    }
}

fn flag_reason(m: &Message) -> Option<String> {
    m.flag.as_ref().map(|flag| match flag {
        Flag::Scam => "You flagged this as a scam".to_string(),
        Flag::Spam => "You flagged this as spam".to_string(),
        Flag::Other { note } => format!("You noted: {note}"),
    })
}

/// What she said that an AI model should know. What she flagged as a scam or spam isn't
/// here, because no model reads that. What she said about a sender counts only for
/// confirmed mail, or a forger could profit from it.
fn owner_says(m: &Message, people: &People) -> Option<String> {
    let mut said = Vec::new();
    if m.cleared {
        said.push("This message is real".to_string());
    }
    if let Some(Flag::Other { note }) = &m.flag {
        said.push(format!("About this message: {note}"));
    } else if m.auth == Auth::Pass {
        if let Some(Flag::Other { note }) = people.flagged.get(&m.from_email) {
            said.push(format!("About earlier mail from this address: {note}"));
        }
    }
    if !m.cleared && m.auth == Auth::Pass && people.not_scam.contains(&m.from_email) {
        said.push("Earlier mail from this address was real".to_string());
    }
    (!said.is_empty()).then(|| said.join(". "))
}

fn evidence(mailbox: &Mailbox, known: &Known, m: &Message, signs: &[Sign]) -> Evidence {
    let host = m.from_email.rsplit('@').next().unwrap_or("");
    let (count, since) = known.opened_before(m);
    Evidence {
        check: m.auth,
        known: mailbox.people.know(&m.from_email).then(|| how_known(&mailbox.people, &m.from_email).to_string()),
        company: companies::owner(host).filter(|_| m.auth == Auth::Pass).map(str::to_string),
        earlier: count,
        since,
        answers_go_to: (!m.reply_to.is_empty() && domain_of(&m.reply_to) != domain_of(&m.from_email)).then(|| m.reply_to.clone()),
        owner_says: owner_says(m, &mailbox.people),
        noticed: signs.iter().map(|s| s.reason().to_string()).collect(),
    }
}

fn read_item(mailbox: &Mailbox, known: &Known, m: &Message, reason: Option<String>, signs: &[Sign]) -> ReadItem {
    let web_address = web::address(mailbox, m);
    let cleared = m.cleared.then(|| "You said this is real".to_string());
    // One flag must not turn her own contacts into strangers.
    let flag_covers_sender = m.auth == Auth::Pass && !mailbox.people.has_contact_with(&m.from_email) && !mailbox.people.own.contains(&m.from_email);
    ReadItem {
        account: String::new(),
        id: web_address.is_some().then(|| m.id.clone()),
        web_address,
        from_name: m.from_name.clone(),
        from_email: m.from_email.clone(),
        subject: m.subject.clone(),
        preview: m.preview.clone(),
        received_at: m.received_at,
        places: m.places.clone(),
        reasons: reason.into_iter().chain(flag_reason(m)).chain(cleared).chain(signs.iter().map(|s| s.reason().to_string())).collect(),
        confirmed: m.auth == Auth::Pass,
        contact: mailbox.people.contacts.contains(&m.from_email),
        can_mark: false,
        can_clear: false,
        clears_sender: false,
        cleared: m.cleared,
        can_say_real: false,
        flag: m.flag.clone(),
        // Scams also come through real companies, such as fake invoices sent with PayPal.
        scam_covers_sender: flag_covers_sender && !companies::is_theirs(m.from_email.rsplit('@').next().unwrap_or("")) && !known.has_history(m),
        flag_covers_sender,
        scam_sites: known.scam_sites(m),
        can_say_not_spam: false,
        set_aside: m.set_aside.clone(),
        can_set_aside: false,
        can_file: false,
        can_trash: false,
        can_rescue: false,
        search: search_for(&m.from_email).filter(|_| m.auth == Auth::Pass),
        destinations: Vec::new(),
        last_topic: None,
        // Text in passing says little, so only the subject counts.
        topic: topic_in(m, &m.subject),
        theme: m.theme.clone(),
        personal: false,
        always: false,
        rule: None,
        more: Vec::new(),
        sites: Vec::new(),
        linked: Vec::new(),
        check_next: None,
        site_checks: Vec::new(),
        sender: evidence(mailbox, known, m, signs),
        // Whatever she said about the message, it may still try to instruct a model.
        aimed_at_ai: m.hidden_text || m.body.as_ref().is_some_and(|b| b.aimed_at_ai),
        ai: None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::custom_rules::{RuleList, Rules};

    pub(crate) fn now() -> DateTime<Utc> {
        "2026-12-24T12:00:00Z".parse().unwrap()
    }

    fn promo(email: &str, days: i64) -> Message {
        Message {
            id: format!("{}{days}", email.replace(|c: char| !c.is_ascii_alphanumeric(), "")),
            from_name: "Shop".into(),
            from_email: email.into(),
            subject: "Big sale, order now".into(),
            preview: "Statement necklaces are first in line".into(),
            received_at: now() - Duration::days(days),
            unread: false, // she opens everything
            pinned: false,
            answered: false,
            bulk: true,
            ..Default::default()
        }
    }

    fn mailbox(messages: Vec<Message>) -> Mailbox {
        Mailbox { total: messages.len(), messages, ..Default::default() }
    }

    /// `kept` older messages, plus daily mail for 30 days of which the first
    /// `deleted` of every 10 are in Trash.
    fn sender(email: &str, kept: i64, deleted: i64) -> Vec<Message> {
        let mut v: Vec<_> = (0..kept).map(|i| promo(email, 40 + i)).collect();
        v.extend((0..30).map(|i| Message { trashed: i % 10 < deleted, ..promo(email, i) }));
        v
    }

    const A: &str = "a@shop.example";

    #[test]
    fn what_she_deletes_is_suggested_even_though_it_was_opened() {
        let r = analyze(&mailbox(sender(A, 10, 9)), now(), false);
        let g = &r.delete_groups[0];
        assert_eq!(g.basis, Basis::Usually);
        assert!(g.deleted >= 24 && g.arrived <= 30, "{}/{}", g.deleted, g.arrived);
        // 10 old ones plus the day 19 and 29 leftovers; never the trashed ones.
        assert_eq!(g.count, 12);
        assert_eq!(r.rules[0].action, RuleAction::Trash);
        assert_eq!(r.scanned, 13);
    }

    #[test]
    fn older_kept_mail_does_not_hide_a_deleting_habit() {
        // Trash was emptied, so only the last month of deletions is visible.
        let r = analyze(&mailbox(sender(A, 300, 9)), now(), false);
        assert_eq!(r.delete_groups[0].basis, Basis::Usually);
    }

    #[test]
    fn mail_she_keeps_is_a_question_only_when_there_is_a_lot() {
        let mut msgs = sender(A, 0, 9); // gives Trash enough to measure
        msgs.extend(sender("few@list.example", 2, 0).into_iter().step_by(3));
        msgs.extend(sender("many@list.example", 40, 0));
        let r = analyze(&mailbox(msgs), now(), false);
        let basis = |e: &str| r.delete_groups.iter().find(|g| g.from_email == e).map(|g| g.basis);
        assert_eq!(basis("few@list.example"), None);
        assert_eq!(basis("many@list.example"), Some(Basis::Volume));
        assert!(r.rules.iter().all(|x| x.basis != Basis::Volume || x.action == RuleAction::Folder));
    }

    #[test]
    fn deleting_everything_promptly_still_earns_a_rule() {
        let r = analyze(&mailbox(sender(A, 0, 10)), now(), false);
        assert!(r.delete_groups.is_empty());
        assert_eq!(r.rules[0].action, RuleAction::Trash);
    }

    #[test]
    fn nearly_empty_trash_is_explained_not_guessed_from() {
        let mut msgs: Vec<_> = (0..10).map(|i| promo(A, 20 + i)).collect();
        msgs.iter_mut().take(9).for_each(|m| m.trashed = true);
        let r = analyze(&mailbox(msgs), now(), false);
        assert!(r.habits_since.is_none() && r.delete_groups.is_empty());
        assert!(r.notices[0].contains("only 9 messages"));
    }

    #[test]
    fn known_people_and_government_are_never_suggested() {
        let empty = |mb: &Mailbox| {
            let r = analyze(mb, now(), false);
            r.delete_groups.is_empty() && r.rules.is_empty()
        };
        let mut mb = mailbox(sender(A, 10, 9));
        assert!(!empty(&mb));
        mb.people.contacts.insert(A.into());
        assert!(empty(&mb));
        let mut mb = mailbox(sender(A, 10, 9));
        mb.people.written_to.insert(A.into());
        assert!(empty(&mb));
        assert!(empty(&mailbox(sender("news@ssa.gov", 10, 9))));
    }

    #[test]
    fn each_protection_holds_its_message_back() {
        let changes: [fn(&mut Message); 6] = [
            |m| m.pinned = true,
            |m| m.answered = true,
            |m| m.bulk = false,
            |m| m.filed = true,
            |m| m.subject = "Your statement is ready".into(),
            |m| m.preview = "Reminder: dental appointment Tuesday".into(),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut msgs = sender(A, 10, 9);
            change(&mut msgs[4]);
            let r = analyze(&mailbox(msgs), now(), false);
            // The other held message is the one from day 9, which is recent.
            assert_eq!((r.delete_groups[0].count, r.delete_groups[0].held_back), (11, 2), "change {i}");
            assert_eq!(r.rules[0].action, RuleAction::Folder, "change {i}");
        }
    }

    #[test]
    fn important_mail_in_trash_still_blocks_a_trash_rule() {
        let mut msgs = sender(A, 10, 9);
        msgs.iter_mut().find(|m| m.trashed).unwrap().subject = "Your order has shipped".into();
        assert_eq!(analyze(&mailbox(msgs), now(), false).rules[0].action, RuleAction::Folder);
    }

    #[test]
    fn a_folder_is_named_when_most_of_the_senders_mail_is_there() {
        let folder_with = |here: usize, kept: usize, known: bool| {
            let msgs = (0..kept).map(|i| Message { filed: i < here, folders: if i < here { vec!["g".into()] } else { vec![] }, ..promo(A, i as i64) });
            let deleted = (0..12).map(|i| Message { trashed: true, ..promo(A, i) });
            let folders = if known { vec![KnownFolder { id: "g".into(), path: "Garden".into() }] } else { vec![] };
            let r = analyze(&Mailbox { folders, ..mailbox(msgs.chain(deleted).collect()) }, now(), false);
            assert!(r.rules.iter().all(|rule| rule.action == RuleAction::Folder), "{here} of {kept}");
            r.rules.first().expect("a filter to suggest").folder.clone().map(|f| f.path)
        };
        assert_eq!(folder_with(12, 20, true).as_deref(), Some("Garden"));
        assert_eq!(folder_with(10, 20, true), None, "only half");
        assert_eq!(folder_with(12, 20, false), None, "a folder that is gone");
    }

    /// The search is pasted into the mail service to make a rule, so a sender
    /// must not be able to widen it to other people's mail.
    #[test]
    fn an_address_that_could_change_a_search_gets_no_rule() {
        for hostile in ["\"x or from:bank\"@evil.example", "a@evil.example or from:bank.example", "{a b}@evil.example"] {
            let r = analyze(&mailbox(sender(hostile, 0, 10)), now(), false);
            assert!(r.rules.is_empty(), "{:?}", r.rules[0].search);
        }
    }

    #[test]
    fn a_shortened_reading_list_says_so() {
        let strangers = |n: i64| {
            let unread = |i| Message { bulk: false, unread: true, ..promo(&format!("s{i}@x.example"), 1) };
            analyze(&mailbox((0..n).map(unread).collect()), now(), false)
        };
        let says_so = |r: &Report| r.notices.iter().any(|n| n.contains("Showing 200 of 230"));
        assert!(says_so(&strangers(230)));
        assert_eq!(strangers(230).read_check.len(), 200);
        assert!(!strangers(200).notices.iter().any(|n| n.contains("Showing")));
    }

    fn unmarked(m: Message) -> Message {
        Message { bulk: false, unread: true, ..m }
    }
    fn listed(r: &Report) -> Vec<&str> {
        r.read_check.iter().map(|i| i.from_email.as_str()).collect()
    }

    /// Where each listed message is, with its topic.
    fn placed(r: &Report) -> Vec<(&'static str, Option<&'static str>)> {
        [("known", &r.read_known), ("urgent", &r.read_urgent), ("service", &r.read_services), ("check", &r.read_check), ("scam", &r.read_suspicious), ("spam", &r.likely_spam)]
            .into_iter()
            .flat_map(|(list, items)| items.iter().map(move |i| (list, i.topic)))
            .collect()
    }

    #[test]
    fn advertising_without_a_list_marker_is_still_list_mail() {
        let ads = sender("info@shop.example", 30, 0).into_iter().map(unmarked).collect();
        let r = analyze(&mailbox(ads), now(), false);
        assert_eq!(r.delete_groups.first().map(|g| g.basis), Some(Basis::Volume));
        assert!(r.read_check.is_empty());
    }

    #[test]
    fn a_person_who_writes_often_is_not_list_mail() {
        let letters = sender("maria@studio.example", 30, 0).into_iter().map(unmarked).collect();
        let r = analyze(&mailbox(letters), now(), false);
        assert!(r.delete_groups.is_empty() && r.rules.is_empty());
        assert_eq!(listed(&r)[0], "maria@studio.example");
    }

    #[test]
    fn an_important_word_only_in_a_list_preview_protects_without_listing() {
        let with = |change: fn(&mut Message)| {
            let mut msgs = sender("info@shop.example", 30, 0);
            msgs.iter_mut().for_each(|m| m.unread = true);
            change(msgs.iter_mut().find(|m| now() - m.received_at == Duration::days(20)).unwrap());
            let r = analyze(&mailbox(msgs), now(), false);
            (r.read_check.len(), r.delete_groups[0].held_reasons.concat().contains("insurance"))
        };
        assert_eq!(with(|m| m.preview = "Save on insurance".into()), (0, true));
        assert_eq!(with(|m| m.subject = "Your insurance".into()), (1, true));
    }

    /// Unread mail from a bank's alert address, after 60 earlier messages she opened.
    fn bank_alert(changes: &[fn(&mut Message)]) -> Report {
        const BANK: &str = "alerts@bank.example";
        let earlier = (0..60).map(|i| Message { bulk: false, auth: Auth::Pass, subject: "Hello".into(), ..promo(BANK, 40 + i) });
        let mut alert = Message { auth: Auth::Pass, subject: "Did you make this purchase?".into(), preview: "Tell us in our app.".into(), ..unmarked(promo(BANK, 1)) };
        changes.iter().for_each(|change| change(&mut alert));
        analyze(&mailbox(earlier.chain([alert]).collect()), now(), false)
    }

    #[test]
    fn a_card_alert_from_an_automated_address_is_listed() {
        let r = bank_alert(&[]);
        assert_eq!(placed(&r), [("urgent", Some(CRITICAL))]);
        assert_eq!(placed(&bank_alert(&[|m| m.subject = "Hello".into()])), [], "nothing says it matters");
    }

    #[test]
    fn a_delivery_update_that_also_needs_her_is_listed() {
        let r = bank_alert(&[|m| (m.subject, m.preview) = ("Hello".into(), "The payment for your order was declined.".into())]);
        assert_eq!(placed(&r), [("urgent", Some(CRITICAL))]);
        let r = bank_alert(&[|m| (m.subject, m.preview) = ("Hello".into(), "Action needed: your package is held.".into())]);
        assert_eq!(placed(&r), [("service", Some("an account or password"))]);
    }

    #[test]
    fn the_first_lines_count_only_in_confirmed_mail_that_is_not_marked_as_a_list() {
        fn vague(m: &mut Message) {
            m.subject = "A message about your card".into();
            m.preview = "A payment was declined.".into();
        }
        assert_eq!(placed(&bank_alert(&[vague])), [("urgent", Some(CRITICAL))]);
        let others: [fn(&mut Message); 6] = [
            |m| m.preview = "Your package is on its way.".into(),
            |m| m.bulk = true,
            |m| m.auth = Auth::Missing,
            |m| m.auth = Auth::Untrusted,
            |m| m.auth = Auth::Unclear,
            |m| m.auth = Auth::Fail,
        ];
        for (i, change) in others.iter().enumerate() {
            let r = bank_alert(&[vague, *change]);
            assert!(placed(&r).is_empty(), "case {i}");
        }
    }

    #[test]
    fn critical_events_are_told_from_ordinary_notices() {
        let critical = |subject: &str| is_critical(&Message { subject: subject.into(), ..Default::default() });
        for subject in [
            "Unexpected login to your account", "New sign-in from Chrome", "Suspicious log in attempt", "Your password was changed", "Reset your password",
            "Your card ending in 1234 has been locked", "We've temporarily suspended your account", "Card declined", "Suspected fraud on your account",
            "Critical vulnerability in your server", "[site] High severity vulnerability found", "Your API key was exposed", "Notice of data breach",
        ] {
            assert!(critical(subject), "{subject}");
        }
        for subject in [
            "Your verification code is 123456", "Your statement is ready", "Action required: update your address", "Your account is ready", "Your new card is on its way",
            "Unlocked: a new savings account", "Save on a new device", "Your password expires in 30 days", "High demand for flights",
        ] {
            assert!(!critical(subject), "{subject}");
        }
        let written_up = |from: &str| is_critical(&Message { subject: "Critical vulnerability in a popular library".into(), bulk: true, ..promo(from, 1) });
        assert!(written_up("notifications@host.example") && !written_up("weekly@security-news.example"));
    }

    #[test]
    fn an_alert_is_put_first_only_if_its_sender_checks_out() {
        const PASS: Auth = Auth::Pass;
        let alert = |from: &str, auth| Message { auth, subject: "Unexpected login to your account".into(), preview: String::new(), ..unmarked(promo(from, 1)) };
        let place = |m: Message, earlier: i64, contact: bool| {
            let kept = (0..earlier).map(|i| Message { auth: PASS, ..promo(&m.from_email, 40 + i) }).collect::<Vec<_>>();
            let mut mb = mailbox(kept);
            if contact {
                mb.people.contacts.insert(m.from_email.clone());
            }
            mb.messages.push(m);
            placed(&analyze(&mb, now(), false)).first().map(|(list, _)| *list)
        };
        const HOST: &str = "support@host.example";
        assert_eq!(place(alert(HOST, PASS), 3, false), Some("urgent"), "a history");
        assert_eq!(place(alert(HOST, PASS), 0, true), Some("urgent"), "a contact");
        assert_eq!(place(alert("no-reply@accounts.google.com", PASS), 0, false), Some("urgent"), "a listed company");
        assert_eq!(place(alert("no-reply@ssa.gov", PASS), 0, false), Some("urgent"), "a government office");

        assert_eq!(place(alert(HOST, PASS), 0, false), Some("check"), "a stranger");
        assert_eq!(place(alert(HOST, PASS), 2, false), Some("check"), "too little history");
        assert_eq!(place(alert(HOST, Auth::Missing), 3, false), Some("check"), "not confirmed");
        assert_eq!(place(alert(HOST, Auth::Missing), 0, true), Some("check"), "a contact, not confirmed");
        assert_eq!(place(alert(HOST, Auth::Fail), 0, true), Some("scam"), "forged");
        assert_eq!(place(alert("maria@host.example", PASS), 3, false), Some("check"), "a person at a company she uses");
        assert_eq!(place(alert(FRIEND, PASS), 0, true), Some("known"), "a friend");
        assert_eq!(place(Message { cleared: true, ..alert(HOST, PASS) }, 3, false), Some("check"), "once suspected");
        let tricky = Message { body: Some(Body { aimed_at_ai: true, ..Default::default() }), ..alert(HOST, PASS) };
        assert_eq!(place(tricky.clone(), 3, false), Some("check"), "instructs an AI");
        assert_eq!(place(tricky, 0, true), Some("check"), "a contact who instructs an AI");
        let phishing = Message { body: Some(Body { password_box: true, ..Default::default() }), ..alert(HOST, PASS) };
        assert_eq!(place(phishing, 3, false), Some("scam"), "asks for a password");
    }

    #[test]
    fn organizations_are_kept_apart_from_people() {
        let mail = |from: &str| Message { auth: Auth::Pass, unread: true, subject: "Your receipt".into(), preview: String::new(), ..promo(from, 1) };
        let letter = |from: &str| Message { bulk: false, subject: "Dinner".into(), ..mail(from) };
        let place = |m: Message, know: fn(&mut People, String) -> bool| {
            let mut mb = mailbox(vec![m.clone()]);
            know(&mut mb.people, m.from_email);
            placed(&analyze(&mb, now(), false)).first().map(|(list, _)| *list)
        };
        let contact: fn(&mut People, String) -> bool = |p, e| p.contacts.insert(e);
        let written: fn(&mut People, String) -> bool = |p, e| p.written_to.insert(e);
        let marked: fn(&mut People, String) -> bool = |p, e| p.marked.insert(e);
        for know in [contact, written, marked] {
            assert_eq!(place(mail("billing@host.example"), know), Some("service"));
            assert_eq!(place(letter(FRIEND), know), Some("known"));
            assert_eq!(place(mail("ann@gmail.com"), know), Some("known"), "a list at a personal provider");
        }
        assert_eq!(place(mail(FRIEND), contact), Some("known"), "a contact who writes through a list");
        assert_eq!(place(mail("host@host.example"), marked), Some("service"), "a company marked as known");
    }

    #[test]
    fn a_newsletter_in_her_contacts_that_she_deletes_is_not_a_person() {
        const LETTER: &str = "access@paper.example";
        let place = |from: &str, deleted: i64, change: fn(&mut Mailbox)| {
            let newest = Message { auth: Auth::Pass, unread: true, ..promo(from, 0) };
            // Someone else's mail in Trash shows since when deletions can be counted.
            let mut mb = mailbox([sender(from, 10, deleted), sender("other@shop.example", 0, 10), vec![newest]].concat());
            mb.people.contacts.insert(from.into());
            change(&mut mb);
            let r = analyze(&mb, now(), false);
            assert!(r.delete_groups.iter().all(|g| g.from_email != from), "contacts stay protected");
            placed(&r)[0].0
        };
        assert_eq!(place(LETTER, 9, |_| ()), "service");
        assert_eq!(place(LETTER, 3, |_| ()), "known", "she keeps most of it");
        assert_eq!(place("ann@gmail.com", 9, |_| ()), "known", "a personal provider");
        assert_eq!(place(LETTER, 9, |mb| mb.messages[0].bulk = false), "known", "one message that isn't list mail");
        assert_eq!(place(LETTER, 9, |mb| mb.messages[0].answered = true), "known", "she answered once");
        assert_eq!(place(LETTER, 9, |mb| (mb.messages[0].filed, mb.messages[1].pinned) = (true, true)), "service", "she saved two articles");
        assert_eq!(place(LETTER, 9, |mb| { mb.people.written_to.insert(LETTER.into()); }), "known", "she wrote to it");
    }

    #[test]
    fn a_service_needs_a_history_and_no_sign() {
        let with = |earlier: i64, change: fn(&mut Message)| {
            let mut bill = Message { auth: Auth::Pass, subject: "Your receipt".into(), preview: String::new(), ..unmarked(promo("billing@host.example", 1)) };
            change(&mut bill);
            let kept = (0..earlier).map(|i| Message { auth: Auth::Pass, ..promo("news@host.example", 40 + i) });
            analyze(&mailbox(kept.chain([bill]).collect()), now(), false)
        };
        let r = with(3, |_| ());
        assert_eq!(placed(&r), [("service", Some("a bill, payment or bank account"))]);
        assert_eq!(r.read_services[0].reasons, ["May be about a bill, payment or bank account", HISTORY]);
        assert!(r.read_services[0].can_mark && r.read_services[0].can_file && r.read_services[0].can_set_aside);
        let place = |r: Report| placed(&r)[0].0;
        assert_eq!(place(with(2, |_| ())), "check", "too little history");
        assert_eq!(place(with(3, |m| m.auth = Auth::Missing)), "check", "not confirmed");
        assert_eq!(place(with(3, |m| m.hidden_text = true)), "check", "one sign");
        assert_eq!(place(with(3, |m| m.from_email = "maria@host.example".into())), "check", "a person there");
        let done = with(3, |m| m.set_aside = Some(SetAside::Done));
        assert!(done.read_services.is_empty() && done.set_aside.len() == 1);
    }

    #[test]
    fn contacts_are_the_last_to_be_left_out() {
        let mut messages: Vec<_> = (0..MAX_REVIEW_ITEMS).map(|i| Message { id: i.to_string(), ..unmarked(promo("bo@home.example", 1)) }).collect();
        messages.push(Message { received_at: now() - Duration::days(30), ..from_friend() });
        let mut mb = knowing_friend(messages);
        mb.people.written_to.insert("bo@home.example".into());
        let r = analyze(&mb, now(), false);
        assert_eq!((r.read_known.len(), r.read_known[0].contact, r.read_known[1].contact), (MAX_REVIEW_ITEMS, true, false));
    }

    #[test]
    fn the_careful_list_shows_every_message_with_personal_mail_first() {
        let bill = |days| Message { unread: true, subject: format!("Invoice {days}"), ..promo("billing@shop.example", days) };
        let letter = |email: &str, days| unmarked(promo(email, days));
        let warned = Message { reply_to: "x@elsewhere.example".into(), ..letter("ann@home.example", 4) };
        let r = analyze(&mailbox(vec![bill(1), bill(2), bill(3), letter("ann@home.example", 2), letter("ann@home.example", 3), warned]), now(), false);
        assert_eq!(listed(&r), [["ann@home.example"; 3], ["billing@shop.example"; 3]].concat());
        assert!(r.read_check.iter().all(|i| i.more.is_empty()));
        let topics: Vec<_> = r.read_check.iter().map(|i| i.topic).collect();
        assert_eq!(topics, [[None; 3], [Some("a bill, payment or bank account"); 3]].concat());
    }

    #[test]
    fn setting_a_message_aside_brings_up_one_that_did_not_fit() {
        let mut msgs: Vec<_> = (0..201).map(|i| unmarked(promo(&format!("s{i}@x.example"), 1))).collect();
        let ids = |r: &Report| r.read_check.iter().map(|i| i.id.clone().unwrap()).collect::<HashSet<_>>();
        msgs.iter_mut().for_each(|m| m.thread_id = "T1".into());
        let before = ids(&analyze(&knowing_friend(msgs.clone()), now(), false));
        let done = msgs.iter_mut().find(|m| before.contains(&m.id)).unwrap();
        done.set_aside = Some(SetAside::Done);
        let done = done.id.clone();
        let r = analyze(&knowing_friend(msgs), now(), false);
        let after = ids(&r);
        assert!(after.len() == 200 && !after.contains(&done) && after.difference(&before).count() == 1);
        assert_eq!(r.set_aside[0].id.as_ref(), Some(&done));
        assert!(!r.notices.iter().any(|n| n.contains("Showing")));
    }

    #[test]
    fn every_kind_of_real_mail_can_be_set_aside_but_a_possible_scam_cannot() {
        let done = |m: Message| Message { set_aside: Some(SetAside::Done), ..m };
        let in_spam = Message { spam: true, body: Some(Body::default()), ..from_friend() };
        let stranger = unmarked(promo(A, 1));
        let r = analyze(&knowing_friend([from_friend(), in_spam, stranger].map(done).into()), now(), false);
        assert_eq!((r.set_aside.len(), r.read_known.len(), r.spam_rescues.len(), r.read_check.len()), (3, 0, 0, 0));
        assert!(r.set_aside.iter().all(|i| i.can_set_aside));

        let scam = done(Message { auth: Auth::Fail, ..from_friend() });
        let r = analyze(&knowing_friend(vec![scam]), now(), false);
        assert_eq!((r.read_suspicious.len(), r.set_aside.len()), (1, 0));
        assert!(!r.read_suspicious[0].can_set_aside);
    }

    #[test]
    fn only_ads_can_go_to_trash_and_only_mail_in_spam_can_be_rescued() {
        let new = Message { id: "new".into(), unread: true, auth: Auth::Pass, can_unsubscribe: true, body: Some(Body::default()), thread_id: "T1".into(), ..promo(A, 1) };
        let flagged = Message { id: "flagged".into(), flag: Some(Flag::Spam), ..new.clone() };
        let by_rule = Message { id: "ruled".into(), subject: "Double points".into(), from_email: "b@shop.example".into(), ..new.clone() };
        let in_spam = Message { spam: true, body: Some(Body::default()), ..from_friend() };
        let scam = Message { auth: Auth::Fail, ..from_friend() };
        let report = |moved: bool| {
            let change: crate::filing::Move = serde_json::from_str(r#"{"from":["in"],"to":"tr"}"#).unwrap();
            let state = moved.then(|| SetAside::Filed { path: "Trash".into(), change });
            let messages = [new.clone(), flagged.clone(), by_rule.clone(), in_spam.clone()].map(|m| Message { set_aside: state.clone(), ..m });
            let mut mailbox = knowing_friend([messages.to_vec(), vec![from_friend(), scam.clone()]].concat());
            mailbox.people.rules.insert(CustomRule { name: "Points".into(), words: vec!["double points".into()], from: Vec::new(), themes: Vec::new(), list: RuleList::Ads });
            analyze(&mailbox, now(), false)
        };
        let r = report(false);
        let ads = [&r.new_list_mail, &r.likely_spam, &r.ads_by_rule];
        assert!(ads.iter().all(|list| list.len() == 1 && list[0].can_trash && !list[0].can_rescue), "{:?}", ads.map(Vec::len));
        assert!(r.spam_rescues[0].can_rescue && !r.spam_rescues[0].can_trash);
        for item in [&r.read_known[0], &r.read_suspicious[0]] {
            assert!(!item.can_trash && !item.can_rescue);
        }

        // Once moved, it can be put back until the next check.
        let r = report(true);
        assert_eq!((r.set_aside.len(), r.new_list_mail.len() + r.likely_spam.len() + r.ads_by_rule.len() + r.spam_rescues.len()), (4, 0));
        assert!(r.set_aside.iter().all(|i| i.can_set_aside));
    }

    #[test]
    fn a_filter_is_only_offered_for_an_address_that_isnt_forged() {
        let search = |auth, email: &str| {
            let m = Message { unread: true, auth, can_unsubscribe: true, body: Some(Body::default()), ..promo(email, 1) };
            let r = analyze(&knowing_friend(vec![m]), now(), false);
            [r.new_list_mail, r.read_unverified, r.read_check, r.likely_spam].concat()[0].search.clone()
        };
        assert_eq!(search(Auth::Pass, A).as_deref(), Some("from:a@shop.example"));
        assert_eq!(search(Auth::Unclear, A), None);
        assert_eq!(search(Auth::Pass, "a@shop.example or to:me"), None, "it would find more");
        let r = analyze(&knowing_friend(vec![Message { auth: Auth::Fail, ..from_friend() }]), now(), false);
        assert_eq!(r.read_suspicious[0].search, None);
    }

    #[test]
    fn an_unconfirmed_message_does_not_hide_under_a_confirmed_one() {
        let offers = [Auth::Pass, Auth::Unclear, Auth::Pass].map(|auth| Message { auth, ..offer() });
        let r = analyze(&knowing_friend([offers.to_vec(), older()].concat()), now(), false);
        let shown: Vec<_> = r.likely_spam.iter().map(|i| (i.confirmed, i.more.len())).collect();
        assert_eq!(shown, [(true, 1), (false, 0)]);
    }

    #[test]
    fn a_marked_sender_is_known_only_when_confirmed() {
        let with = |auth, bulk| {
            let mut mb = mailbox(vec![Message { auth, bulk, ..unmarked(promo(A, 1)) }]);
            mb.people.marked.insert(A.into());
            analyze(&mb, now(), false)
        };
        let known = with(Auth::Pass, false);
        assert_eq!(known.read_known[0].reasons, ["You marked this sender as known"]);
        for auth in [Auth::Missing, Auth::Untrusted, Auth::Unclear] {
            let r = with(auth, false);
            assert!(r.read_known.is_empty(), "{auth:?}");
            assert!(r.read_check[0].reasons[0].contains("Someone could be using their address"), "{auth:?}");
            assert!(!r.read_check[0].can_mark, "already marked");
        }
        assert_eq!(with(Auth::Fail, false).read_suspicious.len(), 1);
        assert_eq!(with(Auth::Fail, true).read_check.len(), 1);
    }

    #[test]
    fn a_marked_sender_is_never_suggested_for_deletion() {
        let mut mb = mailbox(sender(A, 10, 9));
        mb.people.marked.insert(A.into());
        let r = analyze(&mb, now(), false);
        assert!(r.delete_groups.is_empty() && r.rules.is_empty());
    }

    #[test]
    fn only_the_careful_list_offers_to_mark_a_sender() {
        let scam = Message { auth: Auth::Fail, reply_to: "x@elsewhere.example".into(), ..unmarked(promo("b@scam.example", 1)) };
        let r = analyze(&knowing_friend(vec![unmarked(promo(A, 1)), scam, from_friend()]), now(), false);
        assert!(r.read_check[0].can_mark);
        assert!(!r.read_suspicious[0].can_mark && !r.read_known[0].can_mark);
    }

    #[test]
    fn missing_sender_is_ignored() {
        let r = analyze(&mailbox(sender("", 10, 9)), now(), false);
        assert!(r.delete_groups.is_empty() && r.rules.is_empty());
    }

    #[test]
    fn sensitive_words_match_whole_words_only() {
        let mut m = promo("a@shop.example", 1);
        m.subject = "Indeed, the first border sale".into();
        assert_eq!(sensitive_topic(&m), None);
        m.subject = "Form W-2 is here".into();
        assert!(sensitive_topic(&m).is_some());
    }

    #[test]
    fn scam_using_a_contacts_name_is_not_treated_as_that_contact() {
        let mut scam = promo("nora@pay-now.example", 1);
        scam.from_name = "Nora Whitfield".into();
        scam.subject = "Urgent security alert".into();
        scam.bulk = false;
        scam.unread = true;
        let mut mb = mailbox(vec![scam]);
        mb.people.contacts.insert("nora@family.example".into());
        let r = analyze(&mb, now(), false);
        assert!(r.read_known.is_empty());
        assert_eq!(r.read_check.len(), 1);
    }

    pub(crate) const FRIEND: &str = "nora@family.example";

    fn from_friend() -> Message {
        Message { subject: "Dinner".into(), preview: String::new(), bulk: false, unread: true, auth: Auth::Pass, thread_id: "T1".into(), ..promo(FRIEND, 1) }
    }
    fn knowing_friend(messages: Vec<Message>) -> Mailbox {
        let mut mb = mailbox(messages);
        mb.web_account = "u1".into();
        mb.people.contacts.insert(FRIEND.into());
        mb
    }

    #[test]
    fn a_forged_contact_is_never_listed_as_known() {
        let sizes = |m: Message| {
            let r = analyze(&knowing_friend(vec![m]), now(), false);
            (r.read_known.len(), r.read_check.len(), r.read_suspicious.len())
        };
        let forged = Message { auth: Auth::Fail, ..from_friend() };
        assert_eq!(sizes(forged.clone()), (0, 0, 1));
        // Posing as a mailing list only gets it as far as "look carefully".
        assert_eq!(sizes(Message { bulk: true, ..forged }), (0, 1, 0));
        // No recorded check is normal for some real mail.
        assert_eq!(sizes(Message { auth: Auth::Missing, ..from_friend() }), (1, 0, 0));
    }

    #[test]
    fn one_weak_sign_adds_a_reason_without_moving_the_message() {
        let m = Message { reply_to: "x@elsewhere.example".into(), ..from_friend() };
        let r = analyze(&knowing_friend(vec![m]), now(), false);
        assert_eq!(r.read_known[0].reasons, ["In your contacts", Sign::ReplyElsewhere.reason()]);
    }

    #[test]
    fn spam_changes_nothing_but_its_own_list() {
        let base = [sender(A, 10, 9), sender("many@list.example", 40, 0), vec![from_friend()]].concat();
        let before = analyze(&knowing_friend(base.clone()), now(), false);
        let mut with_spam = base;
        let spam = [sender(A, 40, 0), sender("junk@list.example", 40, 9), vec![from_friend(); 5]].concat();
        with_spam.extend(spam.into_iter().map(|m| Message { spam: true, trashed: false, unread: true, body: Some(Body::default()), ..m }));
        let mut after = analyze(&knowing_friend(with_spam), now(), false);
        assert_eq!(after.spam_rescues.len(), 5);
        after.spam_rescues.clear();
        assert_eq!(format!("{after:?}"), format!("{before:?}"));
    }

    #[test]
    fn a_known_sender_who_instructs_an_ai_is_not_shown_as_trusted() {
        let friend = Message { unread: true, trashed: false, auth: Auth::Pass, ..from_friend() };
        let listed = |m: Message| analyze(&knowing_friend(vec![m]), now(), false);
        assert_eq!(listed(friend.clone()).read_known.len(), 1);
        let r = listed(Message { body: Some(Body { aimed_at_ai: true, ..Default::default() }), ..friend });
        assert_eq!((r.read_known.len(), r.read_check.len()), (0, 1));
        assert!(r.read_check[0].reasons.concat().contains("instructions for AI assistants"));
    }

    #[test]
    fn only_checked_mail_from_a_wanted_sender_is_rescued() {
        let spam = |m: Message| Message { spam: true, auth: Auth::Pass, body: Some(Body::default()), ..m };
        let rescued = |m: Message, others: Vec<Message>| {
            let r = analyze(&knowing_friend([vec![m], others].concat()), now(), false);
            r.spam_rescues.first().map(|i| i.reasons.concat())
        };
        assert_eq!(rescued(spam(from_friend()), vec![]).unwrap(), "In your contacts");
        for auth in [Auth::Missing, Auth::Untrusted, Auth::Unclear, Auth::Fail] {
            assert_eq!(rescued(Message { auth, ..spam(from_friend()) }, vec![]), None, "{auth:?}");
        }
        assert_eq!(rescued(Message { hidden_text: true, ..spam(from_friend()) }, vec![]), None);
        assert_eq!(rescued(Message { body: None, ..spam(from_friend()) }, vec![]), None, "its text wasn't read");

        let kept = |days| Message { unread: false, ..promo(A, days) };
        let bill = || spam(Message { subject: "Your statement is ready".into(), ..promo(A, 1) });
        assert_eq!(rescued(bill(), vec![kept(50)]).unwrap(), "You've kept other mail from this address");
        assert_eq!(rescued(bill(), vec![kept(50), Message { trashed: true, ..kept(51) }]), None);
        assert_eq!(rescued(bill(), vec![Message { unread: true, ..kept(50) }]), None);
        assert_eq!(rescued(bill(), vec![]), None, "an important topic is no evidence");

        assert_eq!(rescued(spam(promo(A, 1)), vec![kept(50)]), None, "an advertisement");
        let letter = |from: &str| Message { bulk: false, subject: "Dinner".into(), ..promo(from, 1) };
        assert!(rescued(spam(letter("maria@shop.example")), vec![letter("maria@shop.example")]).is_some(), "it may be personal");
        assert!(rescued(spam(Message { bulk: true, ..from_friend() }), vec![]).is_some(), "someone she knows");
    }

    /// An unwanted offer with two signs: no way to unsubscribe, and a prize.
    fn offer() -> Message {
        Message {
            from_name: "Offers".into(), subject: "You have been selected".into(), preview: String::new(), unread: true,
            auth: Auth::Pass, thread_id: "T1".into(), ..promo("news@offers.example", 2)
        }
    }
    /// Mail from others that shows the scan reaches back over a month.
    fn older() -> Vec<Message> {
        vec![promo("a@other.example", 50)]
    }
    fn spam_reasons(m: Message, others: Vec<Message>) -> Option<Vec<String>> {
        analyze(&knowing_friend([vec![m], others].concat()), now(), false).likely_spam.first().map(|i| i.reasons.clone())
    }

    #[test]
    fn spam_needs_two_signs() {
        assert_eq!(spam_reasons(offer(), older()).unwrap().len(), 3, "it's new here too");
        let fine = Message { can_unsubscribe: true, subject: "Our news".into(), ..offer() };
        assert_eq!(spam_reasons(fine.clone(), older()), None, "being new is only one");
        assert_eq!(spam_reasons(Message { auth: Auth::Unclear, ..fine.clone() }, older()).unwrap().len(), 2);
        assert_eq!(spam_reasons(Message { reply_to: "x@elsewhere.example".into(), ..fine.clone() }, older()).unwrap().len(), 2);
        // Without older mail, nobody can be called new.
        assert_eq!(spam_reasons(Message { auth: Auth::Unclear, ..fine }, vec![]), None);
    }

    #[test]
    fn mail_that_may_matter_is_not_called_spam() {
        type Change = fn(&mut Message);
        let changes: [(&str, Change); 10] = [
            ("opened", |m| m.unread = false),
            ("in trash", |m| m.trashed = true),
            ("in Spam", |m| m.spam = true),
            ("pinned", |m| m.pinned = true),
            ("answered", |m| m.answered = true),
            ("filed", |m| m.filed = true),
            ("old", |m| m.received_at = now() - Duration::days(45)),
            ("may be personal", |m| (m.bulk, m.from_email) = (false, "ann@offers.example".into())),
            ("important", |m| m.preview = "Your prescription is ready".into()),
            ("government", |m| m.from_email = "news@ssa.gov".into()),
        ];
        for (what, change) in changes {
            let mut m = offer();
            change(&mut m);
            assert_eq!(spam_reasons(m, older()), None, "{what}");
        }
        assert_eq!(spam_reasons(Message { from_email: FRIEND.into(), ..offer() }, older()), None, "known");
        let opened = Message { unread: false, ..promo("shop@offers.example", 20) };
        assert_eq!(spam_reasons(offer(), [older(), vec![opened]].concat()), None, "she opens this company's mail");
    }

    #[test]
    fn a_sender_said_not_to_be_spam_is_left_alone_but_still_checked_for_scams() {
        let with = |m: Message| {
            let mut mb = knowing_friend([vec![m], older()].concat());
            mb.people.not_spam.insert("news@offers.example".into());
            let r = analyze(&mb, now(), false);
            (r.likely_spam.len(), r.read_suspicious.len())
        };
        assert!(spam_reasons(offer(), older()).is_some());
        assert_eq!(with(offer()), (0, 0));
        assert_eq!(with(Message { from_name: "PayPal".into(), ..offer() }), (0, 1));
    }

    #[test]
    fn only_a_confirmed_stranger_is_cleared_along_with_the_message() {
        let covers_sender = |m: Message| {
            let scam = Message { body: Some(phishing::Body { password_box: true, ..Default::default() }), ..m };
            analyze(&knowing_friend(vec![scam]), now(), false).read_suspicious[0].clears_sender
        };
        assert!(covers_sender(offer()));
        assert!(!covers_sender(Message { auth: Auth::Unclear, ..offer() }));
        assert!(!covers_sender(from_friend()));
    }

    #[test]
    fn a_cleared_message_is_always_listed_so_it_can_be_taken_back() {
        let cleared = Message { cleared: true, ..offer() };
        let folded = Message { id: "other".into(), subject: "Your invoice".into(), ..offer() };
        let r = analyze(&knowing_friend(vec![folded, cleared.clone()]), now(), false);
        assert_eq!(r.read_check.iter().filter(|i| i.cleared).count(), 1, "not folded away");
        let from_friend = Message { from_email: FRIEND.into(), ..cleared };
        let r = analyze(&knowing_friend(vec![from_friend]), now(), false);
        assert_eq!(r.read_known[0].reasons, ["In your contacts", "You said this is real"]);
    }

    #[test]
    fn a_possible_scam_or_a_delete_group_is_not_listed_twice() {
        let scam = Message { from_name: "PayPal".into(), ..offer() };
        let r = analyze(&knowing_friend([vec![scam], older()].concat()), now(), false);
        assert_eq!((r.read_suspicious.len(), r.likely_spam.len()), (1, 0));

        let mut often = sender("news@offers.example", 10, 9);
        often.iter_mut().for_each(|m| m.unread = true);
        let r = analyze(&knowing_friend([vec![offer()], often].concat()), now(), false);
        assert_eq!((r.delete_groups.len(), r.likely_spam.len()), (1, 0));
    }

    #[test]
    fn each_spam_sender_is_listed_once_and_can_be_marked_known() {
        let r = analyze(&knowing_friend([vec![offer(), Message { id: "second".into(), ..offer() }], older()].concat()), now(), false);
        assert_eq!((r.likely_spam.len(), r.likely_spam[0].more.len()), (1, 1));
        assert!(r.likely_spam[0].can_mark && r.likely_spam[0].id.is_some());
    }

    #[test]
    fn real_list_mail_found_in_spam_survives_its_tracking_links() {
        let link = phishing::Link { host: "click.mailer.example".into(), shown: Some("shop.example".into()), asks: false };
        let body = Some(phishing::Body { links: vec![link], ..Default::default() });
        let m = Message { spam: true, auth: Auth::Pass, body, subject: "Your order has shipped".into(), ..promo(A, 1) };
        let r = analyze(&mailbox(vec![m, promo(A, 50)]), now(), false);
        assert_eq!(r.spam_rescues.len(), 1);
    }

    /// Every combination of what the rules look at: one message each, in a mailbox
    /// with or without earlier mail from its sender. `each` gets a name for the case too.
    pub(crate) fn every_case(each: impl Fn(String, Mailbox) + Sync) {
        type Change = fn(&mut Message);
        const SENDERS: [&str; 8] = [
            FRIEND, "billing@known.example", "news@marked.example", "ann@stranger.example", "info@shop.example", "support@host.example",
            "no-reply@accounts.google.com", "someone@gmail.com",
        ];
        const SUBJECTS: [&str; 5] = ["Dinner", "Your invoice", "Unexpected login to your account", "Your order has shipped", "You have been selected"];
        const CHECKS: [Auth; 5] = [Auth::Pass, Auth::Fail, Auth::Missing, Auth::Untrusted, Auth::Unclear];
        let texts: [Option<Body>; 4] =
            [None, Some(Body::default()), Some(Body { password_box: true, ..Default::default() }), Some(Body { aimed_at_ai: true, ..Default::default() })];
        let changes: [Change; 7] = [
            |_| (),
            |m| m.cleared = true,
            |m| m.set_aside = Some(SetAside::Done),
            |m| m.reply_to = "x@elsewhere.example".into(),
            |m| m.pinned = true,
            |m| m.flag = Some(Flag::Scam),
            |m| m.flag = Some(Flag::Spam),
        ];
        let cases_of = |from: &str, subject: &str| for auth in CHECKS {
            for (days, unread, bulk) in [1, 20, 45, 70].iter().flat_map(|d| [true, false].into_iter().flat_map(move |u| [true, false].map(move |b| (d, u, b)))) {
                for (body, (change, earlier)) in texts.iter().enumerate().flat_map(|b| (0..changes.len()).flat_map(move |c| [0, 3].map(move |e| (b, (c, e))))) {
                    let mut m = Message { subject: subject.to_string(), preview: String::new(), auth, unread, bulk, body: body.1.clone(), thread_id: "T1".into(), ..promo(from, *days) };
                    changes[change](&mut m);
                    let kept = (0..earlier).map(|i| Message { auth: Auth::Pass, subject: "Hello".into(), ..promo(from, 80 + i) });
                    let mut mb = mailbox(kept.chain([m]).collect());
                    mb.web_account = "u1".into();
                    mb.people.contacts.insert(FRIEND.into());
                    mb.people.written_to.insert("billing@known.example".into());
                    mb.people.marked.insert("news@marked.example".into());
                    each(format!("{from}|{subject}|{auth:?}|{days} days|unread {unread}|bulk {bulk}|text {}|change {change}|earlier {earlier}", body.0), mb);
                }
            }
        };
        std::thread::scope(|threads| SENDERS.iter().flat_map(|f| SUBJECTS.map(move |s| (f, s))).for_each(|(from, subject)| _ = threads.spawn(move || cases_of(from, subject))));
    }

    #[test]
    fn an_ads_rule_lists_mail_that_nothing_speaks_for() {
        let rule = |name: &str, words: &[&str], from: &[&str], list| CustomRule { name: name.into(), words: words.iter().map(|w| w.to_string()).collect(), from: from.iter().map(|w| w.to_string()).collect(), list, ..Default::default() };
        let mail = |id: &str, from: &str, subject: &str| Message { id: id.into(), subject: subject.into(), unread: true, bulk: false, auth: Auth::Pass, body: Some(Default::default()), ..promo(from, 3) };
        let report = |messages: Vec<Message>, more: Option<CustomRule>| {
            let mut mb = mailbox(messages);
            mb.people.contacts.insert(FRIEND.into());
            mb.people.rules = [rule("Coupons", &["double points"], &["shop.example"], RuleList::Ads)].into_iter().chain(more).collect();
            analyze(&mb, now(), false)
        };
        let ads = |r: &Report| r.ads_by_rule.iter().map(|i| i.id.clone().unwrap_or_else(|| i.subject.clone())).collect::<Vec<_>>();

        let r = report(vec![mail("1", "ann@stranger.example", "Double points today"), mail("2", "bob@shop.example", "Hello"), mail("3", "bob@shop.example", "Hello again")], None);
        assert_eq!((r.ads_by_rule.len(), r.read_check.len()), (2, 0), "one entry for each sender");
        let item = &r.ads_by_rule[0];
        assert_eq!((item.rule.as_deref(), item.reasons[0].as_str(), item.always, item.can_set_aside), (Some("Coupons"), "Matches your rule \"Coupons\"", false, false));
        assert!(r.delete_groups.is_empty(), "a rule never makes mail deletable");

        type Change = fn(&mut Message);
        let stays: [(&str, Change); 9] = [
            ("contact", |m| m.from_email = FRIEND.into()),
            ("pinned", |m| m.pinned = true),
            ("answered", |m| m.answered = true),
            ("filed", |m| m.filed = true),
            ("said to be real", |m| m.cleared = true),
            ("medical", |m| m.subject = "Double points and your lab results".into()),
            ("alert", |m| m.subject = "Double points: unexpected login to your account".into()),
            ("scam", |m| m.flag = Some(Flag::Scam)),
            ("failed check", |m| m.auth = Auth::Fail),
        ];
        for (what, change) in stays {
            let mut m = mail("1", "ann@stranger.example", "Double points today");
            change(&mut m);
            assert!(ads(&report(vec![m], None)).is_empty(), "{what}");
        }
        // A rule for mail she wants to see counts for more.
        let wanted = report(vec![mail("1", "ann@stranger.example", "Double points today")], Some(rule("Ann", &[], &["stranger.example"], RuleList::Read)));
        assert_eq!((wanted.ads_by_rule.len(), wanted.read_check.len()), (0, 1));
        // What is already listed as spam stays there.
        let spam = report(vec![Message { flag: Some(Flag::Spam), ..mail("1", "ann@stranger.example", "Double points today") }], None);
        assert_eq!((spam.ads_by_rule.len(), spam.likely_spam.len()), (0, 1));
        // Nothing is offered back from Spam that she calls advertising.
        let in_spam = |subject: &str| Message { spam: true, ..mail("1", "ann@stranger.example", subject) };
        let kept: Vec<Message> = (0..4).map(|n| Message { id: format!("k{n}"), unread: false, ..mail("", "ann@stranger.example", "Lunch") }).collect();
        for (subject, rescued) in [("Lunch on Friday", 1), ("Double points today", 0)] {
            assert_eq!(report(kept.iter().cloned().chain([in_spam(subject)]).collect(), None).spam_rescues.len(), rescued, "{subject}");
        }
    }

    /// With the mail service's word for every address, and topics filled in.
    fn themed(mut mb: Mailbox) -> Report {
        mb.messages.iter_mut().for_each(|m| m.auth = Auth::Pass);
        crate::themes::fill(&mut mb, &Default::default(), &Default::default());
        analyze(&mb, now(), false)
    }

    #[test]
    fn a_topic_in_a_rule_moves_only_mail_that_mentions_nothing_important() {
        let mail = |subject: &str| Message { subject: subject.into(), from_name: "Ann for Congress".into(), unread: true, ..promo("news@ann.example", 1) };
        let with = |list, subject: &str| {
            let mut mb = mailbox(vec![mail(subject)]);
            mb.people.rules = [CustomRule { name: "Politics".into(), themes: vec!["Political".into()], list, ..Default::default() }].into();
            themed(mb)
        };
        let ads = with(RuleList::Ads, "Chip in tonight");
        assert_eq!((ads.ads_by_rule.len(), ads.ads_by_rule[0].theme.as_ref().unwrap().name.as_str()), (1, "Political"));
        let receipt = with(RuleList::Ads, "Your receipt");
        assert_eq!((receipt.ads_by_rule.len(), receipt.read_check.len()), (0, 1));
        let read = with(RuleList::Read, "Chip in tonight");
        assert!(read.read_check[0].always && read.read_check[0].rule.as_deref() == Some("Politics"));
    }

    #[test]
    fn a_possible_scam_has_no_topic() {
        let mut mb = mailbox(vec![Message { from_name: "Best Recipes".into(), unread: true, body: Some(Body { password_box: true, ..Default::default() }), ..promo("news@ann.example", 1) }]);
        mb.messages[0].flag = Some(Flag::Scam);
        let r = themed(mb);
        assert_eq!((r.read_suspicious.len(), r.read_suspicious[0].theme.clone()), (1, None));
    }

    #[test]
    fn a_whole_website_is_offered_with_everything_else_it_would_file() {
        let list = |email: &str, name: &str, subject: &str| (0..30).map(|i| Message { id: format!("{email}{i}"), from_name: name.into(), subject: subject.into(), trashed: i % 2 == 0, ..promo(email, i) }).collect::<Vec<_>>();
        let site_with = |more: Vec<Message>, contact: Option<&str>| {
            let mut mb = mailbox([list("weekly@meadow.example", "Meadow Recipes", "This week"), more].concat());
            mb.people.contacts.extend(contact.map(String::from));
            let r = themed(mb);
            let rule = r.rules.into_iter().find(|r| r.from_email.starts_with("weekly@")).unwrap();
            assert_eq!(rule.action, RuleAction::Folder);
            let site = rule.site?;
            Some((site.site, site.addresses.len(), site.others.into_iter().map(|o| o.why).collect::<Vec<_>>()))
        };
        let expect = |addresses, why: &[&str]| Some(("meadow.example".to_string(), addresses, why.iter().map(|w| w.to_string()).collect::<Vec<_>>()));
        assert_eq!(site_with(vec![], None), expect(1, &[]));
        assert_eq!(site_with(list("tips@mail.meadow.example", "Meadow Recipes", "Tips"), None), expect(2, &[]));
        assert_eq!(site_with(list("orders@meadow.example", "Meadow Recipes", "Your order has shipped"), None), expect(2, &["Some may be about an order, booking or delivery"]));
        assert_eq!(site_with(list("pets@meadow.example", "Meadow Pets", "This week"), None), expect(2, &["Topic: Pets"]));
        assert_eq!(site_with(list("hello@meadow.example", "Meadow", "This week"), None), expect(2, &["No topic"]));
        assert_eq!(site_with(list("ann@meadow.example", "Ann", "Hello"), Some("ann@meadow.example")), expect(2, &["You know this sender"]));

        let shared = themed(mailbox(list("weekly@substack.com", "Meadow Recipes", "This week")));
        assert!(shared.rules[0].theme.is_some() && shared.rules[0].site.is_none() && shared.rules[0].website.is_none(), "many write from there");
        let unsorted = themed(mailbox(list("weekly@meadow.example", "Meadow", "This week")));
        assert!(unsorted.rules[0].theme.is_none() && unsorted.rules[0].site.as_ref().is_some_and(|s| s.others.is_empty()));
        let deleted = themed(mailbox((0..30).map(|i| Message { trashed: true, from_name: "Meadow Recipes".into(), ..promo("weekly@meadow.example", i) }).collect()));
        assert!(deleted.rules[0].action == RuleAction::Trash && deleted.rules[0].site.is_none(), "deleting goes by address only");
        assert_eq!(deleted.rules[0].website.as_deref(), Some("meadow.example"), "only to show one company's together");
    }

    #[test]
    fn a_bill_whose_sender_is_not_confirmed_is_not_among_the_ads() {
        // Real lenders may publish no DMARC record, and then only the subject counts.
        for subject in ["Payment Reminder", "Payment Profile Updated", "Monthly Statement Notification"] {
            let bill = |days| Message { subject: subject.into(), preview: "Your payment is due".into(), bulk: false, unread: days == 1, auth: Auth::Unclear, ..promo("do_not_reply@lender.example", days) };
            let r = analyze(&mailbox(vec![bill(1), bill(30), bill(60)]), now(), false);
            assert_eq!((r.read_check.len(), r.new_list_mail.len()), (1, 0), "{subject}");
            assert_eq!(r.read_check[0].topic, Some("a bill, payment or bank account"), "{subject}");
        }
    }

    #[test]
    fn new_list_mail_is_listed_when_nothing_else_lists_it() {
        let new = |id: &str, days| Message { id: id.into(), unread: true, auth: Auth::Pass, can_unsubscribe: true, body: Some(Body::default()), thread_id: "T1".into(), ..promo(A, days) };
        let ids = |r: &Report| r.new_list_mail.iter().map(|i| i.id.clone().unwrap()).collect::<Vec<_>>();
        let report = |messages: Vec<Message>| analyze(&knowing_friend(messages), now(), false);

        // Even from a sender whose mail she nearly always deletes, but never as something to delete.
        let r = report([vec![new("1", 0), new("2", 1)], sender(A, 0, 10)].concat());
        assert_eq!((ids(&r), r.new_list_mail[0].more.len()), (vec!["1".to_string()], 1), "one entry for each sender");
        assert!(r.delete_groups.is_empty() && r.read_check.is_empty() && r.likely_spam.is_empty());
        let item = &r.new_list_mail[0];
        assert_eq!((item.reasons.len(), item.can_set_aside, item.can_file), (0, false, false));

        type Change = fn(&mut Message);
        let elsewhere: [(&str, Change); 9] = [
            ("opened", |m| m.unread = false),
            ("in Trash", |m| m.trashed = true),
            ("in Spam", |m| m.spam = true),
            ("two weeks old", |m| m.received_at = now() - Duration::days(14)),
            ("from someone she knows", |m| m.from_email = FRIEND.into()),
            ("important", |m| m.subject = "Your invoice".into()),
            ("flagged as a scam", |m| m.flag = Some(Flag::Scam)),
            ("flagged as spam", |m| m.flag = Some(Flag::Spam)),
            ("said to be real", |m| m.cleared = true),
        ];
        for (what, change) in elsewhere {
            let mut m = new("1", 1);
            change(&mut m);
            assert!(ids(&report(vec![m])).is_empty(), "{what}");
        }
    }

    #[test]
    fn doubtful_list_mail_cannot_hide_under_the_rest() {
        let new = |id: &str, days| Message { id: id.into(), unread: true, auth: Auth::Pass, can_unsubscribe: true, body: Some(Body::default()), thread_id: "T1".into(), ..promo(A, days) };
        let doubtful = Message { auth: Auth::Unclear, ..new("2", 2) };
        // Older mail from the sender, so that it isn't called spam for being new here too.
        let r = analyze(&knowing_friend(vec![new("1", 1), doubtful, new("3", 3), promo(A, 50)]), now(), false);
        let shown = |list: &[ReadItem]| list.iter().map(|i| (i.id.clone().unwrap(), i.more.len())).collect::<Vec<_>>();
        assert_eq!((shown(&r.new_list_mail), shown(&r.read_unverified)), (vec![("1".into(), 1)], vec![("2".into(), 0)]));
    }

    #[test]
    fn list_mail_from_an_unverified_sender_is_neither_an_ad_nor_a_scam() {
        // Older mail from the sender, so that it isn't called spam for being new here too.
        let report = |change: fn(&mut Message)| {
            let mut m = Message { id: "1".into(), unread: true, auth: Auth::Unclear, can_unsubscribe: true, body: Some(Body::default()), ..promo(A, 2) };
            change(&mut m);
            analyze(&knowing_friend(vec![m, promo(A, 50)]), now(), false)
        };
        let places = |r: &Report| (r.read_unverified.len(), r.new_list_mail.len(), r.read_suspicious.len(), r.likely_spam.len(), r.set_aside.len());
        for auth in [Auth::Unclear, Auth::Untrusted, Auth::Missing, Auth::Fail] {
            let mut m = Message { id: "1".into(), unread: true, can_unsubscribe: true, body: Some(Body::default()), ..promo(A, 2) };
            m.auth = auth;
            let r = analyze(&knowing_friend(vec![m, promo(A, 50)]), now(), false);
            assert_eq!(places(&r), (1, 0, 0, 0, 0), "{auth:?}");
            assert!(!r.read_unverified[0].confirmed && r.read_unverified[0].can_set_aside);
        }
        assert_eq!(places(&report(|m| m.auth = Auth::Pass)), (0, 1, 0, 0, 0));
        assert_eq!(places(&report(|m| m.flag = Some(Flag::Scam))), (0, 0, 1, 0, 0));
        assert_eq!(places(&report(|m| m.flag = Some(Flag::Spam))), (0, 0, 0, 1, 0));
        assert_eq!(places(&report(|m| m.set_aside = Some(SetAside::Done))), (0, 0, 0, 0, 1));
        assert_eq!(places(&report(|m| m.received_at = now() - Duration::days(14))), (0, 0, 0, 0, 0));
    }

    #[test]
    fn mail_she_always_wants_is_listed_but_never_trusted_for_it() {
        let mail = |from: &str, name: &str, subject: &str| Message { from_name: name.into(), subject: subject.into(), unread: true, auth: Auth::Pass, body: Some(Default::default()), ..promo(from, 20) };
        let digest = mail("digest@email.informeddelivery.usps.com", "USPS Informed Delivery", "Your Daily Digest is ready to view");
        let clinic = mail("news@clinic.example", "Birchwood Clinic", "Winter hours");
        let club = mail("news@lakeside.example", "Lakeside Region, Porsche Club", "Sunday drive");

        let mailbox = |messages| {
            let mut mb = mailbox(messages);
            mb.people.rules = Rules::default().0;
            mb
        };

        let r = analyze(&mailbox(vec![digest.clone(), clinic.clone(), club.clone()]), now(), false);
        assert_eq!(r.read_services.iter().map(|i| i.always).collect::<Vec<_>>(), [true], "the digest, from the real USPS");
        assert_eq!(r.read_check.iter().map(|i| i.always).collect::<Vec<_>>(), [true, true], "from strangers, so still not sure");
        assert!(r.read_check.iter().all(|i| i.reasons.len() == 1) && r.likely_spam.is_empty());
        assert_eq!(r.read_check.iter().filter_map(|i| i.rule.as_deref()).collect::<Vec<_>>(), ["Porsche Club"]);
        let mut without = mailbox(vec![club.clone()]);
        without.people.rules.clear();
        assert!(analyze(&without, now(), false).read_check.is_empty(), "only her rule lists it");

        // A website in a rule vouches for its own notices, not for whoever has an address there.
        let own = mail("news@pca.org", "National office", "This month");
        let person = Message { bulk: false, ..mail("ann@pca.org", "Ann Lee", "Lunch") };
        let r = analyze(&mailbox(vec![own, person]), now(), false);
        assert_eq!((r.read_services.len(), r.read_check.len()), (1, 1));
        assert!(r.read_check[0].always && r.read_check[0].from_email == "ann@pca.org");

        // Neither a scam nor what she called spam gets in this way.
        let asks = Body { password_box: true, ..Default::default() };
        let forged = mail("digest@usps-digest.example", "USPS Informed Delivery", "Your Daily Digest is ready to view");
        for bad in [forged, Message { body: Some(asks), ..clinic.clone() }, Message { flag: Some(Flag::Scam), ..club }] {
            let r = analyze(&mailbox(vec![bad]), now(), false);
            assert_eq!((r.read_suspicious.len(), r.read_check.len() + r.read_services.len()), (1, 0));
            assert!(!r.read_suspicious[0].always);
        }
        let r = analyze(&mailbox(vec![Message { flag: Some(Flag::Spam), ..clinic.clone() }]), now(), false);
        assert_eq!((r.likely_spam.len(), r.read_check.len()), (1, 0));
        let steers = Body { aimed_at_ai: true, ..Default::default() };
        let r = analyze(&mailbox(vec![Message { body: Some(steers), ..clinic }]), now(), false);
        assert!(r.read_check.iter().all(|i| !i.always));

        // Deleting such mail often doesn't get the rest suggested.
        let digests = sender("digest@email.informeddelivery.usps.com", 20, 9).into_iter().map(|m| Message { subject: "Your Daily Digest".into(), auth: Auth::Pass, ..m });
        let r = analyze(&mailbox(digests.collect()), now(), false);
        assert!(r.delete_groups.is_empty() && r.rules.iter().all(|rule| rule.action == RuleAction::Folder));
    }

    #[test]
    fn the_window_gets_an_id_but_never_an_address() {
        let r = analyze(&knowing_friend(vec![from_friend()]), now(), false);
        assert!(r.read_known[0].id.is_some() && r.read_known[0].web_address.is_some());
        assert!(!serde_json::to_string(&r.read_known).unwrap().contains("https://"));
        let r = analyze(&knowing_friend(vec![from_friend()]), now(), true);
        assert!(r.read_known[0].id.is_none(), "practice mail has nothing to open");
    }
}
