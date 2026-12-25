//! Combines the accounts into what the window shows. Known people count in every
//! account. What an account's own mail says, such as what she usually deletes,
//! stays with that account.

use crate::accounts::{Account, Store};
use crate::analyze::analyze;
use crate::marks::Mark;
use crate::{sample, DeleteGroup, People, Provider, ReadItem, Report, RuleIdea};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Overview {
    pub sample: bool,
    /// About no account in particular.
    pub notices: Vec<String>,
    pub accounts: Vec<AccountReport>,
    pub read_known: Vec<ReadItem>,
    pub read_check: Vec<ReadItem>,
    pub read_suspicious: Vec<ReadItem>,
    pub spam_rescues: Vec<ReadItem>,
    pub set_aside: Vec<ReadItem>,
    pub likely_spam: Vec<ReadItem>,
    /// Addresses she marked as known, so the window can offer to remove one.
    pub marked_known: BTreeSet<String>,
    /// The same for senders she said aren't scams, and ones that aren't spam.
    pub marked_not_scam: BTreeSet<String>,
    pub marked_not_spam: BTreeSet<String>,
}

/// What belongs to one account. Empty until it has been checked.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AccountReport {
    pub id: String,
    pub provider: Provider,
    pub address: String,
    pub checked_at: Option<DateTime<Utc>>,
    pub scanned: usize,
    pub notices: Vec<String>,
    pub habits_since: Option<DateTime<Utc>>,
    pub delete_groups: Vec<DeleteGroup>,
    pub rules: Vec<RuleIdea>,
}

impl Overview {
    fn add(&mut self, account: AccountReport, checked_at: DateTime<Utc>, report: Report) {
        for (all, list) in [
            (&mut self.read_known, report.read_known),
            (&mut self.read_check, report.read_check),
            (&mut self.read_suspicious, report.read_suspicious),
            (&mut self.spam_rescues, report.spam_rescues),
            (&mut self.set_aside, report.set_aside),
            (&mut self.likely_spam, report.likely_spam),
        ] {
            all.extend(list.into_iter().map(|item| ReadItem { account: account.id.clone(), ..item }));
            all.sort_by_key(|item| (!item.personal, Reverse(item.received_at)));
        }
        self.accounts.push(AccountReport {
            checked_at: Some(checked_at),
            scanned: report.scanned,
            notices: report.notices,
            habits_since: report.habits_since,
            delete_groups: report.delete_groups,
            rules: report.rules,
            ..account
        });
    }
}

/// Everything known from the last check of each account, without contacting any
/// mail service. None if no account is connected.
pub fn overview(store: &Store, now: DateTime<Utc>) -> Result<Option<Overview>, String> {
    let accounts = store.list()?;
    if accounts.is_empty() {
        return Ok(None);
    }
    let mut all = Overview::default();
    for (marked, mark) in [
        (&mut all.marked_known, Mark::Known),
        (&mut all.marked_not_scam, Mark::NotScam),
        (&mut all.marked_not_spam, Mark::NotSpam),
    ] {
        match store.marks(mark) {
            Ok(found) => *marked = found,
            Err(why) => all.notices.push(why),
        }
    }
    if let Err(why) = store.marks(Mark::MessageNotScam) {
        all.notices.push(why);
    }
    let mut set_aside_problem = None;
    let saved: Vec<_> = accounts.iter().map(|a| (a, store.saved_mailbox(a))).collect();
    let mut everyone = People {
        marked: all.marked_known.clone(),
        not_scam: all.marked_not_scam.clone(),
        not_spam: all.marked_not_spam.clone(),
        ..Default::default()
    };
    for (_, saved) in &saved {
        saved.iter().for_each(|s| everyone.add(&s.mailbox.people));
    }
    for (account, saved) in saved {
        let heading = describe(account);
        match saved {
            Some(mut saved) => {
                saved.mailbox.people = everyone.clone();
                // Reported above if it can't be read.
                let cleared = store.cleared_messages(account).unwrap_or_default();
                let set_aside = store.messages_set_aside(account, now).unwrap_or_else(|why| {
                    set_aside_problem = Some(why);
                    HashMap::new()
                });
                for m in &mut saved.mailbox.messages {
                    m.cleared = cleared.contains(&m.id);
                    m.set_aside = set_aside.get(&m.id).copied();
                }
                all.add(heading, saved.checked_at, analyze(&saved.mailbox, now, false));
            }
            None => all.accounts.push(heading),
        }
    }
    // The same file for every account, so one notice is enough.
    all.notices.extend(set_aside_problem);
    Ok(Some(all))
}

fn describe(account: &Account) -> AccountReport {
    AccountReport { id: account.id(), provider: account.provider, address: account.address.clone(), ..Default::default() }
}

