//! Mail logic with no UI. `jmap` reads Fastmail, `gmail` reads Gmail and `icloud`
//! reads iCloud Mail; each produces a `Mailbox`, and everything after is shared.
//! The only changes to mail are those in `filing`, once the person allowed them.
//! The only changes to contacts are those in `contacts`, in the desktop app.
//! `ai` is off unless the person turned it on.

pub mod accounts;
pub mod ai;
mod always;
pub mod analyze;
pub mod app_updates;
pub mod arrivals;
mod automated;
pub mod bad_sites;
mod carddav;
mod companies;
#[cfg(feature = "contact-secrets")]
pub mod contacts;
pub mod custom_rules;
mod download;
pub mod filing;
pub mod flags;
pub mod gmail;
pub mod google;
mod hide_my_email;
pub mod icloud;
mod imap;
pub mod inbox;
pub mod jmap;
pub mod marks;
pub mod moved;
pub mod overview;
pub mod phishing;
#[cfg(feature = "phone")]
pub mod phone;
pub mod problem;
mod qr;
pub mod review;
pub mod setup;
pub mod sample;
pub mod site_checks;
pub mod source;
pub mod themes;
pub mod update;
pub mod urlscan;
pub mod waiting;
mod web;

use ai::reading::Note;
pub use chrono::{DateTime, Utc};
use custom_rules::CustomRule;
use filing::Destination;
use flags::Flag;
use phishing::{Auth, Body, ListedSite};
use review::SetAside;
use site_checks::SiteCheck;
use themes::Theme;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

/// One message, reduced to what the suggestions need. Its text is read only when
/// `phishing::to_read` picks it, and then only `Body` is kept.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    /// Fastmail's web address needs it. Empty for the others.
    pub thread_id: String,
    pub from_name: String,
    /// Lowercased. Empty when the message has no usable From address.
    pub from_email: String,
    pub subject: String,
    pub preview: String,
    pub received_at: DateTime<Utc>,
    pub unread: bool,
    pub pinned: bool,
    pub answered: bool,
    /// Has a List-Unsubscribe or List-Id header, so it was sent to a list.
    pub bulk: bool,
    /// Has a List-Unsubscribe header, as real bulk senders are expected to.
    pub can_unsubscribe: bool,
    /// The preview was padded with invisible characters, as advertising often is.
    pub padded: bool,
    /// In Trash now, so she (or a rule) deleted it.
    pub trashed: bool,
    /// In a folder other than Inbox or Archive, so it was put away on purpose.
    pub filed: bool,
    /// Which of the person's own folders it is in, as `Mailbox.folders` names them.
    #[serde(default)]
    pub folders: Vec<String>,
    /// The names of every folder or label it is in, to show. Only text, so nothing is decided
    /// by it. Empty if the last check was before the app kept them.
    #[serde(default)]
    pub places: Vec<String>,
    /// In Spam now. Kept out of everything except the search for real mail there.
    pub spam: bool,
    pub auth: Auth,
    /// Where answers would go, if it is a plain address. Otherwise empty.
    pub reply_to: String,
    /// The name or subject had characters that hide or reorder text.
    pub hidden_text: bool,
    /// None unless the message's text was read.
    pub body: Option<Body>,
    /// Its sender or a site it leads to is on a public list of scam sites.
    #[serde(default)]
    pub listed_site: Option<ListedSite>,
    /// She said this message isn't a scam. Filled in from her marks.
    #[serde(skip)]
    pub cleared: bool,
    /// What she flagged it as. Filled in from her flags.
    #[serde(skip)]
    pub flag: Option<Flag>,
    /// She is done with it, or wants it later. Filled in from her choices.
    #[serde(skip)]
    pub set_aside: Option<SetAside>,
    /// What its sender writes about. Filled in by `themes::fill`.
    #[serde(skip)]
    pub theme: Option<Theme>,
}

impl Message {
    /// She read it, as opposed to clearing it in the app. Clearing includes marking
    /// it as read, and says nothing about whether its sender can be trusted. Neither
    /// does opening a message that she then flagged as a scam or spam.
    pub(crate) fn opened(&self) -> bool {
        !self.unread && self.set_aside.is_none() && !self.flag.as_ref().is_some_and(Flag::is_unwanted)
    }

    /// Fills in what she said about it. A flag counts for more than an earlier word that it isn't a scam.
    pub(crate) fn recall(&mut self, cleared: bool, flag: Option<Flag>) {
        self.cleared = cleared && !flag.as_ref().is_some_and(Flag::is_unwanted);
        self.flag = flag;
    }
}

