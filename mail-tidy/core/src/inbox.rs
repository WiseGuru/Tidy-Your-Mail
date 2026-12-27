//! A group for every message in the inbox, for the phone app. The desktop lists
//! only recent unread mail; a mail client that did that would hide the rest.
//!
//! `analyze::Sorter` decides, as it does for the desktop. What the desktop lists
//! nowhere is in `Group::Rest`.

use crate::analyze::{could_be_listed, habits_since, is_old, spam_rescues, Place, Placed, Sorter, SpamSigns};
use crate::automated::Senders;
use crate::phishing::Known;
use crate::{DateTime, Mailbox, Message, ReadItem, Utc};
use std::collections::HashSet;

/// In the order the inbox shows them. The last two have screens of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Contacts,
    OthersKnown,
    ActSoon,
    FoundInSpam,
    NotSure,
    Services,
    /// Newsletters and everything else.
    Rest,
    PossibleScams,
    LikelySpam,
}

#[derive(Clone, Debug)]
pub struct Sorted {
    pub id: String,
    pub group: Group,
    pub item: ReadItem,
    /// The desktop would list it under Worth reading or Review: unread, recent and not put aside.
    pub is_new: bool,
}

impl Sorted {
    /// Whether an AI model may see it, if the person turned that on. The desktop has
    /// the same limits in `ai::run::Waiting::find`.
    pub fn ai_may_read(&self) -> bool {
        !matches!(self.group, Group::PossibleScams | Group::LikelySpam) && !self.item.aimed_at_ai
    }
}

