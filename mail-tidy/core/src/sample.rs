//! Invented mail, so the app can be tried without anyone's account.

use crate::ai::question::{Category, Caution, Importance, Reading};
use crate::custom_rules::Rules;
use crate::filing::{Filing, Layout, MonthStyle, Topic};
use crate::*;
use chrono::Duration;

struct Sender {
    name: &'static str,
    email: &'static str,
    count: i64,
    every_days: i64,
    first_days_ago: i64,
    /// Of every ten that arrived in the last 45 days, how many she deleted.
    deletes: i64,
    /// Kept in a folder of its own.
    filed: bool,
    subjects: &'static [&'static str],
}

const LISTS: &[Sender] = &[
    Sender { name: "DealDrop Daily", email: "deals@dealdrop.example", count: 142, every_days: 1, first_days_ago: 0, deletes: 9, filed: false,
        subjects: &["Today only: 60% off everything", "Last chance! Doors close at midnight", "We saved this deal for you", "Flash sale starts NOW"] },
    Sender { name: "Harbor Lane Shoes", email: "hello@harborlane.example", count: 64, every_days: 3, first_days_ago: 2, deletes: 7, filed: false,
        subjects: &["New arrivals for winter", "Boots are back in stock", "Your feet will thank you", "Extra 20% off sale styles"] },
    Sender { name: "Pawprint Pantry", email: "news@pawprintpantry.example", count: 41, every_days: 4, first_days_ago: 1, deletes: 8, filed: false,
        subjects: &["Treats worth begging for", "Stock up and save on kibble", "Meet our pet of the month", "Your order has shipped"] },
    Sender { name: "Meadow Kitchen Recipes", email: "weekly@meadowkitchen.example", count: 38, every_days: 7, first_days_ago: 3, deletes: 0, filed: false,
        subjects: &["Five soups for a cold week", "The lemon cake everyone asks about", "Weeknight dinners in 30 minutes"] },
    Sender { name: "Sunny Shores Travel", email: "offers@sunnyshores.example", count: 27, every_days: 6, first_days_ago: 5, deletes: 4, filed: false,
        subjects: &["Cruises from $399", "Escape the cold", "Beach getaways under $500"] },
    Sender { name: "StepCount Weekly", email: "digest@stepcount.example", count: 22, every_days: 7, first_days_ago: 220, deletes: 0, filed: false,
        subjects: &["Your week in steps", "You missed your goal", "A new badge is waiting"] },
    Sender { name: "Rosewood Garden Club", email: "list@rosewoodgardenclub.example", count: 18, every_days: 9, first_days_ago: 4, deletes: 0, filed: true,
        subjects: &["Meeting notes", "Seed swap this Saturday", "Winter pruning tips"] },
    Sender { name: "Simmer Street", email: "hello@simmerstreet.example", count: 34, every_days: 5, first_days_ago: 2, deletes: 4, filed: false,
        subjects: &["Our best soup recipe", "Sheet pan suppers", "What to do with a ham bone", "Baking for a crowd"] },
    Sender { name: "Corner Basket Groceries", email: "savings@cornerbasket.example", count: 46, every_days: 4, first_days_ago: 1, deletes: 5, filed: false,
        subjects: &["Your weekly ad is here", "Digital coupons for the weekend", "Fresh produce, lower prices"] },
    Sender { name: "Corner Basket", email: "orders@cornerbasket.example", count: 4, every_days: 21, first_days_ago: 9, deletes: 0, filed: false,
        subjects: &["Your order is ready for pickup"] },
    Sender { name: "Dana Reyes for Senate", email: "team@danareyes.example", count: 88, every_days: 1, first_days_ago: 0, deletes: 5, filed: false,
        subjects: &["Midnight deadline", "Did you see this poll?", "Dana needs you tonight", "One last ask"] },
    Sender { name: "Lakeview Voters Guild", email: "news@lakeviewvoters.example", count: 25, every_days: 5, first_days_ago: 3, deletes: 5, filed: false,
        subjects: &["What's on your ballot", "Meet the candidates", "Election results, town by town"] },
];

