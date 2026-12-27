//! What the screens get. All text in here is safe to show, but only as text.

use crate::db::Listed;
use mail_tidy_core::inbox::Group;
use mail_tidy_core::phone::{is_program, shown, File, Role};
use mail_tidy_core::problem::{Kind, Problem};
use mail_tidy_core::Provider;

#[derive(Debug, uniffi::Error)]
pub enum Failure {
    /// The person has to sign in again.
    SignIn { text: String },
    /// Worth trying again later.
    Offline { text: String },
    /// What was asked about isn't there any more.
    Gone { text: String },
    Refused { text: String },
}
impl From<Problem> for Failure {
    fn from(why: Problem) -> Self {
        let text = why.text;
        match why.kind {
            Kind::SignIn => Failure::SignIn { text },
            Kind::Offline => Failure::Offline { text },
            Kind::Gone => Failure::Gone { text },
            Kind::Refused => Failure::Refused { text },
        }
    }
}
impl From<String> for Failure {
    fn from(text: String) -> Self {
        Failure::Refused { text }
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (Failure::SignIn { text } | Failure::Offline { text } | Failure::Gone { text } | Failure::Refused { text }) = self;
        f.write_str(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Service {
    Fastmail,
    Gmail,
    ICloud,
    Yahoo,
    Other,
}
impl From<Provider> for Service {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Fastmail => Service::Fastmail,
            Provider::Gmail => Service::Gmail,
            Provider::ICloud => Service::ICloud,
            Provider::Yahoo => Service::Yahoo,
            Provider::Other => Service::Other,
        }
    }
}
impl From<Service> for Provider {
    fn from(service: Service) -> Self {
        match service {
            Service::Fastmail => Provider::Fastmail,
            Service::Gmail => Provider::Gmail,
            Service::ICloud => Provider::ICloud,
            Service::Yahoo => Provider::Yahoo,
            Service::Other => Provider::Other,
        }
    }
}

/// What the person typed to connect an account. For Fastmail, `secret` is a token.
#[derive(uniffi::Record)]
pub struct SignInForm {
    pub service: Service,
    pub address: String,
    pub secret: String,
    /// Only for `Service::Other`.
    pub server: String,
    pub port: u16,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AccountView {
    pub id: String,
    pub address: String,
    pub service: Service,
    /// In seconds since 1970.
    pub checked_at: Option<i64>,
    pub problem: Option<String>,
    pub needs_sign_in: bool,
    /// Its mail can't be changed from here, for this reason.
    pub read_only: Option<String>,
    /// The app knows who the person writes to, so messages are in groups.
    pub sorted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GroupName {
    Contacts,
    /// A place in the inbox that only an AI model's answer gives. The message keeps its group.
    NeedsYou,
    OthersKnown,
    ActSoon,
    FoundInSpam,
    NotSure,
    Services,
    Rest,
    PossibleScams,
    LikelySpam,
}

pub const GROUPS: [(Group, GroupName); 9] = [
    (Group::Contacts, GroupName::Contacts),
    (Group::OthersKnown, GroupName::OthersKnown),
    (Group::ActSoon, GroupName::ActSoon),
    (Group::FoundInSpam, GroupName::FoundInSpam),
    (Group::NotSure, GroupName::NotSure),
    (Group::Services, GroupName::Services),
    (Group::Rest, GroupName::Rest),
    (Group::PossibleScams, GroupName::PossibleScams),
    (Group::LikelySpam, GroupName::LikelySpam),
];

/// One message in a list.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Row {
    pub account: String,
    pub id: String,
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub preview: String,
    pub received_at: i64,
    pub unread: bool,
    pub starred: bool,
    pub answered: bool,
    /// None until the rules have looked at it.
    pub group: Option<GroupName>,
    pub reasons: Vec<String>,
    /// The mail service confirmed the sender's address. No promise that it's safe.
    pub confirmed: bool,
    pub can_mark_known: bool,
    pub can_say_not_scam: bool,
    pub can_say_not_spam: bool,
    /// The person said it isn't a scam, and may take that back.
    pub cleared: bool,
    /// Its text was looked at for signs of a scam.
    pub checked: bool,
    /// What an AI model wrote about it. Always shown as the AI's words.
    pub summary: Option<String>,
    pub cautions: Vec<String>,
    /// What the sender of list mail writes about, such as "Recipes".
    pub topic: Option<String>,
}

impl From<Listed> for Row {
    fn from(l: Listed) -> Self {
        let (m, s) = (l.message, l.shown);
        Row {
            account: l.account,
            id: m.id,
            from_name: m.from_name,
            from_email: m.from_email,
            subject: m.subject,
            preview: m.preview,
            received_at: m.received_at.timestamp(),
            unread: l.marks.unread,
            starred: l.marks.starred,
            answered: l.marks.answered,
            group: l.group.and_then(|g| GROUPS.get(usize::from(g))).map(|(_, name)| *name),
            reasons: s.reasons,
            confirmed: s.confirmed,
            can_mark_known: s.can_mark,
            can_say_not_scam: s.can_clear,
            can_say_not_spam: s.can_say_not_spam,
            cleared: s.cleared,
            checked: l.checked,
            summary: s.summary,
            cautions: s.cautions,
            topic: s.theme,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Section {
    pub group: GroupName,
    /// Only in `Rest`, which has a section for each topic with enough mail.
    pub topic: Option<String>,
    pub rows: Vec<Row>,
    /// How many there are, which can be more than there are rows.
    pub total: u32,
    pub unread: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Inbox {
    /// In the order to show them. Without the two that have screens of their own.
    pub sections: Vec<Section>,
    pub possible_scams: Section,
    pub likely_spam: Section,
    pub later: Vec<Row>,
    /// Not in a group yet, newest first.
    pub new: Vec<Row>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FolderKind {
    Inbox,
    Archive,
    Sent,
    Drafts,
    Trash,
    Spam,
    Own,
}
impl From<Role> for FolderKind {
    fn from(role: Role) -> Self {
        match role {
            Role::Inbox => FolderKind::Inbox,
            Role::Archive => FolderKind::Archive,
            Role::Sent => FolderKind::Sent,
            Role::Drafts => FolderKind::Drafts,
            Role::Trash => FolderKind::Trash,
            Role::Spam => FolderKind::Spam,
            Role::Other => FolderKind::Own,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FolderView {
    pub id: String,
    pub name: String,
    pub kind: FolderKind,
    /// How many folders it is inside of.
    pub depth: u32,
    pub unread: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Attachment {
    pub part: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    /// It could run something, so the app doesn't open it.
    pub risky: bool,
}
impl From<File> for Attachment {
    fn from(f: File) -> Self {
        let name = if f.name.is_empty() { "Attachment without a name".into() } else { f.name };
        Attachment { risky: is_program(&name), part: f.part, name, kind: shown(&f.kind, 100), size: f.size }
    }
}

/// A message with its text, ready for a web view that runs and loads nothing.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Opened {
    pub row: Row,
    pub html: String,
    /// By the numbers that `html` has in place of addresses.
    pub links: Vec<crate::html::Link>,
    pub attachments: Vec<Attachment>,
    /// Pictures from the web weren't loaded, and the person may ask for them.
    pub can_show_pictures: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HeaderView {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Action {
    Archive,
    Trash,
    ToInbox,
    File { folder: String },
    Read { on: bool },
    Star { on: bool },
}

/// Something that the mail service didn't do.
#[derive(Clone, Debug, uniffi::Record)]
pub struct NotDone {
    pub number: i64,
    pub subject: String,
    pub reason: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Alerts {
    /// Shown with an account's name where there are several.
    pub notes: Vec<String>,
    pub not_done: Vec<NotDone>,
    /// Changes that wait for a connection.
    pub waiting: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MarkKind {
    Known,
    NotScam,
    NotSpam,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MarkedSender {
    pub kind: MarkKind,
    pub address: String,
}

// AI reading

/// Who can read mail for the person. A model file or a server at home isn't offered on a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AiService {
    Fireworks,
    Claude,
    Other,
}

/// What the person filled in.
#[derive(Clone, Debug, uniffi::Record)]
pub struct AiForm {
    pub service: AiService,
    /// Only for `AiService::Other`.
    pub address: String,
    pub model: String,
    /// Empty to use the saved one.
    pub key: String,
    /// They agreed that mail goes there.
    pub agreed: bool,
}

/// What is in use. Without a service, AI reading is off.
#[derive(Clone, Debug, uniffi::Record)]
pub struct AiView {
    pub service: Option<AiService>,
    pub address: String,
    pub model: String,
    /// Where mail goes.
    pub place: Option<String>,
    /// The places with a saved key. The keys themselves never come out.
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiModel {
    pub id: String,
    pub name: String,
    pub recommended: bool,
    pub did_well: bool,
    /// About what 1,000 messages cost, if the price is known.
    pub dollars: Option<f64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiModels {
    pub models: Vec<AiModel>,
    /// In seconds since 1970. None if there are no prices for this service.
    pub prices_from: Option<i64>,
    pub price_problem: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiTotal {
    pub messages: u64,
    pub requests: u64,
    pub dollars: Option<f64>,
    /// Some of it has a price that the app doesn't know.
    pub unpriced: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiUsage {
    pub today: AiTotal,
    pub month: AiTotal,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiNote {
    pub summary: Option<String>,
    pub cautions: Vec<String>,
}