/// The practice mailbox, for when no account is connected.
pub fn practice(now: DateTime<Utc>) -> Overview {
    let mailbox = sample::mailbox(now);
    let account = AccountReport { id: "practice".into(), provider: mailbox.provider, address: mailbox.account.clone(), ..Default::default() };
    let mut all = Overview { sample: true, ..Default::default() };
    all.add(account, now, analyze(&mailbox, now, true));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::phishing::{Auth, Body};
    use crate::review::Choice;
    use crate::{Mailbox, Message};
    use chrono::Duration;

    fn now() -> DateTime<Utc> {
        "2026-12-24T12:00:00Z".parse().unwrap()
    }
    fn message(id: &str, from: &str, days: i64) -> Message {
        Message {
            id: id.into(), thread_id: "T".into(), from_name: "Pat Example".into(), from_email: from.into(), subject: "Hello".into(),
            received_at: now() - Duration::days(days), unread: true, auth: Auth::Pass, body: Some(Body::default()), ..Default::default()
        }
    }
    fn connect(store: &Store, address: &str, contacts: &[&str], messages: Vec<Message>) -> Account {
        let account = Account::new(Provider::Fastmail, address);
        let people = People {
            contacts: contacts.iter().map(|c| c.to_string()).collect(),
            written_to: [address.to_string()].into(),
            own: [address.to_string()].into(),
            ..Default::default()
        };
        let mailbox = Mailbox { web_account: format!("u{}", address.len()), total: messages.len(), messages, people, ..Default::default() };
        store.add(&account).unwrap();
        store.save_mailbox(&account, mailbox, now()).unwrap();
        account
    }
    fn combined(store: &Store) -> Overview {
        overview(store, now()).unwrap().unwrap()
    }
    const FRIEND: &str = "nora@whitfield.example";

    #[test]
    fn the_same_id_in_two_accounts_stays_two_messages() {
        let store = TempStore::new("same-id");
        let a = connect(&store, "a@one.example", &[FRIEND], vec![message("M1", FRIEND, 3)]);
        let b = connect(&store, "bb@two.example", &[], vec![message("M1", FRIEND, 1)]);
        let known = combined(&store).read_known;
        assert_eq!(known.iter().map(|i| i.account.clone()).collect::<Vec<_>>(), [b.id(), a.id()], "newest first, and known in both");
        assert_ne!(known[0].web_address, known[1].web_address);
    }

    #[test]
    fn mail_that_may_be_personal_stays_first_in_the_combined_list() {
        let store = TempStore::new("order");
        let bill = Message { bulk: true, can_unsubscribe: true, subject: "Your invoice".into(), ..message("bill", "news@shop.example", 1) };
        connect(&store, "a@one.example", &[], vec![bill]);
        connect(&store, "b@two.example", &[], vec![message("person", "ann@stranger.example", 5)]);
        let ids: Vec<_> = combined(&store).read_check.into_iter().map(|i| i.id.unwrap()).collect();
        assert_eq!(ids, ["person", "bill"]);
    }

    #[test]
    fn mail_from_her_own_other_address_is_not_a_scam() {
        let store = TempStore::new("own");
        // Her name comes with both accounts' mail, and she writes from a third address too.
        connect(&store, "me@one.example", &[], vec![message("1", "me@two.example", 1), message("2", "me@work.example", 2)]);
        connect(&store, "me@two.example", &[], vec![message("3", "me@one.example", 1)]);
        assert!(combined(&store).read_suspicious.is_empty());
    }

    #[test]
    fn a_companys_history_stays_with_its_account() {
        let store = TempStore::new("history");
        let opened = |id: &str, days| Message { unread: false, ..message(id, "service@partner.example", days) };
        let posing = Message { from_name: "PayPal".into(), ..message("new", "service@partner.example", 1) };
        connect(&store, "a@one.example", &[], vec![opened("1", 5), opened("2", 20), opened("3", 40)]);
        connect(&store, "b@two.example", &[], vec![posing]);
        assert_eq!(combined(&store).read_suspicious.len(), 1);
    }

    #[test]
    fn a_scam_found_by_its_text_is_still_one_when_reopened() {
        let store = TempStore::new("reopen");
        let scam = Message { body: Some(Body { password_box: true, ..Default::default() }), ..message("1", FRIEND, 1) };
        connect(&store, "a@one.example", &[FRIEND], vec![scam]);
        let all = combined(&store);
        assert_eq!((all.read_suspicious.len(), all.read_known.len()), (1, 0));
    }

    #[test]
    fn someone_newly_known_is_not_rescued_from_spam_unread() {
        let store = TempStore::new("rescue");
        let spam = |body| Message { spam: true, body, ..message("1", FRIEND, 1) };
        connect(&store, "a@one.example", &[], vec![spam(None)]);
        connect(&store, "b@two.example", &[FRIEND], vec![]);
        assert!(combined(&store).spam_rescues.is_empty());
        connect(&store, "a@one.example", &[], vec![spam(Some(Body::default()))]);
        assert_eq!(combined(&store).spam_rescues.len(), 1);
    }

    #[test]
    fn an_unchecked_account_and_damaged_marks_are_reported_beside_the_rest() {
        let store = TempStore::new("partial");
        connect(&store, "a@one.example", &[FRIEND], vec![message("1", FRIEND, 1)]);
        store.add(&Account::new(Provider::Gmail, "new@gmail.example")).unwrap();
        store.mark_sender(Mark::Known, "x@y.example").unwrap();
        assert!(combined(&store).marked_known.contains("x@y.example"));
        std::fs::write(store.file(Mark::Known.file()), "[").unwrap();
        let all = combined(&store);
        assert_eq!(all.read_known.len(), 1);
        assert_eq!(all.accounts.iter().map(|a| a.checked_at).collect::<Vec<_>>(), [Some(now()), None]);
        assert!(all.notices[0].contains("marked as known is damaged"));
    }

    #[test]
    fn a_message_said_not_to_be_a_scam_moves_until_that_is_taken_back() {
        let store = TempStore::new("not-scam");
        const SHOP: &str = "service@partner.example";
        let posing = |id: &str| Message { from_name: "PayPal".into(), ..message(id, SHOP, 1) };
        let account = connect(&store, "a@one.example", &[], vec![posing("1"), posing("2")]);
        let forged = Message { auth: Auth::Unclear, ..posing("3") };
        connect(&store, "b@two.example", &[], vec![posing("1"), forged]);
        let before = combined(&store);
        assert!(before.read_suspicious.len() == 4 && before.read_suspicious.iter().all(|i| i.can_clear && !i.cleared));

        // Without a confirmed address, only that message is cleared.
        store.mark_not_scam(&account.id(), "1", None).unwrap();
        let one = combined(&store);
        assert_eq!((one.read_suspicious.len(), one.read_check.len()), (3, 1));
        assert!(one.read_check[0].cleared && !one.read_check[0].can_clear);

        // With one, so is the sender's other confirmed mail, in every account.
        store.mark_not_scam(&account.id(), "1", Some(SHOP)).unwrap();
        let sender = combined(&store);
        assert_eq!(sender.read_suspicious.iter().map(|i| i.id.as_deref().unwrap()).collect::<Vec<_>>(), ["3"]);
        assert!(sender.marked_not_scam.contains(SHOP));

        store.unmark_not_scam(&account.id(), "1", SHOP).unwrap();
        assert_eq!(combined(&store).read_suspicious.len(), 4);
    }

    #[test]
    fn a_message_set_aside_leaves_one_list_and_later_comes_back() {
        let store = TempStore::new("set-aside");
        let a = connect(&store, "a@one.example", &[FRIEND], vec![message("M1", FRIEND, 3), message("M2", FRIEND, 2)]);
        let b = connect(&store, "b@two.example", &[], vec![message("M1", FRIEND, 1)]);
        store.set_aside(&a.id(), "M1", Choice::Done.at(now())).unwrap();
        store.set_aside(&a.id(), "M2", Choice::Later.at(now())).unwrap();
        let all = combined(&store);
        assert_eq!(all.read_known.iter().map(|i| i.account.as_str()).collect::<Vec<_>>(), [b.id()], "same id, other account");
        assert_eq!(all.set_aside.iter().map(|i| i.id.as_deref().unwrap()).collect::<Vec<_>>(), ["M2", "M1"]);

        let tomorrow = overview(&store, now() + Duration::days(1)).unwrap().unwrap();
        assert_eq!((tomorrow.read_known.len(), tomorrow.set_aside.len()), (2, 1));
        store.set_aside(&a.id(), "M1", Choice::PutBack.at(now())).unwrap();
        assert_eq!(combined(&store).read_known.len(), 2);

        std::fs::write(store.file(crate::review::FILE), "{").unwrap();
        let damaged = combined(&store);
        assert_eq!((damaged.read_known.len(), damaged.notices.len()), (3, 1));
    }

    #[test]
    fn the_practice_mailbox_has_nothing_to_open() {
        let all = practice(now());
        assert!(all.sample && !all.read_known.is_empty() && !all.accounts[0].rules.is_empty());
        assert!(all.read_known.iter().all(|i| i.id.is_none()));
    }
}
