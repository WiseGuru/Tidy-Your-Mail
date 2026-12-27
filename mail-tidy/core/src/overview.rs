//! Combines the accounts into what the window shows. Known people count in every
//! account. What an account's own mail says, such as what she usually deletes,
//! stays with that account.

use crate::accounts::{Account, Store};
use crate::ai::folders::FolderChoices;
use crate::ai::question::Importance;
use crate::ai::reading::{Note, Readings};
use crate::ai::settings::Choice;
use crate::analyze::{analyze, listed_by, normalized};
use crate::custom_rules::{CustomRule, RuleList};
use crate::filing::{Filing, Topic};
use crate::flags::Flag;
use crate::marks::Mark;
use crate::phishing::MAX_SITES;
use crate::site_checks::{any_malicious, SiteChecks, MALICIOUS};
use crate::themes::{self, Themes};
use crate::{sample, DeleteGroup, FolderIdea, KnownFolder, Mailbox, People, Provider, ReadItem, Report, RuleAction, RuleIdea};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Overview {
    pub sample: bool,
    /// About no account in particular.
    pub notices: Vec<String>,
    pub accounts: Vec<AccountReport>,
    pub read_known: Vec<ReadItem>,
    pub read_urgent: Vec<ReadItem>,
    pub read_services: Vec<ReadItem>,
    pub read_check: Vec<ReadItem>,
    pub read_unverified: Vec<ReadItem>,
    pub read_suspicious: Vec<ReadItem>,
    pub spam_rescues: Vec<ReadItem>,
    pub set_aside: Vec<ReadItem>,
    pub likely_spam: Vec<ReadItem>,
    pub ads_by_rule: Vec<ReadItem>,
    pub new_list_mail: Vec<ReadItem>,
    /// Addresses she marked as known, so the window can offer to remove one.
    pub marked_known: BTreeSet<String>,
    /// The same for senders she said aren't scams, and ones that aren't spam.
    pub marked_not_scam: BTreeSet<String>,
    pub marked_not_spam: BTreeSet<String>,
    /// Senders covered by a flag, by address.
    pub flagged_senders: BTreeMap<String, Flag>,
    /// Where flagged scams led.
    pub flagged_sites: BTreeSet<String>,
    /// Her own rules for where mail is listed.
    pub custom_rules: BTreeSet<CustomRule>,
    /// Themes of her own, and what she chose for senders.
    pub themes: Themes,
    /// Every theme there is.
    pub theme_names: Vec<String>,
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
    /// She allowed the app to file this account's mail and mark it as read.
    pub changes: bool,
    /// She allowed the app to take secrets out of this account's contacts.
    pub contact_changes: bool,
    /// Senders of list mail that nothing has a theme for, which an AI model could sort.
    pub unsorted: usize,
    pub topics: Vec<Topic>,
}