/// People whose mail must never be suggested for deletion. Lowercased.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct People {
    pub contacts: HashSet<String>,
    pub written_to: HashSet<String>,
    /// Her own addresses, one for each account.
    pub own: BTreeSet<String>,
    /// Senders she marked as known in the app.
    pub marked: BTreeSet<String>,
    /// Senders she said aren't scams, and ones she said aren't spam. Never saved
    /// with the mailbox, so that taking a mark back works.
    #[serde(skip)]
    pub not_scam: BTreeSet<String>,
    #[serde(skip)]
    pub not_spam: BTreeSet<String>,
    /// Senders covered by a flag of hers, by address. Not saved here either.
    #[serde(skip)]
    pub flagged: BTreeMap<String, Flag>,
    /// Where scams she flagged led, as registered domains.
    #[serde(skip)]
    pub flagged_sites: BTreeSet<String>,
    /// Her own rules for mail she always wants to see.
    #[serde(skip)]
    pub rules: BTreeSet<CustomRule>,
}

impl People {
    pub(crate) fn add(&mut self, others: &People) {
        self.contacts.extend(others.contacts.iter().cloned());
        self.written_to.extend(others.written_to.iter().cloned());
        self.own.extend(others.own.iter().cloned());
        self.marked.extend(others.marked.iter().cloned());
        self.not_scam.extend(others.not_scam.iter().cloned());
        self.not_spam.extend(others.not_spam.iter().cloned());
        self.flagged.extend(others.flagged.iter().map(|(email, flag)| (email.clone(), flag.clone())));
        self.flagged_sites.extend(others.flagged_sites.iter().cloned());
        self.rules.extend(others.rules.iter().cloned());
    }
    pub(crate) fn with(&self, others: &People) -> People {
        let mut all = self.clone();
        all.add(others);
        all
    }
    pub(crate) fn know(&self, email: &str) -> bool {
        self.has_contact_with(email) || self.marked.contains(email)
    }
    /// In her address book, or she wrote to them. A mark alone may be for a company.
    pub(crate) fn has_contact_with(&self, email: &str) -> bool {
        self.contacts.contains(email) || self.written_to.contains(email)
    }
    /// Known for no other reason than her mark.
    pub(crate) fn only_marked(&self, email: &str) -> bool {
        self.marked.contains(email) && !self.has_contact_with(email)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Fastmail,
    Gmail,
    ICloud,
    /// The names of these two are part of `Account::id`, so they have to stay.
    #[cfg(feature = "phone")]
    Yahoo,
    /// Any other service with IMAP, at a server the person named.
    #[cfg(feature = "phone")]
    Other,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mailbox {
    pub provider: Provider,
    pub account: String,
    /// Names the account in web addresses: Fastmail's account id, or the address.
    pub web_account: String,
    /// Kept mail, Trash and Spam, told apart by `trashed` and `spam`.
    pub messages: Vec<Message>,
    pub people: People,
    /// Messages matching the scan, including any beyond the scan limit.
    pub total: usize,
    /// Things the person should know about how complete this scan was.
    pub notices: Vec<String>,
    /// The same about texts, pictures and lists of scam sites. Each update replaces them,
    /// while `notices` stay until the next whole check.
    #[serde(default)]
    pub text_notices: Vec<String>,
    /// The person's own folders. Empty if the last check was before the app looked at them.
    #[serde(default)]
    pub folders: Vec<KnownFolder>,
}

impl Mailbox {
    /// Puts the messages that `found` has in place of those that `changed` names. One that
    /// isn't in `found` is gone from here. Counts them in `total`.
    pub(crate) fn replace(&mut self, changed: impl Fn(&str) -> bool, mut found: HashMap<String, Message>) {
        let kept = |m: &Message| usize::from(!m.trashed && !m.spam);
        let mut total = self.total;
        self.messages.retain_mut(|m| {
            if !changed(&m.id) {
                return true;
            }
            total = total.saturating_sub(kept(m));
            let Some(new) = found.remove(&m.id) else { return false };
            total += kept(&new);
            // A text never changes, so what was found in it still holds.
            *m = Message { body: m.body.take(), ..new };
            true
        });
        total += found.values().map(kept).sum::<usize>();
        self.messages.extend(found.into_values());
        self.total = total;
    }
}

/// One of the person's own folders. Those for a year or a month count as the folder they are in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownFolder {
    pub id: String,
    pub path: String,
}

/// The suggestions for one account. `overview` combines them for the window.
#[derive(Clone, Debug)]
pub struct Report {
    pub scanned: usize,
    pub notices: Vec<String>,
    /// Deleting habits are measured from this date. None: too little in Trash.
    pub habits_since: Option<DateTime<Utc>>,
    /// People she knows, contacts first.
    pub read_known: Vec<ReadItem>,
    /// Critical alerts from organizations whose address checks out.
    pub read_urgent: Vec<ReadItem>,
    /// Other mail from organizations she knows or has a history with.
    pub read_services: Vec<ReadItem>,
    pub read_check: Vec<ReadItem>,
    /// Recent list mail that would be in `new_list_mail`, but that nothing confirms the
    /// sender of. That alone makes it neither advertising nor a scam.
    pub read_unverified: Vec<ReadItem>,
    /// Several signs of a scam. Never shown as mail from someone she knows.
    pub read_suspicious: Vec<ReadItem>,
    /// Mail in Spam that looks genuine.
    pub spam_rescues: Vec<ReadItem>,
    /// Mail from the lists above that she set aside. Never a possible scam.
    pub set_aside: Vec<ReadItem>,
    pub delete_groups: Vec<DeleteGroup>,
    /// Unwanted bulk mail that isn't a likely scam.
    pub likely_spam: Vec<ReadItem>,
    /// Unread mail that her own rules list under Ads. Never what is in `likely_spam`.
    pub ads_by_rule: Vec<ReadItem>,
    /// Unread list mail that is too new to suggest deleting, and that no other list has.
    /// Any reason on it is a caution.
    pub new_list_mail: Vec<ReadItem>,
    pub rules: Vec<RuleIdea>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ReadItem {
    /// The account it is in. Empty until `overview` combines the accounts.
    pub account: String,
    /// Names the message, within its account, when the window asks to open it. None if it can't be opened.
    pub id: Option<String>,
    /// Never sent to the window, which may only ask for an address by `id`.
    #[serde(skip)]
    pub web_address: Option<String>,
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub preview: String,
    pub received_at: DateTime<Utc>,
    /// Where it was at the last check, such as Inbox or Spam.
    pub places: Vec<String>,
    pub reasons: Vec<String>,
    /// The mail service confirmed the sender's address. Not a promise that it's safe.
    pub confirmed: bool,
    /// The sender is in her address book.
    pub contact: bool,
    /// The person may mark this sender as known.
    pub can_mark: bool,
    /// Listed as a possible scam, which the person may say it isn't.
    pub can_clear: bool,
    /// Saying so covers the sender too: the address is confirmed, and not already known.
    #[serde(skip)]
    pub clears_sender: bool,
    /// She said this message isn't a scam, and may take that back.
    pub cleared: bool,
    /// The app has doubts about it, and the person may say that it's real.
    pub can_say_real: bool,
    /// What she flagged it as.
    pub flag: Option<Flag>,
    /// Flagging it as a scam covers the sender's later mail too.
    #[serde(skip)]
    pub scam_covers_sender: bool,
    /// Any other flag does.
    #[serde(skip)]
    pub flag_covers_sender: bool,
    /// The sites to remember if she flags it as a scam.
    #[serde(skip)]
    pub scam_sites: Vec<String>,
    /// Listed as spam, which the person may say it isn't.
    pub can_say_not_spam: bool,
    pub set_aside: Option<SetAside>,
    /// The person may set it aside or put it back.
    #[serde(skip)]
    pub can_set_aside: bool,
    /// The person may file it, if she allowed that for the account.
    pub can_file: bool,
    /// The same for moving it to Trash, and for moving it from Spam to the inbox.
    pub can_trash: bool,
    pub can_rescue: bool,
    /// Finds this sender's mail in the mail service, to make a filter there. None if the
    /// address may be forged, since the filter would catch a real sender's mail.
    pub search: Option<String>,
    /// Where each of her topics would put it.
    pub destinations: Vec<Destination>,
    /// The topic this sender's mail last went to.
    pub last_topic: Option<String>,
    /// What it may be about, in the app's own words.
    pub topic: Option<&'static str>,
    /// What its sender writes about. None for a possible scam.
    pub theme: Option<Theme>,
    /// May be from a person, so it goes above automated mail.
    #[serde(skip)]
    pub personal: bool,
    /// About something she asked to always see, so the window lists it with the mail to
    /// read. It says nothing about whether the message is genuine.
    pub always: bool,
    /// The name of her rule that says so, if it is one of hers.
    pub rule: Option<String>,
    /// Other messages from this sender that this entry stands for.
    pub more: Vec<Sample>,
    /// Sites the person may have URLScan check.
    pub sites: Vec<String>,
    /// Sites it links to that nothing here vouches for, doubtful message or not.
    #[serde(skip)]
    pub linked: Vec<String>,
    /// The one of `sites` that the AI thinks is worth a scan.
    pub check_next: Option<String>,
    /// What URLScan said about its sites.
    pub site_checks: Vec<SiteCheck>,
    /// What the app can tell about who sent it.
    #[serde(skip)]
    pub sender: Evidence,
    /// Has hidden characters or instructions for AI assistants, so no model reads it.
    #[serde(skip)]
    pub aimed_at_ai: bool,
    /// What an AI model wrote about it, if the person turned that on.
    pub ai: Option<Note>,
}

/// What the app can tell about who sent a message, for a person or an AI model to
/// weigh. None of it proves that the message is honest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The mail service's own DMARC check of the address.
    pub check: Auth,
    /// Why the person knows the sender, if they do.
    pub known: Option<String>,
    /// The well-known company or agency that has the sender's domain.
    pub company: Option<String>,
    /// Earlier mail from this address that the person opened and kept, and the oldest of it.
    pub earlier: usize,
    pub since: Option<DateTime<Utc>>,
    /// Where answers go, if that is another domain.
    pub answers_go_to: Option<String>,
    /// What the person said about this message, or about earlier mail from this confirmed address.
    #[serde(default)]
    pub owner_says: Option<String>,
    /// Signs the scam rules found that weren't enough to list it as a possible scam.
    pub noticed: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// She deletes most of what this sender sends.
    Usually,
    /// She deletes a fair share of it.
    Sometimes,
    /// Her deleting says nothing, but there is a lot of it. A question, not a
    /// recommendation: it may be her favorite newsletter.
    Volume,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeleteGroup {
    pub from_name: String,
    pub from_email: String,
    /// Messages that could go. Never includes anything held back.
    pub count: usize,
    /// Since `habits_since`: how many she deleted, out of how many arrived.
    pub deleted: usize,
    pub arrived: usize,
    pub oldest: DateTime<Utc>,
    pub newest: DateTime<Utc>,
    pub basis: Basis,
    pub held_back: usize,
    pub held_reasons: Vec<String>,
    /// Finds this sender's mail in the mail service.
    pub search: Option<String>,
    pub theme: Option<Theme>,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub subject: String,
    pub received_at: DateTime<Utc>,
    pub places: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Trash,
    Folder,
}

#[derive(Clone, Debug, Serialize)]
pub struct RuleIdea {
    pub from_name: String,
    pub from_email: String,
    /// Pasted into the mail service's search bar to create a rule.
    pub search: String,
    pub action: RuleAction,
    pub recent_count: usize,
    pub basis: Basis,
    pub reason: String,
    /// Where to file the mail. Only with `RuleAction::Folder`.
    pub folder: Option<FolderIdea>,
    pub theme: Option<Theme>,
    /// One of her folders that is named like the theme.
    pub theme_folder: Option<String>,
    /// Whose address it is, so that one company's can be shown together. None for a website
    /// that many senders share.
    pub website: Option<String>,
    /// The whole website, where one filter for all of it could stand in for this address.
    pub site: Option<SiteIdea>,
}

/// A website that a filter could name instead of one address. Only ever for filing mail:
/// a new address there could send something that must not be deleted unseen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteIdea {
    pub site: String,
    /// Every address there that wrote to her.
    pub addresses: Vec<String>,
    /// What else would leave the inbox. Empty if all of its mail is about the same theme
    /// and none of it looks important.
    pub others: Vec<SiteSender>,
}

/// Mail from a website that a filter for all of it shouldn't take along unasked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteSender {
    pub from_name: String,
    pub from_email: String,
    pub why: String,
}

