//! Turns messages into suggestions. Protections run first and always win.

use crate::automated::Senders;
use crate::phishing::{self, domain_of, Known, Sign, PERSONAL_PROVIDERS};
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
        "your payment", "autopay", "past due", "your statement", "e statement", "estatement",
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
fn topics_in(text: &str) -> impl Iterator<Item = &'static str> {
    let text = normalized(text);
    SENSITIVE
        .iter()
        .filter(move |(_, phrases)| phrases.iter().any(|p| text.contains(&format!(" {p} "))))
        .map(|(topic, _)| *topic)
}

fn topic_in(text: &str) -> Option<&'static str> {
    topics_in(text).next()
}

fn sensitive_topic(m: &Message) -> Option<&'static str> {
    topic_in(&format!("{} {}", m.subject, m.preview))
}

fn protected_domain(email: &str) -> bool {
    let domain = email.rsplit('@').next().unwrap_or("");
    [".gov", ".mil"].iter().any(|s| domain.ends_with(s)) || domain.contains(".gov.")
}

/// Why this message must stay, or None if it may be suggested.
fn hold_reason(m: &Message, automated: bool, now: DateTime<Utc>) -> Option<String> {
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
    if now - m.received_at < Duration::days(RECENT_DAYS) {
        return Some(format!("arrived in the last {RECENT_DAYS} days"));
    }
    None
}

/// When to start measuring deletions. Trash gets emptied, so older deletions
/// are gone while older kept mail remains; comparing the two over all time
/// would make every sender look kept. Start where Trash starts, ignoring the
/// oldest tenth so one stray old message can't stretch the window.
fn habits_since(messages: &[&Message], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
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
            mixed |= m.pinned || m.answered || !automated || sensitive_topic(m).is_some();
            if since.is_some_and(|s| m.received_at >= s) {
                arrived += 1;
                deleted += m.trashed as usize;
            }
            if m.trashed {
                continue; // evidence only: it is already deleted
            }
            match hold_reason(m, automated, now) {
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

        // Before the group-size check: someone who deletes everything promptly
        // has nothing left to clean up, but gains the most from a rule.
        let recent_count = messages
            .iter()
            .filter(|m| now - m.received_at < Duration::days(RULE_WINDOW_DAYS))
            .count();
        // Fastmail passes unusual addresses through, and one could widen the rule's search.
        let safe_to_search = clean_address(email) == email;
        if recent_count >= RULE_MIN_RECENT && safe_to_search {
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
                search: format!("from:{email}"),
                action,
                recent_count,
                basis,
                reason: why.to_string(),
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
            samples: go
                .iter()
                .take(6)
                .map(|m| Sample { subject: m.subject.clone(), received_at: m.received_at })
                .collect(),
        });
    }
    delete_groups.sort_by_key(|g| (g.basis as u8, std::cmp::Reverse(g.count)));
    rules.sort_by_key(|r| (r.basis as u8, std::cmp::Reverse(r.recent_count)));

    let known = Known::new(&mailbox.messages, &mailbox.people, now);
    let mut lists = reading_lists(mailbox, &messages, &spam, &known, &senders, now);
    let mut likely_spam = likely_spam(mailbox, &messages, &known, &senders, &delete_groups, now);
    let scanned = messages.iter().filter(|m| !m.trashed).count();
    let mut notices = mailbox.notices.clone();
    for (list, limit, what) in [
        (&mut lists.known, MAX_REVIEW_ITEMS, "unread messages from people you know"),
        (&mut lists.check, MAX_REVIEW_ITEMS, "messages the app isn't sure about"),
        (&mut lists.suspicious, MAX_READ_ITEMS, "possible scams"),
        (&mut lists.rescues, MAX_REVIEW_ITEMS, "messages in Spam that look genuine"),
        (&mut lists.set_aside, MAX_REVIEW_ITEMS, "messages you cleared"),
        (&mut likely_spam, MAX_READ_ITEMS, "senders that look like spam"),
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
        read_check: lists.check,
        read_suspicious: lists.suspicious,
        spam_rescues: lists.rescues,
        set_aside: lists.set_aside,
        delete_groups,
        likely_spam,
        rules,
    }
}