type One = (&'static str, &'static str, &'static str, &'static str, i64, bool, bool);

/// name, address, subject, preview, days ago, unread, from a list
const SINGLES: &[One] = &[
    ("Nora Whitfield", "nora@whitfield.example", "Christmas dinner plans", "We're thinking 4 o'clock at our place. Could you bring the rolls again? The kids are asking.", 1, true, false),
    ("June Abernathy", "june.abernathy@neighbors.example", "Spare key", "Found your spare key in my coat pocket! I'll drop it by tomorrow if you're home.", 4, true, false),
    ("Theo Whitfield", "theo@whitfield.example", "Photos from the recital", "Here are the ones that came out best. The third one is my favorite.", 9, true, false),
    ("Larkspur Dental", "frontdesk@larkspurdental.example", "Please confirm your appointment", "You have a cleaning on Tuesday, January 5 at 10:20 am. Reply or call to confirm.", 3, true, true),
    ("Larkspur Dental", "frontdesk@larkspurdental.example", "Your appointment is booked", "Thank you for scheduling your cleaning. We look forward to seeing you.", 13, true, true),
    ("Cedar Valley Credit Union", "statements@cedarvalleycu.example", "Your statement is ready", "Your December statement is available. Sign in from our website or app to view it.", 6, true, true),
    ("Cedar Valley Security", "alert@cedar-valley-verify.example", "Unusual activity: act within 24 hours", "Your account will be closed unless you confirm your details using the link below.", 2, true, false),
    ("Theo Whitfield", "theo.whitfield@quick-mail.example", "Quick favor", "Are you free? I need some gift cards today and can't talk. I'll pay you back.", 2, true, false),
    ("Theo Whitfield", "theo@whitfield.example", "New phone number", "Got a new phone, so here's my new number. The old one stops working on Friday.", 8, true, false),
    ("Social Security Administration", "benefits@ssa-gov-notice.example", "Problem with your benefits", "Your payments will stop on Friday. Open the attached form to keep them.", 3, true, false),
    ("June Abernathy", "june.abernathy@neighbors.example", "Can you help me?", "I need some gift cards for my niece today. I'm in a meeting, so please don't call.", 1, true, false),
    ("Joint Comfort Offers", "news@joint-comfort.example", "You have been selected", "Try our new cream free for 30 days.", 4, true, true),
    ("Grand Prize Center", "winner@grand-prize.example", "You have won", "Claim your reward today.", 1, true, false),
    ("USPS Informed Delivery", "digest@email.informeddelivery.usps.com", "Your Daily Digest is ready to view", "You have 3 mailpieces and 1 package arriving soon.", 0, true, true),
    ("Lakeside Region, Porsche Club", "news@lakeside-region.example", "January drive and lunch", "Meet at the library parking lot at 9 am. Lunch is at noon.", 2, true, true),
    ("Birchwood Clinic", "no-reply@birchwoodclinic.example", "New message from your care team", "Sign in to the patient portal to read it.", 1, true, true),
    ("Martin Oduya", "martin.oduya@example.net", "Question about the piano", "Hello, I saw your notice at the library. Is the piano still available?", 5, true, false),
    ("Cedar Valley Credit Union", "alerts@cedarvalleycu.example", "New sign-in to your account", "Someone signed in from a device we haven't seen before. If it wasn't you, call us.", 1, true, false),
    ("Cedar Valley Credit Union", "statements@cedarvalleycu.example", "Your statement is ready", "Your November statement is available.", 36, false, true),
    ("Cedar Valley Credit Union", "statements@cedarvalleycu.example", "Your statement is ready", "Your October statement is available.", 66, false, true),
    ("Cedar Valley Credit Union", "statements@cedarvalleycu.example", "Your statement is ready", "Your September statement is available.", 97, false, true),
    ("Juniper Street Books", "news@juniperstreetbooks.example", "New in paperback this week", "Six novels our staff can't stop talking about.", 1, true, true),
];
/// Senders whose address failed the mail service's check.
const FORGED: &[&str] = &["alert@cedar-valley-verify.example", "winner@grand-prize.example"];
/// A folder that one sender's mail last went to.
const PETS: (&str, &str) = ("practice-pets", "Pets");
/// Subjects of the messages above that landed in Spam.
const IN_SPAM: &[&str] = &["New phone number", "You have won"];
/// Senders of list mail that gives no standard way to unsubscribe.
const NO_UNSUBSCRIBE: &[&str] = &["news@joint-comfort.example"];