/// One of the person's own folders, and why it is the one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderIdea {
    pub path: String,
    pub reason: String,
    /// An AI model chose it, not the app's own rules.
    pub by_ai: bool,
}

/// The address if it is a plain one, otherwise empty. Senders write their own
/// From line, and addresses go into searches, so anything that could change a
/// search is dropped.
pub(crate) fn clean_address(raw: &str) -> String {
    let e = raw.trim().to_lowercase();
    let ok = |s: &str, extra: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    match e.split_once('@') {
        Some((user, domain)) if ok(user, "._+-=&'/") && !user.starts_with('-') && ok(domain, ".-") => e,
        _ => String::new(),
    }
}

/// Replaces a file that only the person's own account can read. An interrupted
/// write leaves the old one in place.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Added to the whole name, because the person may have picked the folder and
    // have a file there that ends in .tmp.
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&temp)?.write_all(bytes)?;
    std::fs::rename(&temp, path)
}

pub(crate) const MAX_NAME: usize = 200;
pub(crate) const MAX_SUBJECT: usize = 400;
pub(crate) const MAX_PREVIEW: usize = 600;

/// Text a sender wrote, made safe to show, copy or hand to another program:
/// one line, no longer than `max`, with nothing in it a person couldn't see.
/// Hidden characters are how instructions for an AI assistant are smuggled in.
pub(crate) fn clean_text(raw: &str, max: usize) -> String {
    let mut out = String::new();
    let mut length = 0;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if length == max {
            break;
        }
        let last = out.chars().next_back();
        let keep = match c {
            c if c.is_control() || c.is_whitespace() => {
                if last.is_some_and(|l| l != ' ') {
                    out.push(' ');
                    length += 1;
                }
                continue;
            }
            // Joiners shape emoji and some scripts, but mean nothing beside plain letters.
            '\u{200C}' | '\u{200D}' => last.is_some_and(shaped_by_joiners) && chars.peek().copied().is_some_and(shaped_by_joiners),
            // Choose between text and emoji style. A run of them can carry hidden data.
            '\u{FE0E}' | '\u{FE0F}' => last.is_some_and(|l| !is_invisible(l)),
            c => !is_invisible(c),
        };
        if keep {
            out.push(c);
            length += 1;
        }
    }
    out.trim_end().to_string()
}