struct Lists {
    known: Vec<ReadItem>,
    check: Vec<ReadItem>,
    suspicious: Vec<ReadItem>,
    rescues: Vec<ReadItem>,
    set_aside: Vec<ReadItem>,
}

impl Lists {
    /// Takes out what she set aside, so that it makes room for the rest. A possible
    /// scam stays where it is, whatever she said before the app suspected it.
    fn take_set_aside(&mut self) {
        for list in [&mut self.known, &mut self.check, &mut self.rescues] {
            list.iter_mut().for_each(|item| item.can_set_aside = true);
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

/// Unread mail worth her time. Strangers go in a separate list: scam mail is
/// written to look urgent, so "important" from an unknown address must never be
/// presented as trusted. Neither must a known address that failed its check, one
/// known only by her mark that the mail service didn't confirm, nor anyone who
/// tries to instruct an AI assistant.
fn reading_lists(mailbox: &Mailbox, messages: &[&Message], spam: &[&Message], known: &Known, senders: &Senders, now: DateTime<Utc>) -> Lists {
    let people = &mailbox.people;
    let mut unread: Vec<&Message> = messages.iter().copied().filter(|m| could_be_listed(m, people, now)).collect();
    unread.sort_by_key(|m| std::cmp::Reverse(m.received_at));

    let mut lists = Lists { known: Vec::new(), check: Vec::new(), suspicious: Vec::new(), rescues: spam_rescues(mailbox, spam, known), set_aside: Vec::new() };
    // Mail that may be personal goes above automated mail.
    let (mut personal, mut automated) = (Vec::new(), Vec::new());
    for m in unread {
        let signs = if m.cleared { Vec::new() } else { known.signs(m) };
        let item = |reason: Option<String>| ReadItem { sites: known.sites_to_check(m, &signs), linked: known.unvouched_sites(m), ..read_item(mailbox, m, reason, &signs) };
        if phishing::score(&signs) >= phishing::LIST_AS_SCAM {
            lists.suspicious.push(ReadItem { can_clear: true, clears_sender: m.auth == Auth::Pass && !people.know(&m.from_email), ..item(None) });
        } else if people.know(&m.from_email) {
            if m.auth == Auth::Fail {
                // Only list mail gets here. Lists break the check, but so could a forger posing as one.
                personal.push(item(Some("Says it's from someone you know, but that couldn't be confirmed. Mailing lists can cause this".into())));
            } else if people.only_marked(&m.from_email) && m.auth != Auth::Pass {
                personal.push(item(Some("You marked this sender as known, but nothing confirms this message is from them. Someone could be using their address".into())));
            } else if signs.contains(&Sign::AimedAtAi) {
                personal.push(item(Some(how_known(people, &m.from_email).into())));
            } else {
                lists.known.push(item(Some(how_known(people, &m.from_email).into())));
            }
        } else if m.cleared {
            // Always listed, so she can take it back.
            personal.push(item(None));
        } else if senders.automated(m) {
            // Advertising mentions loans and insurance in passing, so only its subject counts.
            // A bank's alert may say what happened only in its first lines. So do delivery
            // updates, but there are many of those and few need her.
            let may_be_a_notice = !m.bulk && m.auth == Auth::Pass;
            let in_first_lines = || topics_in(&m.preview).find(|topic| may_be_a_notice && *topic != DELIVERIES);
            if let Some(topic) = topic_in(&m.subject).or_else(in_first_lines) {
                automated.push(ReadItem { topic: Some(topic), ..item(Some(format!("May be about {topic}"))) });
            }
        } else if let Some(topic) = sensitive_topic(m) {
            personal.push(ReadItem { topic: Some(topic), ..item(Some(format!("May be about {topic}"))) });
        } else if now - m.received_at < Duration::days(RECENT_DAYS) {
            personal.push(item(Some("Doesn't look like a mailing list".into())));
        }
    }
    personal.iter_mut().for_each(|item| item.personal = true);
    personal.append(&mut automated);
    lists.check = personal;
    for item in &mut lists.check {
        item.can_mark = !people.know(&item.from_email);
    }
    // Mail in Spam has to be rescued in the mail service, and a possible scam isn't worth keeping.
    lists.known.iter_mut().chain(&mut lists.check).for_each(|item| item.can_file = true);
    lists.take_set_aside();
    lists
}

/// Folds each sender's messages into the first, so a busy one can't crowd out
/// the rest. One that wasn't confirmed can't hide under one that was.
fn one_per_sender(items: Vec<ReadItem>) -> Vec<ReadItem> {
    let mut out: Vec<ReadItem> = Vec::new();
    for item in items {
        match out.iter_mut().find(|first| first.from_email == item.from_email && first.confirmed == item.confirmed) {
            Some(first) => first.more.push(Sample { subject: item.subject, received_at: item.received_at }),
            None => out.push(item),
        }
    }
    out
}

/// Mail in Spam that looks genuine, newest first. Spam is where forgeries land,
/// so the sender's address must have passed its check, and one sign of a scam
/// is enough to leave a message out. That takes reading its text, which can't have
/// happened yet if she came to know the sender since the last scan. An
/// important-sounding topic is no evidence.
fn spam_rescues(mailbox: &Mailbox, spam: &[&Message], known: &Known) -> Vec<ReadItem> {
    let wanted = Wanted::new(&mailbox.messages, &mailbox.people);
    let mut genuine: Vec<&Message> = spam.iter().copied().filter(|m| wanted.could_be_rescued(m) && m.body.is_some() && known.signs(m).is_empty()).collect();
    genuine.sort_by_key(|m| std::cmp::Reverse(m.received_at));
    genuine.into_iter().filter_map(|m| Some(ReadItem { linked: known.unvouched_sites(m), ..read_item(mailbox, m, Some(wanted.reason(m)?.into()), &[]) })).collect()
}

/// Which senders' mail she would miss if it landed in Spam.
pub(crate) struct Wanted<'a> {
    people: &'a People,
    /// For each address, how many more of its messages she kept than deleted.
    kept: HashMap<&'a str, isize>,
}

impl<'a> Wanted<'a> {
    pub(crate) fn new(messages: &'a [Message], people: &'a People) -> Self {
        let mut kept: HashMap<&str, isize> = HashMap::new();
        // Mail she never opened doesn't show that she wanted it.
        for m in messages.iter().filter(|m| !m.spam && (m.trashed || m.opened())) {
            *kept.entry(&m.from_email).or_default() += if m.trashed { -1 } else { 1 };
        }
        Wanted { people, kept }
    }

    fn reason(&self, m: &Message) -> Option<&'static str> {
        if self.people.know(&m.from_email) {
            return Some(how_known(self.people, &m.from_email));
        }
        self.kept.get(m.from_email.as_str()).filter(|n| **n > 0).map(|_| "You've kept other mail from this address")
    }

    /// Whether a message in Spam is worth a closer look.
    pub(crate) fn could_be_rescued(&self, m: &Message) -> bool {
        !m.from_email.is_empty() && m.auth == Auth::Pass && self.reason(m).is_some()
    }
}

/// Unread bulk mail from senders she has no history with, that shows at least
/// two signs of spam. Anything that may matter, or may be a scam, is left to the
/// other lists.
fn likely_spam(mailbox: &Mailbox, messages: &[&Message], known: &Known, senders: &Senders, groups: &[DeleteGroup], now: DateTime<Utc>) -> Vec<ReadItem> {
    let people = &mailbox.people;
    let recently = |m: &Message| now - m.received_at < Duration::days(NEW_SENDER_DAYS);
    let wanted: HashSet<&str> = messages
        .iter()
        .filter(|m| !m.trashed && (m.opened() || m.pinned || m.answered || m.filed))
        .map(|m| organization(&m.from_email))
        .collect();
    let not_new: HashSet<&str> = messages.iter().filter(|m| !recently(m)).map(|m| organization(&m.from_email)).collect();
    // A scan that reaches back less than a month can't tell who is new.
    let can_tell_new = messages.iter().any(|m| !m.trashed && !recently(m));

    let spam_signs = |m: &Message| -> Vec<String> {
        let text = normalized(&format!("{} {}", m.subject, m.preview));
        [
            (m.auth != Auth::Pass, "Your mail service couldn't confirm who sent it"),
            (m.bulk && !m.can_unsubscribe, "It's a mailing list with no standard way to unsubscribe"),
            (can_tell_new && !not_new.contains(organization(&m.from_email)), "The first mail from this sender came in the last month"),
            (!m.reply_to.is_empty() && domain_of(&m.reply_to) != domain_of(&m.from_email), "Answers would go to a different address"),
            (known.signs(m).contains(&Sign::AimedAtAi), Sign::AimedAtAi.reason()),
            (TOO_GOOD.iter().any(|p| text.contains(&format!(" {p} "))), "Offers a prize or something too good to be true"),
        ]
        .into_iter()
        .filter(|(present, _)| *present)
        .map(|(_, reason)| reason.to_string())
        .collect()
    };
    let mut found: Vec<(&Message, Vec<String>)> = messages
        .iter()
        .filter(|m| could_be_listed(m, people, now) && !m.pinned && !m.answered && !m.filed && senders.automated(m))
        .filter(|m| !people.know(&m.from_email) && !protected_domain(&m.from_email) && !wanted.contains(organization(&m.from_email)))
        .filter(|m| !m.cleared && !people.not_spam.contains(&m.from_email))
        .filter(|m| sensitive_topic(m).is_none() && !groups.iter().any(|g| g.from_email == m.from_email))
        .filter(|m| phishing::score(&known.signs(m)) < phishing::LIST_AS_SCAM)
        .map(|m| (*m, spam_signs(m)))
        .filter(|(_, signs)| signs.len() >= MIN_SPAM_SIGNS)
        .collect();
    found.sort_by_key(|(m, _)| std::cmp::Reverse(m.received_at));
    let items = found.into_iter().map(|(m, reasons)| ReadItem { reasons, can_mark: true, can_say_not_spam: true, ..read_item(mailbox, m, None, &[]) }).collect();
    one_per_sender(items)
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

fn evidence(mailbox: &Mailbox, m: &Message, signs: &[Sign]) -> Evidence {
    let host = m.from_email.rsplit('@').next().unwrap_or("");
    let earlier = mailbox.messages.iter().filter(|e| e.from_email == m.from_email && e.received_at < m.received_at && e.opened() && !e.trashed && !e.spam && e.auth == Auth::Pass);
    let (count, since) = earlier.fold((0, None), |(n, oldest), e| (n + 1, Some(oldest.map_or(e.received_at, |o: DateTime<Utc>| o.min(e.received_at)))));
    Evidence {
        check: m.auth,
        known: mailbox.people.know(&m.from_email).then(|| how_known(&mailbox.people, &m.from_email).to_string()),
        company: companies::owner(host).filter(|_| m.auth == Auth::Pass).map(str::to_string),
        earlier: count,
        since,
        answers_go_to: (!m.reply_to.is_empty() && domain_of(&m.reply_to) != domain_of(&m.from_email)).then(|| m.reply_to.clone()),
        noticed: signs.iter().map(|s| s.reason().to_string()).collect(),
    }
}

fn read_item(mailbox: &Mailbox, m: &Message, reason: Option<String>, signs: &[Sign]) -> ReadItem {
    let web_address = web::address(mailbox, m);
    let cleared = m.cleared.then(|| "You said this isn't a scam".to_string());
    ReadItem {
        account: String::new(),
        id: web_address.is_some().then(|| m.id.clone()),
        web_address,
        from_name: m.from_name.clone(),
        from_email: m.from_email.clone(),
        subject: m.subject.clone(),
        preview: m.preview.clone(),
        received_at: m.received_at,
        reasons: reason.into_iter().chain(cleared).chain(signs.iter().map(|s| s.reason().to_string())).collect(),
        confirmed: m.auth == Auth::Pass,
        can_mark: false,
        can_clear: false,
        clears_sender: false,
        cleared: m.cleared,
        can_say_not_spam: false,
        set_aside: m.set_aside.clone(),
        can_set_aside: false,
        can_file: false,
        destinations: Vec::new(),
        last_topic: None,
        // Text in passing says little, so only the subject counts.
        topic: topic_in(&m.subject),
        personal: false,
        more: Vec::new(),
        sites: Vec::new(),
        linked: Vec::new(),
        check_next: None,
        site_checks: Vec::new(),
        sender: evidence(mailbox, m, signs),
        // Whatever she said about the message, it may still try to instruct a model.
        aimed_at_ai: m.hidden_text || m.body.as_ref().is_some_and(|b| b.aimed_at_ai),
        ai: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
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
        assert_eq!(listed(&r), ["alerts@bank.example"]);
        assert_eq!(r.read_check[0].topic, Some("a bill, payment or bank account"));
        assert_eq!(listed(&bank_alert(&[|m| m.subject = "Hello".into()])).len(), 0, "nothing says it matters");
    }

    #[test]
    fn a_delivery_update_that_also_needs_her_is_listed() {
        let r = bank_alert(&[|m| (m.subject, m.preview) = ("Hello".into(), "The payment for your order was declined.".into())]);
        assert_eq!(r.read_check[0].topic, Some("a bill, payment or bank account"));
        let r = bank_alert(&[|m| (m.subject, m.preview) = ("Hello".into(), "Action needed: your package is held.".into())]);
        assert_eq!(r.read_check[0].topic, Some("an account or password"));
    }

    #[test]
    fn the_first_lines_count_only_in_confirmed_mail_that_is_not_marked_as_a_list() {
        fn vague(m: &mut Message) {
            m.subject = "A message about your card".into();
            m.preview = "A payment was declined.".into();
        }
        let r = bank_alert(&[vague]);
        assert_eq!(listed(&r), ["alerts@bank.example"]);
        assert_eq!(r.read_check[0].topic, Some("a bill, payment or bank account"));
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
            assert!(listed(&r).is_empty(), "case {i}");
        }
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

    const FRIEND: &str = "nora@family.example";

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
        assert_eq!(rescued(spam(promo(A, 1)), vec![kept(50)]).unwrap(), "You've kept other mail from this address");
        assert_eq!(rescued(spam(promo(A, 1)), vec![kept(50), Message { trashed: true, ..kept(51) }]), None);
        assert_eq!(rescued(spam(promo(A, 1)), vec![Message { unread: true, ..kept(50) }]), None);
        let bill = Message { subject: "Your statement is ready".into(), ..promo(A, 1) };
        assert_eq!(rescued(spam(bill), vec![]), None, "an important topic is no evidence");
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
        assert_eq!(r.read_known[0].reasons, ["In your contacts", "You said this isn't a scam"]);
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
    fn a_real_newsletter_found_in_spam_survives_its_tracking_links() {
        let link = phishing::Link { host: "click.mailer.example".into(), shown: Some("shop.example".into()) };
        let body = Some(phishing::Body { links: vec![link], ..Default::default() });
        let m = Message { spam: true, auth: Auth::Pass, body, ..promo(A, 1) };
        let r = analyze(&mailbox(vec![m, promo(A, 50)]), now(), false);
        assert_eq!(r.spam_rescues.len(), 1);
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