/// One entry for each message whose id is in `inbox`, and one for each message in
/// Spam that looks genuine. The mailbox needs the other mail too, because that
/// shows who the person knows.
pub fn sort(mailbox: &Mailbox, inbox: &HashSet<String>, now: DateTime<Utc>) -> Vec<Sorted> {
    let (spam, messages): (Vec<&Message>, Vec<&Message>) = mailbox.messages.iter().partition(|m| m.spam);
    let known = Known::new(&mailbox.messages, &mailbox.people, now);
    let senders = Senders::new(&messages);
    let sorter = Sorter::new(mailbox, &messages, &known, &senders, habits_since(&messages, now));
    let spam_signs = SpamSigns::new(&sorter, &messages, now);

    let in_inbox = messages.iter().filter(|m| inbox.contains(&m.id)).map(|m| {
        let Placed { place, mut item, only_while_recent } = sorter.place(m);
        let group = match place {
            Place::Suspicious => Group::PossibleScams,
            Place::Urgent => Group::ActSoon,
            Place::Known if item.contact => Group::Contacts,
            Place::Known => Group::OthersKnown,
            Place::Services => Group::Services,
            Place::Personal | Place::Automated => Group::NotSure,
            Place::Rest => match spam_signs.reasons(m) {
                Some(reasons) => {
                    (item.reasons, item.can_say_not_spam) = (reasons, true);
                    Group::LikelySpam
                }
                None => Group::Rest,
            },
        };
        let is_new = group != Group::Rest && item.set_aside.is_none() && could_be_listed(m, &mailbox.people, now) && !(only_while_recent && is_old(m, now));
        Sorted { id: m.id.clone(), group, item, is_new }
    });
    let rescued = spam_rescues(mailbox, &spam, &known).into_iter().map(|(m, item)| Sorted { id: m.id.clone(), is_new: item.set_aside.is_none(), group: Group::FoundInSpam, item });
    in_inbox.chain(rescued).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::{analyze, tests::{every_case, now, FRIEND}};
    use crate::custom_rules::{CustomRule, RuleList};
    use crate::phishing::{Auth, Body};
    use chrono::Duration;

    fn group_of_last(mailbox: &Mailbox) -> (Group, ReadItem) {
        let id = mailbox.messages.last().unwrap().id.clone();
        let mut sorted = sort(mailbox, &HashSet::from([id.clone()]), now());
        assert_eq!(sorted.len(), 1, "exactly one group");
        let only = sorted.remove(0);
        assert_eq!(only.id, id);
        (only.group, only.item)
    }

    /// The desktop list that has the message, and what stands beside it there.
    fn on_desktop(mailbox: &Mailbox) -> Option<(Group, Vec<String>)> {
        let mut r = analyze(mailbox, now(), false);
        let lists = [
            (Group::OthersKnown, &mut r.read_known), (Group::ActSoon, &mut r.read_urgent), (Group::Services, &mut r.read_services),
            (Group::NotSure, &mut r.read_check), (Group::PossibleScams, &mut r.read_suspicious), (Group::LikelySpam, &mut r.likely_spam),
        ];
        let found = lists.into_iter().find_map(|(group, list)| list.pop().map(|item| (group, item)))?;
        let group = if found.1.contact && found.0 == Group::OthersKnown { Group::Contacts } else { found.0 };
        Some((group, found.1.reasons))
    }

    #[test]
    fn every_message_has_one_group_and_the_desktop_agrees() {
        every_case(|name, mailbox| {
            let (group, item) = group_of_last(&mailbox);
            let mut plain = mailbox.clone();
            plain.messages.last_mut().unwrap().set_aside = None;
            if let Some((list, reasons)) = on_desktop(&plain) {
                assert_eq!((group, &item.reasons), (list, &reasons), "{name}");
            }
            let suspected = group == Group::PossibleScams;
            assert_eq!((item.can_clear, item.can_file, item.can_set_aside), (suspected, !suspected, !suspected), "{name}");
        });
    }

    #[test]
    fn an_ads_rule_moves_only_mail_that_nothing_speaks_for() {
        let words = ["dinner", "invoice", "unexpected login", "shipped", "selected"].map(String::from);
        let ads = CustomRule { name: "Ads".into(), words: words.into(), list: RuleList::Ads, ..Default::default() };
        every_case(|name, mut mailbox| {
            let (before, _) = group_of_last(&mailbox);
            mailbox.people.rules.insert(ads.clone());
            let (after, item) = group_of_last(&mailbox);
            let last = mailbox.messages.last().unwrap();
            let matters = mailbox.people.know(&last.from_email) || last.cleared || last.pinned || last.auth == Auth::Fail;
            assert!(after == before || after == Group::Rest, "{name}");
            if matters || matches!(before, Group::PossibleScams | Group::ActSoon | Group::LikelySpam) {
                assert_eq!(after, before, "{name}");
            }
            // Never on the desktop, and slow to look through.
            if !last.unread || last.auth == Auth::Fail {
                return;
            }
            let listed = analyze(&mailbox, now(), false).ads_by_rule;
            assert!(listed.is_empty() || after == Group::Rest && item.rule == listed[0].rule, "{name}");
        });
    }

    #[test]
    fn a_newsletter_in_her_contacts_that_she_deletes_is_with_services() {
        const LETTER: &str = "access@paper.example";
        let mail = |from: &str, trashed: bool, days: i64| Message {
            id: format!("{from}{days}"), from_email: from.into(), auth: Auth::Pass, bulk: true, trashed, received_at: now() - Duration::days(days), ..Default::default()
        };
        let group = |deleted: i64| {
            let mut messages: Vec<Message> = (1..=10).map(|n| mail("other@shop.example", true, n)).collect();
            messages.extend((1..=10).map(|n| mail(LETTER, n <= deleted, n)));
            messages.push(mail(LETTER, false, 0));
            let mut mailbox = Mailbox { messages, ..Default::default() };
            mailbox.people.contacts.insert(LETTER.into());
            group_of_last(&mailbox).0
        };
        assert_eq!((group(9), group(2)), (Group::Services, Group::Contacts));
    }

    #[test]
    fn opening_a_message_does_not_move_it() {
        every_case(|name, mut mailbox| {
            // Choosing Done or Later is more than opening.
            if mailbox.messages.last().unwrap().set_aside.is_some() {
                return;
            }
            let mut group = |unread| {
                mailbox.messages.last_mut().unwrap().unread = unread;
                group_of_last(&mailbox).0
            };
            assert_eq!(group(true), group(false), "{name}");
        });
    }

    fn message(id: &str, days: i64) -> Message {
        Message { id: id.into(), from_email: "ann@stranger.example".into(), subject: "Lunch".into(), received_at: now() - Duration::days(days), auth: Auth::Pass, ..Default::default() }
    }

    #[test]
    fn a_letter_from_a_stranger_does_not_become_a_newsletter_with_age() {
        for days in [1, 20, 400] {
            let mailbox = Mailbox { messages: vec![message("1", days)], ..Default::default() };
            assert_eq!(group_of_last(&mailbox).0, Group::NotSure, "{days} days");
        }
    }

    #[test]
    fn only_the_inbox_and_real_mail_in_spam_are_sorted() {
        let friend = |id: &str, body| Message { from_email: FRIEND.into(), spam: true, body, ..message(id, 1) };
        let messages = vec![message("inbox", 1), message("filed", 1), friend("genuine", Some(Body::default())), friend("unread text", None)];
        let mut mailbox = Mailbox { messages, ..Default::default() };
        mailbox.people.contacts.insert(FRIEND.into());
        let sorted = sort(&mailbox, &HashSet::from(["inbox".to_string()]), now());
        let groups: Vec<_> = sorted.iter().map(|s| (s.id.as_str(), s.group)).collect();
        assert_eq!(groups, [("inbox", Group::NotSure), ("genuine", Group::FoundInSpam)]);
    }

    #[test]
    fn a_message_without_a_sender_is_still_shown() {
        let mailbox = Mailbox { messages: vec![Message { from_email: String::new(), ..message("1", 1) }], ..Default::default() };
        assert_eq!(group_of_last(&mailbox).0, Group::NotSure);
    }
}