pub fn mailbox(now: DateTime<Utc>) -> Mailbox {
    let mut messages = Vec::new();
    for s in LISTS {
        for i in 0..s.count {
            let subject = s.subjects[(i as usize) % s.subjects.len()];
            messages.push(Message {
                id: format!("{}-{i}", s.email),
                from_name: s.name.into(),
                from_email: s.email.into(),
                subject: subject.into(),
                preview: "View this email in your browser.".into(),
                received_at: now - Duration::days(s.first_days_ago + i * s.every_days) - Duration::minutes(i * 37 % 600),
                bulk: true,
                can_unsubscribe: true,
                trashed: i * s.every_days < 45 && i % 10 < s.deletes,
                filed: s.filed,
                places: vec![if i * s.every_days < 45 && i % 10 < s.deletes { "Trash" } else if s.filed { "Clubs" } else { "Inbox" }.into()],
                auth: Auth::Pass,
                ..Default::default()
            });
        }
    }
    for (i, &(name, email, subject, preview, days, unread, bulk)) in SINGLES.iter().enumerate() {
        messages.push(Message {
            id: format!("one-{i}"),
            from_name: name.into(),
            from_email: email.into(),
            subject: subject.into(),
            preview: preview.into(),
            received_at: now - Duration::days(days) - Duration::hours(i as i64),
            unread,
            bulk,
            can_unsubscribe: bulk && !NO_UNSUBSCRIBE.contains(&email),
            auth: if FORGED.contains(&email) { Auth::Fail } else { Auth::Pass },
            spam: IN_SPAM.contains(&subject),
            places: vec![if IN_SPAM.contains(&subject) { "Spam" } else { "Inbox" }.into()],
            body: unread.then(Body::default),
            ..Default::default()
        });
    }
    let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    Mailbox {
        provider: Provider::Fastmail,
        account: "Practice mailbox".into(),
        web_account: String::new(),
        total: messages.iter().filter(|m: &&Message| !m.trashed && !m.spam).count(),
        messages,
        people: People {
            contacts: set(&["nora@whitfield.example", "theo@whitfield.example"]),
            written_to: set(&["june.abernathy@neighbors.example", "nora@whitfield.example"]),
            rules: Rules::default().0,
            ..Default::default()
        },
        notices: Vec::new(),
        text_notices: Vec::new(),
        folders: vec![KnownFolder { id: PETS.0.into(), path: PETS.1.into() }],
    }
}