impl Overview {
    fn add(&mut self, account: AccountReport, checked_at: DateTime<Utc>, report: Report, filing: &Filing, found: &Found) {
        for (all, list) in [
            (&mut self.read_known, report.read_known),
            (&mut self.read_urgent, report.read_urgent),
            (&mut self.read_services, report.read_services),
            (&mut self.read_check, report.read_check),
            (&mut self.read_unverified, report.read_unverified),
            (&mut self.read_suspicious, report.read_suspicious),
            (&mut self.spam_rescues, report.spam_rescues),
            (&mut self.set_aside, report.set_aside),
            (&mut self.likely_spam, report.likely_spam),
            (&mut self.ads_by_rule, report.ads_by_rule),
            (&mut self.new_list_mail, report.new_list_mail),
        ] {
            all.extend(list.into_iter().map(|item| for_window(item, &account, filing, found)));
            all.sort_by_key(|item| (turn(item), !item.personal, Reverse(item.received_at)));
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

/// The AI's say in the order, which is only ever within one list.
fn turn(item: &ReadItem) -> u8 {
    match item.ai.as_ref().and_then(|ai| ai.importance) {
        Some(Importance::Act) => 0,
        Some(Importance::Look) | None => 1,
        Some(Importance::Wait) => 2,
    }
}

/// What was found out about an account's messages since they were fetched.
#[derive(Default)]
struct Found {
    readings: Readings,
    sites: SiteChecks,
}

fn for_window(item: ReadItem, account: &AccountReport, filing: &Filing, found: &Found) -> ReadItem {
    let can_file = item.can_file && filing.allowed;
    let destinations = if can_file { filing.destinations(item.received_at) } else { Vec::new() };
    // The rules may have come to suspect a message since the model read it.
    let read = item.id.as_ref().filter(|_| item.can_set_aside).and_then(|id| found.readings.get(id));
    let reading = read.and_then(|r| r.reading.as_ref());
    let site_checks = item.id.as_ref().and_then(|id| found.sites.get(id).cloned()).unwrap_or_default();
    let malicious = any_malicious(&site_checks);
    let mut sites = item.sites;
    // The rules offer a check only where they have doubts of their own.
    let doubted: Vec<&String> = if reading.is_some_and(|r| r.caution.is_some()) { item.linked.iter().take(MAX_SITES).collect() } else { Vec::new() };
    let suggested = read.and_then(|r| r.check_next.as_ref()).filter(|site| item.linked.contains(site));
    for site in doubted.into_iter().chain(suggested).chain(site_checks.iter().map(|c| &c.site)) {
        if !sites.contains(site) {
            sites.push(site.clone());
        }
    }
    ReadItem {
        account: account.id.clone(),
        can_file,
        can_trash: item.can_trash && filing.allowed,
        can_rescue: item.can_rescue && filing.allowed,
        ai: reading.map(|r| Note::new(r, &destinations, malicious)),
        reasons: item.reasons.into_iter().chain(malicious.then(|| MALICIOUS.to_string())).collect(),
        check_next: suggested.cloned(),
        sites,
        site_checks,
        destinations,
        last_topic: filing.last_topic(&item.from_email).filter(|_| can_file),
        ..item
    }
}

/// Names a folder for each filter that needs one, where the mail itself didn't show it.
fn name_folders(report: &mut Report, mailbox: &Mailbox, filing: &Filing, by_ai: &FolderChoices) {
    for rule in report.rules.iter_mut().filter(|r| r.action == RuleAction::Folder) {
        if let Some(theme) = &rule.theme {
            let named = |f: &&KnownFolder| normalized(f.path.rsplit(" > ").next().unwrap_or_default()) == normalized(&theme.name);
            rule.theme_folder = mailbox.folders.iter().find(named).map(|f| f.path.clone());
        }
        if rule.folder.is_some() {
            continue;
        }
        let path = |id: &str| mailbox.folders.iter().find(|f| f.id == id).map(|f| f.path.clone());
        let last = filing.last_topic(&rule.from_email).and_then(|id| path(&id)).map(|path| FolderIdea { path, reason: "You last filed this sender's mail there.".into(), by_ai: false });
        // The theme names a folder that all of its senders can share.
        let by_ai = rule.theme.is_none().then_some(by_ai);
        rule.folder = last.or_else(|| by_ai?.get(&rule.from_email).and_then(|id| path(id)).map(|path| FolderIdea { path, reason: "Suggested by AI.".into(), by_ai: true }));
    }
}

/// One account with the mail from its last check, if there was one. The mail has
/// everything she said about it filled in.
pub(crate) struct Recalled {
    pub account: Account,
    pub filing: Filing,
    pub saved: Option<(DateTime<Utc>, Mailbox)>,
}

/// Everything known from the last check of each account, without contacting any
/// mail service. None if no account is connected.
pub fn overview(store: &Store, now: DateTime<Utc>) -> Result<Option<Overview>, String> {
    let Some((mut all, accounts)) = recall(store, now)? else { return Ok(None) };
    let reads = store.ai_settings().map(|s| s.choice != Choice::Off).unwrap_or_else(|why| {
        all.notices.push(why);
        false
    });
    for Recalled { account, filing, saved } in accounts {
        let heading = describe(&account, &filing);
        let Some((checked_at, mailbox)) = saved else {
            all.accounts.push(heading);
            continue;
        };
        let found = Found { readings: if reads { store.readings(&account) } else { Readings::new() }, sites: store.site_checks(&account) };
        let heading = AccountReport { unsorted: themes::unsorted(&mailbox, &all.themes).len(), ..heading };
        let mut report = analyze(&mailbox, now, false);
        name_folders(&mut report, &mailbox, &filing, &if reads { store.folder_choices(&account) } else { FolderChoices::new() });
        all.add(heading, checked_at, report, &filing, &found);
    }
    Ok(Some(all))
}

/// Every account, and an overview with only what she said and what went wrong. None if
/// no account is connected.
pub(crate) fn recall(store: &Store, now: DateTime<Utc>) -> Result<Option<(Overview, Vec<Recalled>)>, String> {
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
    let flags = store.flags().unwrap_or_else(|why| {
        all.notices.push(why);
        Default::default()
    });
    all.flagged_senders = flags.senders.clone();
    all.flagged_sites = flags.sites.clone();
    all.custom_rules = store.custom_rules().unwrap_or_else(|why| {
        all.notices.push(why);
        Default::default()
    });
    all.themes = store.themes().unwrap_or_else(|why| {
        all.notices.push(why);
        Default::default()
    });
    all.theme_names = all.themes.names();
    let (mut set_aside_problem, mut filing_problem) = (None, None);
    let saved: Vec<_> = accounts.into_iter().map(|a| (store.saved_mailbox(&a), a)).collect();
    let mut everyone = People {
        marked: all.marked_known.clone(),
        not_scam: all.marked_not_scam.clone(),
        not_spam: all.marked_not_spam.clone(),
        flagged: all.flagged_senders.clone(),
        flagged_sites: all.flagged_sites.clone(),
        rules: all.custom_rules.clone(),
        ..Default::default()
    };
    for (saved, _) in &saved {
        saved.iter().for_each(|s| everyone.add(&s.mailbox.people));
    }
    let mut recalled = Vec::new();
    for (saved, account) in saved {
        let filing = store.filing(&account).unwrap_or_else(|why| {
            filing_problem = Some(why);
            Filing::default()
        });
        let saved = saved.map(|mut saved| {
            saved.mailbox.people = everyone.clone();
            // Reported above if it can't be read.
            let cleared = store.cleared_messages(&account).unwrap_or_default();
            let set_aside = store.messages_set_aside(&account, now).unwrap_or_else(|why| {
                set_aside_problem = Some(why);
                HashMap::new()
            });
            let mut flagged = flags.on_messages(&account);
            for m in &mut saved.mailbox.messages {
                m.recall(cleared.contains(&m.id), flagged.remove(&m.id));
                m.set_aside = set_aside.get(&m.id).cloned();
            }
            themes::fill(&mut saved.mailbox, &all.themes, &store.theme_choices(&account));
            (saved.checked_at, saved.mailbox)
        });
        recalled.push(Recalled { account, filing, saved });
    }
    // The same files for every account, so one notice each is enough.
    all.notices.extend(set_aside_problem.into_iter().chain(filing_problem));
    Ok(Some((all, recalled)))
}

/// Earlier mail that a rule would have listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RuleMatches {
    pub count: usize,
    /// A few of the newest.
    pub examples: Vec<RuleMatch>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleMatch {
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub received_at: DateTime<Utc>,
}

const MAX_EXAMPLES: usize = 5;

/// What a rule would have listed so far, in every account and including deleted mail.
/// The app's own rules decide that, as they will once it is saved. `was` is the name of
/// the rule that it replaces.
pub fn rule_matches(store: &Store, rule: CustomRule, was: Option<&str>, now: DateTime<Utc>) -> Result<RuleMatches, String> {
    let rule = rule.cleaned()?;
    let mut found: Vec<RuleMatch> = Vec::new();
    for Recalled { saved, .. } in recall(store, now)?.map(|(_, accounts)| accounts).unwrap_or_default() {
        let Some((_, mut mailbox)) = saved else { continue };
        // One for mail to read counts for more than one for Ads.
        mailbox.people.rules.retain(|r| r.list == RuleList::Read && rule.list == RuleList::Ads && was != Some(r.name.as_str()) && r.name != rule.name);
        mailbox.people.rules.insert(rule.clone());
        found.extend(listed_by(&mailbox, &rule, now).into_iter().map(|m| RuleMatch {
            from_name: m.from_name.clone(), from_email: m.from_email.clone(), subject: m.subject.clone(), received_at: m.received_at,
        }));
    }
    found.sort_by_key(|m| Reverse(m.received_at));
    let count = found.len();
    found.truncate(MAX_EXAMPLES);
    Ok(RuleMatches { count, examples: found })
}

fn describe(account: &Account, filing: &Filing) -> AccountReport {
    AccountReport {
        id: account.id(),
        provider: account.provider,
        address: account.address.clone(),
        changes: filing.allowed,
        contact_changes: filing.contacts_allowed,
        topics: filing.topics.clone(),
        ..Default::default()
    }
}

/// The practice mailbox, for when no account is connected.
pub fn practice(now: DateTime<Utc>) -> Overview {
    let mut mailbox = sample::mailbox(now);
    themes::fill(&mut mailbox, &Themes::default(), &Default::default());
    let filing = sample::filing();
    let account = AccountReport { id: "practice".into(), ..describe(&Account { provider: mailbox.provider, address: mailbox.account.clone() }, &filing) };
    let mut all = Overview { sample: true, custom_rules: mailbox.people.rules.clone(), theme_names: Themes::default().names(), ..Default::default() };
    let mut report = analyze(&mailbox, now, true);
    name_folders(&mut report, &mailbox, &filing, &FolderChoices::new());
    all.add(account, now, report, &filing, &Found::default());
    // Practice mail has no ids, so what was written about it is found by subject.
    for list in [&mut all.read_known, &mut all.read_urgent, &mut all.read_services, &mut all.read_check, &mut all.spam_rescues] {
        for item in list.iter_mut() {
            item.ai = sample::reading(&item.subject).map(|r| Note::new(&r, &item.destinations, false));
        }
        list.sort_by_key(turn);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::phishing::{Auth, Body};
    use crate::filing::{Destination, Folder, Folders, Layout, Role};
    use crate::review::{Choice, SetAside};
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
    fn the_topic_a_senders_mail_last_went_to_is_the_folder_to_suggest() {
        const PLANTS: &str = "news@plants.example";
        let store = TempStore::new("folder-idea");
        let account = connect(&store, "a@one.example", &[], (0..40).map(|n| Message { id: format!("p{n}"), bulk: true, unread: false, ..message("", PLANTS, 20 + n) }).collect());
        let folders = Folders(vec![Folder { id: "g".into(), parent: None, name: "Garden".into(), role: Role::Folder }]);
        store.save_topic(&account, &folders, "g", Layout::Straight).unwrap();
        store.remember_topic(&account, PLANTS, "g").unwrap();
        let idea = || combined(&store).accounts[0].rules[0].folder.clone();
        assert_eq!(idea(), None, "the last check found no such folder");
        let mut saved = store.saved_mailbox(&account).unwrap().mailbox;
        saved.folders = folders.known();
        store.save_mailbox(&account, saved, now()).unwrap();
        let idea = idea().unwrap();
        assert_eq!((idea.path.as_str(), idea.by_ai), ("Garden", false));
    }

    #[test]
    fn a_rule_can_be_tried_on_earlier_mail_before_it_is_saved() {
        const CLUB: &str = "news@club.example";
        let store = TempStore::new("rule-matches");
        let club = |id: &str, days| Message { bulk: true, unread: false, subject: "Seed swap".into(), ..message(id, CLUB, days) };
        let mail = vec![club("1", 2), Message { trashed: true, ..club("2", 3) }, Message { spam: true, ..club("3", 1) }, Message { flag: None, ..message("4", FRIEND, 1) }];
        let account = connect(&store, "a@one.example", &[FRIEND], mail);
        let rule = |list, from: &str| CustomRule { name: "Club".into(), words: vec!["Seed swap".into()], from: vec![from.into()], list, ..Default::default() };
        let count = |rule: CustomRule| rule_matches(&store, rule, None, now()).unwrap().count;
        let all = rule_matches(&store, rule(RuleList::Ads, "x.example"), None, now()).unwrap();
        assert_eq!((all.count, all.examples[0].from_email.as_str()), (2, CLUB));
        assert_eq!(count(rule(RuleList::Read, "x.example")), 2);
        assert_eq!(count(rule(RuleList::Ads, FRIEND)), 2, "someone she knows stays where they are");
        assert_eq!(count(rule(RuleList::Read, FRIEND)), 3);
        store.flag(&account.id(), "1", Flag::Scam, None).unwrap();
        assert_eq!(count(rule(RuleList::Read, "x.example")), 1, "a scam isn't moved");
        store.save_rule(CustomRule { name: "Swaps".into(), ..rule(RuleList::Read, "") }, None).unwrap();
        assert_eq!(count(rule(RuleList::Ads, "x.example")), 0, "her other rule counts for more");
        assert!(rule_matches(&store, CustomRule::default(), None, now()).is_err());
        assert!(!store.custom_rules().unwrap().iter().any(|r| r.name == "Club"), "nothing is saved");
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

    fn ids(list: &[ReadItem]) -> Vec<&str> {
        list.iter().map(|i| i.id.as_deref().unwrap()).collect()
    }

    #[test]
    fn a_scam_she_flags_is_listed_as_one_and_so_is_its_senders_other_mail() {
        const TRICK: &str = "ann@trick.example";
        let store = TempStore::new("flag-scam");
        let forged = Message { auth: Auth::Unclear, ..message("forged", TRICK, 3) };
        let neighbor = Message { from_name: "Bo".into(), ..message("neighbor", "bo@trick.example", 4) };
        let account = connect(&store, "a@one.example", &[], vec![message("1", TRICK, 1), message("2", TRICK, 2), forged, neighbor]);
        assert_eq!(combined(&store).read_check.len(), 4);

        store.flag(&account.id(), "1", Flag::Scam, None).unwrap();
        let one = combined(&store);
        assert_eq!((ids(&one.read_suspicious), one.read_check.len()), (vec!["1"], 3), "only this message");
        assert_eq!(one.read_suspicious[0].reasons, ["You flagged this as a scam"]);

        store.flag(&account.id(), "1", Flag::Scam, Some(TRICK)).unwrap();
        let all = combined(&store);
        assert_eq!(ids(&all.read_suspicious), ["1", "2", "forged"]);
        assert_eq!(all.read_suspicious[1].reasons, ["You flagged this sender as a scam"]);
        let neighbor = &all.read_check[0];
        assert!(neighbor.reasons.iter().any(|r| r.contains("same place")), "a sign, but not enough alone");
        assert_eq!(neighbor.sender.noticed.len(), 1, "an AI model is told");

        assert!(store.unflag(&account.id(), "1").unwrap());
        assert_eq!(combined(&store).read_check.len(), 4);
    }

    #[test]
    fn a_scammer_who_changes_address_but_not_site_is_found_in_every_account() {
        let store = TempStore::new("flag-sites");
        let link = |host: &str| crate::phishing::Link { host: host.into(), shown: None, asks: true };
        let trick = |id: &str, from: &str| Message { from_name: "Ann".into(), body: Some(Body { links: vec![link("pay.trick.example")], ..Default::default() }), ..message(id, from, 1) };
        let account = connect(&store, "a@one.example", &[], vec![trick("1", "x@first.example")]);
        connect(&store, "b@two.example", &[], vec![trick("2", "y@second.example"), message("3", "z@third.example", 2)]);
        let found = combined(&store).read_check.into_iter().find(|i| i.id.as_deref() == Some("1")).unwrap();
        assert_eq!(found.scam_sites, ["trick.example"]);

        store.flag_scam(&account.id(), "1", None, &found.scam_sites).unwrap();
        let all = combined(&store);
        assert_eq!((ids(&all.read_suspicious).len(), ids(&all.read_check)), (2, vec!["3"]));
        let own = all.read_suspicious.iter().find(|i| i.id.as_deref() == Some("1")).unwrap();
        assert_eq!(own.reasons, ["You flagged this as a scam"], "it isn't compared with itself");
        assert!(all.flagged_sites.contains("trick.example"));
        store.unflag(&account.id(), "1").unwrap();
        assert!(combined(&store).read_suspicious.is_empty());
    }

    #[test]
    fn a_flag_counts_for_more_than_an_earlier_mark_and_gives_it_back() {
        let store = TempStore::new("flag-over-mark");
        const SHOP: &str = "service@partner.example";
        let posing = Message { from_name: "PayPal".into(), ..message("1", SHOP, 1) };
        let account = connect(&store, "a@one.example", &[FRIEND], vec![posing, message("2", FRIEND, 2)]);
        store.mark_not_scam(&account.id(), "1", Some(SHOP)).unwrap();
        store.flag(&account.id(), "1", Flag::Scam, Some(SHOP)).unwrap();
        // Mail from a contact can be flagged too, when their account was broken into.
        store.flag(&account.id(), "2", Flag::Scam, None).unwrap();
        let flagged = combined(&store);
        assert_eq!(ids(&flagged.read_suspicious), ["1", "2"]);
        assert!(flagged.read_suspicious.iter().all(|i| !i.cleared && i.can_say_real));
        for id in ["1", "2"] {
            store.unflag(&account.id(), id).unwrap();
        }
        let back = combined(&store);
        assert!(back.read_suspicious.is_empty() && back.read_check[0].cleared && back.read_known.len() == 1);
    }

    #[test]
    fn what_a_flag_covers_depends_on_who_sent_the_message() {
        let store = TempStore::new("flag-covers");
        let opened = |id: &str, days| Message { unread: false, ..message(id, "news@shop.example", days) };
        connect(&store, "a@one.example", &[FRIEND], vec![
            message("friend", FRIEND, 1), message("stranger", "x@stranger.example", 1), message("company", "service@paypal.com", 1),
            Message { auth: Auth::Fail, ..message("forged", "y@stranger.example", 1) },
            message("familiar", "news@shop.example", 1), opened("1", 5), opened("2", 20), opened("3", 40),
        ]);
        let all = combined(&store);
        let lists = [&all.read_known, &all.read_urgent, &all.read_services, &all.read_check, &all.read_suspicious];
        for (id, scam, other) in [("friend", false, false), ("stranger", true, true), ("company", false, true), ("forged", false, false), ("familiar", false, true)] {
            let item = lists.into_iter().flatten().find(|i| i.id.as_deref() == Some(id)).unwrap();
            assert_eq!((item.scam_covers_sender, item.flag_covers_sender), (scam, other), "{id}");
        }
    }

    #[test]
    fn spam_she_flags_leaves_the_reading_list_unless_it_may_be_a_scam() {
        const PEST: &str = "ann@pest.example";
        let store = TempStore::new("flag-spam");
        // A name of its own, because a contact's name on a stranger's mail is a sign of a scam.
        let pest = |id: &str, days| Message { from_name: "Ann".into(), ..message(id, PEST, days) };
        let scam = Message { body: Some(Body { password_box: true, ..Default::default() }), ..pest("scam", 3) };
        let answered = Message { answered: true, ..pest("answered", 4) };
        let in_spam = Message { spam: true, ..message("junk", FRIEND, 1) };
        let account = connect(&store, "a@one.example", &[FRIEND], vec![pest("1", 1), pest("2", 2), scam, answered, message("friend", FRIEND, 5), in_spam]);
        assert_eq!(combined(&store).spam_rescues.len(), 1);
        store.flag(&account.id(), "1", Flag::Spam, Some(PEST)).unwrap();
        for id in ["friend", "junk"] {
            store.flag(&account.id(), id, Flag::Spam, None).unwrap();
        }
        let all = combined(&store);
        assert_eq!((ids(&all.read_check), ids(&all.read_suspicious)), (vec!["answered"], vec!["scam"]));
        assert_eq!((ids(&all.likely_spam), all.likely_spam[0].more.len()), (vec!["1", "friend"], 1), "one entry for each sender");
        assert_eq!(all.likely_spam[0].reasons, ["You flagged this as spam"]);
        assert!(all.read_known.is_empty() && all.spam_rescues.is_empty());
    }

    #[test]
    fn a_note_moves_nothing_and_never_vouches_for_a_forger() {
        const LANDLORD: &str = "ann@flats.example";
        let store = TempStore::new("flag-note");
        let forged = Message { auth: Auth::Unclear, ..message("forged", LANDLORD, 3) };
        let trick = Message { body: Some(Body { password_box: true, ..Default::default() }), ..message("trick", LANDLORD, 4) };
        let account = connect(&store, "a@one.example", &[], vec![message("1", LANDLORD, 1), message("2", LANDLORD, 2), forged, trick]);
        store.flag(&account.id(), "1", Flag::Other { note: "My landlord".into() }, Some(LANDLORD)).unwrap();
        let all = combined(&store);
        assert_eq!((ids(&all.read_check), ids(&all.read_suspicious)), (vec!["1", "2", "forged"], vec!["trick"]));
        assert!(all.read_check[0].reasons.contains(&"You noted: My landlord".to_string()));
        let told: Vec<_> = all.read_check.iter().map(|i| i.sender.owner_says.as_deref()).collect();
        assert_eq!(told, [Some("About this message: My landlord"), Some("About earlier mail from this address: My landlord"), None]);
    }

    #[test]
    fn mail_flagged_as_a_scam_builds_no_history() {
        let store = TempStore::new("flag-history");
        let opened = |id: &str, days| Message { unread: false, ..message(id, "service@partner.example", days) };
        let posing = Message { from_name: "PayPal".into(), ..message("new", "service@partner.example", 1) };
        let account = connect(&store, "a@one.example", &[], vec![opened("1", 5), opened("2", 20), opened("3", 40), posing]);
        assert!(combined(&store).read_suspicious.is_empty());
        store.flag(&account.id(), "3", Flag::Scam, None).unwrap();
        assert_eq!(ids(&combined(&store).read_suspicious), ["new"]);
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
    fn clearing_mail_never_earns_its_sender_trust() {
        let store = TempStore::new("no-trust");
        let opened = |id: &str, days| Message { unread: false, ..message(id, "service@partner.example", days) };
        let posing = Message { from_name: "PayPal".into(), ..message("new", "service@partner.example", 1) };
        let account = connect(&store, "a@one.example", &[], vec![opened("1", 5), opened("2", 20), opened("3", 40), posing]);
        assert!(combined(&store).read_suspicious.is_empty(), "a real history");
        store.set_aside(&account.id(), "3", Some(SetAside::MarkedRead)).unwrap();
        assert_eq!(combined(&store).read_suspicious.len(), 1);
    }

    #[test]
    fn filing_is_offered_for_real_mail_once_it_is_allowed() {
        let store = TempStore::new("offer-filing");
        let folders = || Folders(vec![Folder { id: "F1".into(), parent: None, name: "Bills".into(), role: Role::Folder }]);
        let scam = Message { body: Some(Body { password_box: true, ..Default::default() }), ..message("scam", "x@stranger.example", 1) };
        let rescue = Message { spam: true, ..message("spam", FRIEND, 1) };
        let stranger = Message { from_name: "Ann".into(), ..message("2", "ann@stranger.example", 1) };
        let account = connect(&store, "a@one.example", &[FRIEND], vec![message("1", FRIEND, 1), stranger, scam, rescue]);
        store.save_topic(&account, &folders(), "F1", Layout::Year).unwrap();
        store.remember_topic(&account, FRIEND, "F1").unwrap();
        let off = combined(&store);
        assert!(!off.accounts[0].changes && !off.read_known[0].can_file && off.read_known[0].destinations.is_empty() && off.read_known[0].last_topic.is_none());

        assert!(!off.spam_rescues[0].can_rescue);

        store.allow_changes(&account, true).unwrap();
        let on = combined(&store);
        assert!(on.spam_rescues[0].can_rescue && !on.read_suspicious[0].can_trash);
        assert_eq!(on.read_known[0].destinations, [Destination { topic: "F1".into(), path: "Bills > 2026".into() }]);
        assert_eq!((on.read_known[0].last_topic.as_deref(), on.read_check[0].last_topic.as_deref()), (Some("F1"), None));
        assert!(on.read_check[0].can_file && !on.read_suspicious[0].can_file && !on.spam_rescues[0].can_file);
    }

    #[test]
    fn the_practice_mailbox_has_nothing_to_open() {
        let all = practice(now());
        assert!(all.sample && !all.read_known.is_empty() && !all.accounts[0].rules.is_empty());
        assert!(all.read_known.iter().all(|i| i.id.is_none()));
    }
}