fn shaped_by_joiners(c: char) -> bool {
    !c.is_ascii() && (!is_invisible(c) || c == '\u{FE0F}')
}

fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Whether a preview has a run of invisible characters. Advertisers add them so
/// the start of the message doesn't show up in the inbox. Emoji and scripts that
/// need joiners never have several in a row.
pub(crate) fn has_padding(raw: &str) -> bool {
    const RUN: usize = 3;
    let mut run = 0;
    raw.chars().any(|c| {
        // Flags are spelled with invisible letters.
        if is_invisible(c) && !matches!(c, '\u{E0000}'..='\u{E0FFF}') {
            run += 1;
        } else if !c.is_whitespace() {
            run = 0;
        }
        run >= RUN
    })
}

/// Whether text has characters whose only use in a name or subject is to
/// mislead: ones that reverse the text, and invisible copies of plain letters.
/// Zero-width spaces don't count, because ordinary newsletters are full of them.
pub(crate) fn has_hidden_text(raw: &str) -> bool {
    /// The flags of England, Scotland and Wales end in up to six invisible letters and an end mark.
    const LONGEST_FLAG: usize = 7;
    let mut allowed = 0;
    raw.chars().any(|c| match c {
        '\u{1F3F4}' => {
            allowed = LONGEST_FLAG;
            false
        }
        '\u{E0000}'..='\u{E007F}' if allowed > 0 => {
            allowed -= 1;
            false
        }
        '\u{202D}' | '\u{202E}' | '\u{E0000}'..='\u{E007F}' => true,
        _ => {
            allowed = 0;
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_removed_and_text_stays_on_one_line() {
        assert_eq!(clean_text(" Hi\r\nthere\u{1b}[31m ", 99), "Hi there [31m");
        assert_eq!(clean_text("in\u{200B}voice\u{202E}fdp\u{2066}\u{E0041}\u{FEFF}", 99), "invoicefdp");
        assert_eq!(clean_text("a\u{200D}b", 99), "ab");
        assert_eq!(clean_text("x\u{FE0F}\u{FE0F}\u{FE01}y", 99), "x\u{FE0F}y");
        assert_eq!(clean_text("abcdef", 3), "abc");
    }

    #[test]
    fn emoji_and_other_scripts_survive() {
        for text in ["\u{1F469}\u{200D}\u{1F373} soup", "\u{2764}\u{FE0F}\u{200D}\u{1F525}", "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}", "Grüße, 東京"] {
            assert_eq!(clean_text(text, 99), text);
        }
    }

    #[test]
    fn padding_is_told_from_joiners() {
        assert!(has_padding("Sale \u{34F} \u{200C}\u{A0}\u{AD} "));
        assert!(!has_padding("\u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466} \u{645}\u{6CC}\u{200C}\u{62E}\u{648}"));
        assert!(!has_padding("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"));
    }

    #[test]
    fn hidden_text_is_noticed_but_flags_and_padding_are_not() {
        assert!(has_hidden_text("Hello\u{E0049}\u{E0067}") && has_hidden_text("cod\u{202E}exe"));
        assert!(!has_hidden_text("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F} wins"));
        assert!(has_hidden_text(&format!("\u{1F3F4}{}", "\u{E0041}".repeat(20))));
        assert!(!has_hidden_text("Sale\u{200B}\u{200C}\u{A0}"));
    }
}