/// What a model might write about the mail above, by subject.
pub(crate) fn reading(subject: &str) -> Option<Reading> {
    use {Category::*, Importance::*};
    let (summary, category, importance, folder, caution) = match subject {
        "Christmas dinner plans" => ("Dinner is at 4 o'clock at Nora's. She asks you to bring rolls.", Personal, Act, "practice-family", None),
        "Spare key" => ("June found your spare key and will drop it by tomorrow if you're home.", Personal, Look, "", None),
        "Photos from the recital" => ("Theo sent photos from the recital.", Personal, Wait, "practice-family", None),
        "New phone number" => ("Theo has a new phone number. The old one stops working on Friday.", Personal, Look, "practice-family", None),
        "Can you help me?" => return None,
        "Please confirm your appointment" => ("Confirm your cleaning on Tuesday, January 5 at 10:20 am.", Appointment, Act, "practice-health", None),
        "Your appointment is booked" => ("Your cleaning is booked. There's nothing to do.", Appointment, Wait, "practice-health", None),
        "Your statement is ready" => ("Your December statement is ready to view.", Bill, Look, "practice-bills", None),
        "New sign-in to your account" => ("A new device signed in to your account. Call the credit union if it wasn't you.", Account, Act, "", None),
        "Question about the piano" => ("Martin asks whether the piano is still available.", Personal, Act, "", None),
        "Problem with your benefits" => ("Says your payments stop on Friday unless you open a form.", Account, Look, "", Some(Caution::RiskyLinkOrFile)),
        _ => return None,
    };
    let topic = (!folder.is_empty()).then(|| folder.to_string());
    Some(Reading { summary: Some(summary.into()), category, importance, topic, caution, instructs_ai: false })
}

/// Folders to try filing into. In practice nothing moves anywhere.
pub(crate) fn filing() -> Filing {
    let topic = |id: &str, path: &str, layout| Topic { folder: id.into(), path: path.into(), layout };
    let topics = vec![
        topic("practice-bills", "Bills", Layout::Month(MonthStyle::Name)),
        topic("practice-health", "Health", Layout::Year),
        topic("practice-family", "Family", Layout::Straight),
        topic(PETS.0, PETS.1, Layout::Straight),
    ];
    let last = [("frontdesk@larkspurdental.example", "practice-health"), ("news@pawprintpantry.example", PETS.0)].map(|(sender, topic)| (sender.to_string(), topic.to_string())).into();
    Filing { allowed: true, contacts_allowed: true, topics, last }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn sample_shows_every_kind_of_suggestion() {
        let now = Utc::now();
        let r = crate::analyze::analyze(&mailbox(now), now, true);
        assert_eq!(r.read_known.len(), 3);
        let from = |list: &[ReadItem]| list.iter().map(|i| i.from_email.split('@').next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(from(&r.read_suspicious), ["june.abernathy", "alert", "theo.whitfield", "benefits"],
            "a friend's stolen account, a forged bank, a borrowed name and a false agency");
        assert_eq!(from(&r.likely_spam), ["news"]);
        assert_eq!(r.new_list_mail.iter().map(|i| i.from_name.as_str()).collect::<Vec<_>>(), ["Juniper Street Books"]);
        assert_eq!(from(&r.spam_rescues), ["theo"], "a contact, but not the prize");
        assert_eq!(from(&r.read_urgent), ["alerts"], "the real credit union, not the forged one");
        assert_eq!(from(&r.read_services), ["digest", "statements"]);
        assert_eq!(r.read_check.len(), 5);
        let always = r.read_check.iter().filter(|i| i.always);
        assert_eq!(always.map(|i| i.from_name.as_str()).collect::<BTreeSet<_>>(), ["Birchwood Clinic", "Lakeside Region, Porsche Club", "Larkspur Dental"].into());
        let basis = |e: &str| r.delete_groups.iter().find(|g| g.from_email.starts_with(e)).map(|g| g.basis);
        assert_eq!(basis("deals@"), Some(Basis::Usually));
        assert_eq!(basis("offers@"), Some(Basis::Sometimes));
        assert_eq!(basis("weekly@"), Some(Basis::Volume));
        assert_eq!(basis("list@"), None, "mail she files must stay");
        let rule = |e: &str| r.rules.iter().find(|x| x.from_email.starts_with(e)).map(|x| x.action);
        assert_eq!(rule("deals@"), Some(RuleAction::Trash));
        assert_eq!(rule("news@paw"), Some(RuleAction::Folder), "also sends order mail");
        assert_eq!(rule("digest@"), None, "no rule for a sender that stopped");
    }
}
