//! Changes to mail that the person asked for: filing one message into a folder,
//! and marking one as read. The rules are here, once for every service. How each
//! service is asked is in `jmap`, `gmail` and `icloud`, which can make no other change.
//!
//! Off for every account until the person allows it. Fastmail and Gmail need a
//! second sign-in for it.

use crate::accounts::{delete, Account, Store};
use crate::problem::Problem;
use crate::review::SetAside;
use crate::web::plain;
use crate::{clean_address, clean_text, KnownFolder, MAX_NAME};
use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FILE: &str = "filing.json";
const WHAT: &str = "folders you file into";
/// Folders nest a few levels deep. More means the list goes in circles.
const MAX_DEPTH: usize = 20;
/// Several names, one inside the other.
const MAX_PATH: usize = 1_000;
const YEARS: std::ops::RangeInclusive<i32> = 1970..=2100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// One of her own.
    Folder,
    Inbox,
    Archive,
    Trash,
    Spam,
    /// Sent, Drafts and the like.
    Other,
}

#[derive(Clone, Debug)]
pub(crate) struct Folder {
    pub id: String,
    pub parent: Option<String>,
    /// As the service has it, without its parents' names.
    pub name: String,
    pub role: Role,
}

#[derive(Clone)]
pub struct Folders(pub(crate) Vec<Folder>);

impl Role {
    fn is_discarded(self) -> bool {
        matches!(self, Role::Trash | Role::Spam)
    }
}

impl Folders {
    fn get(&self, id: &str) -> Option<&Folder> {
        self.0.iter().find(|f| f.id == id)
    }

    /// The folder's name after those of the folders it is in.
    pub(crate) fn names(&self, id: &str) -> Vec<&str> {
        let mut names = Vec::new();
        let mut next = self.get(id);
        while let Some(folder) = next.filter(|_| names.len() < MAX_DEPTH) {
            names.push(folder.name.as_str());
            next = folder.parent.as_deref().and_then(|p| self.get(p));
        }
        names.reverse();
        names
    }

    fn own(&self, id: &str) -> Option<&Folder> {
        self.get(id).filter(|f| f.role == Role::Folder)
    }

    /// The folder that mail in this one counts for: "Bills" for "Bills > 2026 > 12".
    /// None if it isn't one of the person's own.
    fn topic(&self, id: &str) -> Option<&Folder> {
        let outer = |f: &Folder| f.parent.as_deref().and_then(|p| self.own(p));
        let mut folder = self.own(id)?;
        if let Some(year) = outer(folder) {
            if as_year(&year.name).is_some_and(|y| is_month_of(y, &folder.name)) {
                folder = year;
            }
        }
        if as_year(&folder.name).is_some() {
            folder = outer(folder)?;
        }
        Some(folder).filter(|f| as_year(&f.name).is_none())
    }

    /// The topics that a message in these folders belongs to, as `Message.folders` has them.
    pub(crate) fn topics<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let found: BTreeSet<&str> = ids.into_iter().filter_map(|id| Some(self.topic(id)?.id.as_str())).collect();
        found.into_iter().map(String::from).collect()
    }

    /// Every folder that can be a topic, in alphabetical order.
    pub(crate) fn known(&self) -> Vec<KnownFolder> {
        let mut all: Vec<KnownFolder> =
            self.0.iter().filter(|f| self.topic(&f.id).is_some_and(|t| t.id == f.id)).map(|f| KnownFolder { id: f.id.clone(), path: self.path(&f.id) }).collect();
        all.sort_by_key(|f| f.path.to_lowercase());
        all
    }

    fn path(&self, id: &str) -> String {
        shown(self.names(id))
    }

    /// The names of these folders, as `Message.places` has them: the inbox first, then
    /// in alphabetical order.
    pub(crate) fn places<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut found: Vec<(bool, String)> = ids.into_iter().filter_map(|id| self.get(id)).map(|f| match f.role {
            // Gmail and iCloud call it INBOX.
            Role::Inbox => (false, "Inbox".to_string()),
            _ => (true, self.path(&f.id)),
        }).collect();
        found.sort_by_key(|(after, path)| (*after, path.to_lowercase()));
        found.into_iter().map(|(_, path)| path).collect()
    }

    fn inside<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = &'a Folder> + 'a {
        self.0.iter().filter(move |f| f.role == Role::Folder && f.parent.as_deref() == Some(parent))
    }

    /// The folders these steps lead through, as far as they exist.
    fn follow<'a>(&'a self, start: &'a str, steps: &[Step]) -> Vec<&'a Folder> {
        let mut found: Vec<&Folder> = Vec::new();
        for step in steps {
            let parent = found.last().map_or(start, |f| &f.id);
            let named = |wanted: &String| self.inside(parent).find(|f| same_name(&f.name, wanted));
            match [&step.name].into_iter().chain(&step.also).find_map(named) {
                Some(folder) => found.push(folder),
                None => break,
            }
        }
        found
    }

    /// A folder that mail may be filed into.
    fn target(&self, id: &str) -> Result<&Folder, String> {
        self.get(id)
            .filter(|f| matches!(f.role, Role::Folder | Role::Archive))
            .ok_or_else(|| "That folder isn't there any more. Choose another one, or update your topics in Settings.".into())
    }

    /// Every folder that mail may be filed into, in alphabetical order.
    pub fn choices(&self) -> Vec<FolderChoice> {
        let mut all: Vec<_> = self.0.iter().filter(|f| self.target(&f.id).is_ok()).map(|f| {
            let path = self.path(&f.id);
            let suggested = self.suggested_layout(&f.id);
            let layouts = Layout::ALL.map(|layout| LayoutChoice { layout, example: layout.path_for(&path, Local::now().date_naive()) }).into();
            FolderChoice { id: f.id.clone(), path, suggested, layouts }
        }).collect();
        all.sort_by_key(|f| f.path.to_lowercase());
        all
    }

    /// How the folders already inside this one are laid out.
    fn suggested_layout(&self, topic: &str) -> Layout {
        let years: Vec<(i32, &Folder)> = self.inside(topic).filter_map(|f| Some((as_year(&f.name)?, f))).collect();
        if years.is_empty() {
            return Layout::Straight;
        }
        let months: Vec<(i32, &str)> = years.iter().flat_map(|(year, f)| self.inside(&f.id).map(|m| (*year, m.name.as_str()))).collect();
        let used = |style: MonthStyle| months.iter().filter(|(year, name)| style.names_a_month_of(*year, name)).count();
        // The first of the most used: "May" alone could be either a full or a short name.
        let best = MonthStyle::ALL.into_iter().rev().max_by_key(|style| used(*style)).filter(|style| used(*style) > 0);
        best.map_or(Layout::Year, Layout::Month)
    }
}

fn as_year(name: &str) -> Option<i32> {
    name.trim().parse().ok().filter(|year| name.trim().len() == 4 && YEARS.contains(year))
}

/// However she writes it, such as "3", "03" or "March".
fn is_month_of(year: i32, name: &str) -> bool {
    name.trim().parse().is_ok_and(|n: u32| (1..=12).contains(&n)) || MonthStyle::ALL.iter().any(|style| style.names_a_month_of(year, name))
}

/// Folder names can come from anyone who shares a folder, and are only ever text.
fn shown<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|n| clean_text(n, MAX_NAME)).collect::<Vec<_>>().join(" > ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MonthStyle {
    Number,
    Name,
    Short,
    YearAndNumber,
    NumberAndName,
    NumberDashName,
}

impl MonthStyle {
    const ALL: [MonthStyle; 6] =
        [MonthStyle::Number, MonthStyle::Name, MonthStyle::Short, MonthStyle::YearAndNumber, MonthStyle::NumberAndName, MonthStyle::NumberDashName];

    fn name(self, date: NaiveDate) -> String {
        let format = match self {
            MonthStyle::Number => "%m",
            MonthStyle::Name => "%B",
            MonthStyle::Short => "%b",
            MonthStyle::YearAndNumber => "%Y-%m",
            MonthStyle::NumberAndName => "%m %B",
            MonthStyle::NumberDashName => "%m - %B",
        };
        date.format(format).to_string()
    }

    fn names_a_month_of(self, year: i32, name: &str) -> bool {
        (1..=12).filter_map(|month| NaiveDate::from_ymd_opt(year, month, 1)).any(|date| same_name(&self.name(date), name))
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Where in a topic a message goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    Straight,
    Year,
    /// A folder for the month inside one for the year.
    Month(MonthStyle),
}

/// One folder on the way to where a message goes.
struct Step {
    /// What to call it if it has to be made.
    name: String,
    /// Other names that mean the same, so that no month gets two folders.
    also: Vec<String>,
}

impl Layout {
    const ALL: [Layout; 8] = [
        Layout::Straight,
        Layout::Year,
        Layout::Month(MonthStyle::Number),
        Layout::Month(MonthStyle::Name),
        Layout::Month(MonthStyle::Short),
        Layout::Month(MonthStyle::YearAndNumber),
        Layout::Month(MonthStyle::NumberAndName),
        Layout::Month(MonthStyle::NumberDashName),
    ];

    fn steps(self, date: NaiveDate) -> Vec<Step> {
        let year = Step { name: date.format("%Y").to_string(), also: Vec::new() };
        match self {
            Layout::Straight => Vec::new(),
            Layout::Year => vec![year],
            Layout::Month(style) => {
                let also = MonthStyle::ALL.into_iter().map(|s| s.name(date)).chain([date.month().to_string()]).collect();
                vec![year, Step { name: style.name(date), also }]
            }
        }
    }

    fn path_for(self, topic: &str, date: NaiveDate) -> String {
        [topic.to_string()].into_iter().chain(self.steps(date).into_iter().map(|s| s.name)).collect::<Vec<_>>().join(" > ")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FolderChoice {
    pub id: String,
    pub path: String,
    pub suggested: Layout,
    pub layouts: Vec<LayoutChoice>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LayoutChoice {
    pub layout: Layout,
    pub example: String,
}

/// A folder she chose for filing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Topic {
    pub folder: String,
    /// Its name and those of the folders it is in, as they were when she chose it.
    pub path: String,
    pub layout: Layout,
}

/// What she set up for one account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Filing {
    /// She let the app change this account's mail.
    pub allowed: bool,
    /// She let the app take secrets out of this account's contacts, which is a
    /// permission of its own.
    #[serde(default)]
    pub contacts_allowed: bool,
    pub topics: Vec<Topic>,
    /// The topic each sender's mail last went to, by address.
    pub(crate) last: BTreeMap<String, String>,
}

/// Where one message would go, worked out before anyone is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Destination {
    pub topic: String,
    pub path: String,
}

impl Filing {
    pub(crate) fn destinations(&self, received_at: DateTime<Utc>) -> Vec<Destination> {
        let date = day_received(received_at);
        self.topics.iter().map(|t| Destination { topic: t.folder.clone(), path: t.layout.path_for(&t.path, date) }).collect()
    }
    pub(crate) fn last_topic(&self, sender: &str) -> Option<String> {
        self.last.get(sender).filter(|id| self.topics.iter().any(|t| t.folder == **id)).cloned()
    }
}

/// In the person's own time zone, so that late evening mail goes in the month they saw it.
fn day_received(received_at: DateTime<Utc>) -> NaiveDate {
    received_at.with_timezone(&Local).date_naive()
}

/// By account id.
type Saved = BTreeMap<String, Filing>;

impl Store {
    pub fn filing(&self, account: &Account) -> Result<Filing, String> {
        Ok(self.saved::<Saved>(FILE, WHAT)?.remove(&account.id()).unwrap_or_default())
    }

    /// Adds what was set up for the account on another computer. What was chosen
    /// here stays as it is, and being allowed to change mail or contacts isn't carried over.
    pub(crate) fn add_filing(&self, account: &Account, other: &Filing) -> Result<(), String> {
        self.change_filing(account, |here| {
            for topic in &other.topics {
                if plain(&topic.folder).is_some() && !here.topics.iter().any(|t| t.folder == topic.folder) {
                    here.topics.push(Topic { path: clean_text(&topic.path, MAX_PATH), ..topic.clone() });
                }
            }
            for (sender, folder) in &other.last {
                let known = here.topics.iter().any(|t| t.folder == *folder);
                if known && !clean_address(sender).is_empty() {
                    here.last.entry(clean_address(sender)).or_insert_with(|| folder.clone());
                }
            }
        })
    }

    fn change_filing(&self, account: &Account, change: impl FnOnce(&mut Filing)) -> Result<(), String> {
        self.change_saved(FILE, WHAT, |all: &mut Saved| change(all.entry(account.id()).or_default()))
    }

    /// Topics are kept when it is turned off, for if it is turned on again.
    pub fn allow_changes(&self, account: &Account, allowed: bool) -> Result<(), String> {
        self.change_filing(account, |f| f.allowed = allowed)
    }

    pub fn allow_contact_changes(&self, account: &Account, allowed: bool) -> Result<(), String> {
        self.change_filing(account, |f| f.contacts_allowed = allowed)
    }

    /// Adds a topic, or changes the layout of one that is there.
    pub fn save_topic(&self, account: &Account, folders: &Folders, folder: &str, layout: Layout) -> Result<(), String> {
        let topic = Topic { folder: folders.target(folder)?.id.clone(), path: folders.path(folder), layout };
        self.change_filing(account, |f| match f.topics.iter_mut().find(|t| t.folder == topic.folder) {
            Some(saved) => *saved = topic,
            None => f.topics.push(topic),
        })
    }

    pub fn remove_topic(&self, account: &Account, folder: &str) -> Result<(), String> {
        self.change_filing(account, |f| {
            f.topics.retain(|t| t.folder != folder);
            f.last.retain(|_, topic| topic != folder);
        })
    }

    pub fn remember_topic(&self, account: &Account, sender: &str, folder: &str) -> Result<(), String> {
        self.change_filing(account, |f| _ = f.last.insert(sender.to_string(), folder.to_string()))
    }

    /// For an account that is being disconnected. A damaged file goes whole, so
    /// that it can't stop her: the other accounts then have to be allowed again.
    pub(crate) fn forget_filing(&self, account: &Account) -> Result<(), String> {
        if self.saved::<Saved>(FILE, WHAT).is_err() {
            return delete(&self.file(FILE));
        }
        self.change_saved(FILE, WHAT, |all: &mut Saved| _ = all.remove(&account.id()))
    }
}

/// Everything a mail service can be asked to change, one message or folder at a time.
pub trait Service: Send {
    fn folders(&mut self) -> Result<Folders, Problem>;
    /// The ids of the folders a message is in now.
    fn folders_of(&mut self, message: &str) -> Result<Vec<String>, Problem>;
    /// Makes a folder inside another and returns its id.
    fn make_folder(&mut self, folders: &Folders, parent: &str, name: &str) -> Result<String, Problem>;
    /// Returns the message's new id, where moving one changes it.
    fn relocate(&mut self, message: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem>;
    fn set_read(&mut self, message: &str, read: bool) -> Result<(), Problem>;
}

/// What the window may ask for. Both hold a folder's id.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// One of her topics, by its own layout.
    Topic(String),
    /// Straight into this folder.
    Folder(String),
}

/// What filing changed, which is what undoing it has to put back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub(crate) from: Vec<String>,
    /// None if the message already had this folder besides its inbox.
    pub(crate) to: Option<String>,
}

#[cfg(feature = "phone")]
impl Move {
    /// The folders the message was taken out of.
    pub fn places_before(&self) -> &[String] {
        &self.from
    }
}

#[derive(Debug)]
pub struct Filed {
    pub path: String,
    pub made_folder: bool,
    change: Move,
}

impl Filed {
    pub fn change(&self) -> &Move {
        &self.change
    }
    pub fn state(&self) -> SetAside {
        SetAside::Filed { path: self.path.clone(), change: self.change.clone() }
    }
}

/// Moves a message out of the inbox or archive. Nothing is changed or made
/// unless the message can be filed.
pub fn file(service: &mut dyn Service, filing: &Filing, message: &str, received_at: DateTime<Utc>, place: &Place) -> Result<Filed, Problem> {
    let folders = service.folders()?;
    let (start, layout) = match place {
        Place::Folder(id) => (id, Layout::Straight),
        Place::Topic(id) => {
            let topic = filing.topics.iter().find(|t| t.folder == *id).ok_or("That topic isn't in Settings any more. Choose another one.")?;
            (&topic.folder, topic.layout)
        }
    };
    let start = folders.target(start)?;
    let here = service.folders_of(message)?;
    let from = places_to_leave(&folders, &here)?;

    let steps = layout.steps(day_received(received_at));
    let found = folders.follow(&start.id, &steps);
    let mut target = found.last().map_or(&start.id, |f| &f.id).clone();
    let from: Vec<String> = from.into_iter().filter(|id| *id != target).collect();
    let missing = &steps[found.len()..];
    let already_there = missing.is_empty() && here.contains(&target);
    if already_there && from.is_empty() {
        return Err(format!("This message is already in {}.", folders.path(&target)).into());
    }

    let mut folders = folders.clone();
    for step in missing {
        let id = service.make_folder(&folders, &target, &step.name)?;
        folders.0.push(Folder { id: id.clone(), parent: Some(target), name: step.name.clone(), role: Role::Folder });
        target = id;
    }
    let path = folders.path(&target);
    let to = (!already_there).then_some(target);
    service.relocate(message, to.as_slice(), &from)?;
    Ok(Filed { path, made_folder: !missing.is_empty(), change: Move { from, to } })
}

/// The inbox or archive, whichever the message is in.
fn places_to_leave(folders: &Folders, here: &[String]) -> Result<Vec<String>, Problem> {
    // Ids that aren't folders, such as Gmail's mark for unread mail, say nothing.
    let known: Vec<&Folder> = here.iter().filter_map(|id| folders.get(id)).collect();
    if known.iter().any(|f| f.role.is_discarded()) {
        return Err("This message is in Trash or Spam now, so it wasn't filed.".into());
    }
    let leave: Vec<String> = known.iter().filter(|f| matches!(f.role, Role::Inbox | Role::Archive)).map(|f| f.id.clone()).collect();
    match known.first() {
        Some(other) if leave.is_empty() => Err(format!("This message is already in {}, so it wasn't moved.", folders.path(&other.id)).into()),
        // In no folder at all is how Gmail archives.
        _ => Ok(leave),
    }
}

/// Where the window may ask to put a message, besides her own folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Put {
    Trash,
    /// Only from Spam.
    Inbox,
}

/// Moves a message to Trash, or from Spam to the inbox. Nothing is deleted for good.
pub fn put(service: &mut dyn Service, message: &str, to: Put) -> Result<Filed, Problem> {
    let folders = service.folders()?;
    let here = service.folders_of(message)?;
    // Ids that aren't folders, such as Gmail's mark for unread mail, say nothing.
    let known: Vec<&Folder> = here.iter().filter_map(|id| folders.get(id)).collect();
    let (role, missing) = match to {
        Put::Trash => {
            if known.iter().any(|f| f.role.is_discarded()) {
                return Err("This message is in Trash or Spam already, so it wasn't moved.".into());
            }
            if let Some(other) = known.iter().find(|f| f.role == Role::Other) {
                return Err(format!("This message is in {}, so it wasn't moved.", folders.path(&other.id)).into());
            }
            (Role::Trash, "Couldn't find the Trash folder, so nothing was moved.")
        }
        Put::Inbox => {
            if !known.iter().any(|f| f.role == Role::Spam) {
                return Err("This message isn't in Spam any more, so it wasn't moved.".into());
            }
            (Role::Inbox, "Couldn't find the inbox, so nothing was moved.")
        }
    };
    let target = folders.0.iter().find(|f| f.role == role).ok_or(missing)?.id.clone();
    let leaves = |f: &&&Folder| to == Put::Trash || f.role == Role::Spam;
    let from: Vec<String> = known.iter().filter(leaves).map(|f| f.id.clone()).collect();
    let path = folders.places([target.as_str()]).concat();
    service.relocate(message, std::slice::from_ref(&target), &from)?;
    Ok(Filed { path, made_folder: false, change: Move { from, to: Some(target) } })
}

/// Puts a filed message back. False if it has been moved since: then it is left
/// where she put it.
pub fn unfile(service: &mut dyn Service, message: &str, change: &Move) -> Result<bool, Problem> {
    let folders = service.folders()?;
    let here = service.folders_of(message)?;
    let discarded = here.iter().filter(|id| change.to.as_ref() != Some(id)).filter_map(|id| folders.get(id)).any(|f| f.role.is_discarded());
    if discarded || change.to.as_ref().is_some_and(|to| !here.contains(to)) {
        return Ok(false);
    }
    service.relocate(message, &change.from, change.to.as_slice())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::Provider;

    fn folder(id: &str, parent: Option<&str>, name: &str, role: Role) -> Folder {
        Folder { id: id.into(), parent: parent.map(str::to_string), name: name.into(), role }
    }
    fn plain_folder(id: &str, parent: Option<&str>, name: &str) -> Folder {
        folder(id, parent, name, Role::Folder)
    }

    #[test]
    fn folders_for_years_and_months_count_as_the_one_they_are_in() {
        let mut all = Fake::with_message_in(&[]).folders;
        all.extend([
            plain_folder("b26-3", Some("b26"), "3"), plain_folder("b26-x", Some("b26"), "Car"), plain_folder("sh-m", Some("sh"), "May"),
            plain_folder("y", None, "2024"), plain_folder("ar24", Some("ar"), "2024"),
        ]);
        let folders = Folders(all);
        let topic = |id: &str| folders.topics([id]).pop();
        for (id, is) in [("b", "b"), ("b25", "b"), ("b25d", "b"), ("b26-11", "b"), ("b26-3", "b"), ("b26-x", "b26-x"), ("sh-m", "sh-m")] {
            assert_eq!(topic(id).as_deref(), Some(is), "{id}");
        }
        for none in ["in", "ar", "tr", "se", "y", "ar24", "gone"] {
            assert_eq!(topic(none), None, "{none}");
        }
        assert_eq!(folders.topics(["b25d", "in", "b26", "sh"]), ["b", "sh"], "each once");
        let known: Vec<String> = folders.known().into_iter().map(|f| f.path).collect();
        assert_eq!(known, ["Bills", "Bills > 2026 > Car", "Shopping", "Shopping > May"]);
    }

    #[test]
    fn a_message_is_shown_with_every_folder_it_is_in() {
        let mut all = Fake::with_message_in(&[]).folders;
        all[0].name = "INBOX".into();
        all.push(plain_folder("x", None, "Odd\u{202e}\r\nname"));
        let folders = Folders(all);
        assert_eq!(folders.places(["sh", "b26-11", "in", "gone"]), ["Inbox", "Bills > 2026 > 11", "Shopping"]);
        assert_eq!((folders.places(["ar"]), folders.places(["tr"]), folders.places(["x"])), (vec!["Archive".to_string()], vec!["Trash".to_string()], vec!["Odd name".to_string()]));
        assert!(folders.places([]).is_empty());
    }

    /// Bills has 2025, by name, and 2026, by number. One message, wherever `here` says.
    struct Fake {
        folders: Vec<Folder>,
        here: Vec<String>,
        changes: Vec<String>,
    }
    impl Fake {
        fn with_message_in(here: &[&str]) -> Self {
            let folders = vec![
                folder("in", None, "Inbox", Role::Inbox),
                folder("ar", None, "Archive", Role::Archive),
                folder("tr", None, "Trash", Role::Trash),
                folder("sp", None, "Spam", Role::Spam),
                folder("se", None, "Sent", Role::Other),
                plain_folder("b", None, "Bills"),
                plain_folder("b25", Some("b"), "2025"),
                plain_folder("b25d", Some("b25"), "december"),
                plain_folder("b26", Some("b"), "2026"),
                plain_folder("b26-11", Some("b26"), "11"),
                plain_folder("sh", None, "Shopping"),
            ];
            Fake { folders, here: here.iter().map(|h| h.to_string()).collect(), changes: Vec::new() }
        }
    }
    impl Service for Fake {
        fn folders(&mut self) -> Result<Folders, Problem> {
            Ok(Folders(self.folders.clone()))
        }
        fn folders_of(&mut self, _: &str) -> Result<Vec<String>, Problem> {
            Ok(self.here.clone())
        }
        fn make_folder(&mut self, _: &Folders, parent: &str, name: &str) -> Result<String, Problem> {
            let id = format!("{parent}/{name}");
            self.changes.push(format!("make {id}"));
            self.folders.push(plain_folder(&id, Some(parent), name));
            Ok(id)
        }
        fn relocate(&mut self, _: &str, add: &[String], remove: &[String]) -> Result<Option<String>, Problem> {
            self.changes.push(format!("add {add:?} remove {remove:?}"));
            self.here.retain(|h| !remove.contains(h));
            self.here.extend(add.iter().cloned());
            Ok(None)
        }
        fn set_read(&mut self, _: &str, _: bool) -> Result<(), Problem> {
            unreachable!()
        }
    }

    /// Noon, so that the day is the same in nearly every time zone.
    fn noon(date: &str) -> DateTime<Utc> {
        format!("{date}T12:00:00Z").parse().unwrap()
    }
    fn bills(layout: Layout) -> Filing {
        Filing { allowed: true, topics: vec![Topic { folder: "b".into(), path: "Bills".into(), layout }], ..Default::default() }
    }
    fn file_bill(fake: &mut Fake, layout: Layout, date: &str) -> Result<Filed, Problem> {
        file(fake, &bills(layout), "M1", noon(date), &Place::Topic("b".into()))
    }

    #[test]
    fn a_message_goes_where_the_day_it_came_says() {
        for (layout, date, path, target) in [
            (Layout::Straight, "2026-11-05", "Bills", "b"),
            (Layout::Year, "2026-11-05", "Bills > 2026", "b26"),
            (Layout::Month(MonthStyle::Number), "2026-11-05", "Bills > 2026 > 11", "b26-11"),
            // Named the other way there, so the month doesn't get a second folder.
            (Layout::Month(MonthStyle::Name), "2026-11-05", "Bills > 2026 > 11", "b26-11"),
            (Layout::Month(MonthStyle::Number), "2025-12-31", "Bills > 2025 > december", "b25d"),
        ] {
            let mut fake = Fake::with_message_in(&["in"]);
            let filed = file_bill(&mut fake, layout, date).unwrap();
            assert_eq!((filed.path.as_str(), filed.made_folder), (path, false));
            assert_eq!(fake.here, [target]);
            assert_eq!(fake.changes.len(), 1, "one move and nothing else");
        }
    }

    #[test]
    fn missing_year_and_month_folders_are_made_in_order() {
        let mut fake = Fake::with_message_in(&["in"]);
        let filed = file_bill(&mut fake, Layout::Month(MonthStyle::Name), "2027-01-02").unwrap();
        assert_eq!((filed.path.as_str(), filed.made_folder), ("Bills > 2027 > January", true));
        assert_eq!(fake.changes, ["make b/2027", "make b/2027/January", r#"add ["b/2027/January"] remove ["in"]"#]);

        let mut fake = Fake::with_message_in(&["in"]);
        file_bill(&mut fake, Layout::Month(MonthStyle::Number), "2026-12-24").unwrap();
        assert_eq!(fake.changes[0], "make b26/12");
    }

    #[test]
    fn a_message_that_cant_be_filed_changes_nothing() {
        for (here, why) in [(&["tr"][..], "Trash or Spam"), (&["sh"], "already in Shopping"), (&["se"], "already in Sent"), (&["in", "tr"], "Trash or Spam")] {
            let mut fake = Fake::with_message_in(here);
            let refused = file_bill(&mut fake, Layout::Month(MonthStyle::Name), "2030-01-02").unwrap_err();
            assert!(refused.text.contains(why), "{refused}");
            assert!(fake.changes.is_empty(), "no folder either: {:?}", fake.changes);
        }
        let mut fake = Fake::with_message_in(&["in"]);
        for place in [Place::Topic("sh".into()), Place::Folder("tr".into()), Place::Folder("in".into()), Place::Folder("nope".into())] {
            assert!(file(&mut fake, &bills(Layout::Year), "M1", noon("2026-11-05"), &place).is_err(), "{place:?}");
        }
        assert!(fake.changes.is_empty());
    }

    #[test]
    fn undoing_puts_a_message_back_exactly() {
        // Archived in Gmail, it is in no folder at all. The rest have other labels that must stay.
        for here in [&["in"][..], &["ar"], &[], &["in", "sh"], &["b26-11", "in"], &["UNREAD", "in"]] {
            let mut fake = Fake::with_message_in(here);
            let filed = file_bill(&mut fake, Layout::Month(MonthStyle::Number), "2026-11-05").unwrap();
            assert!(fake.here.contains(&"b26-11".to_string()) && !fake.here.iter().any(|h| h == "in" || h == "ar"), "{:?}", fake.here);
            assert!(unfile(&mut fake, "M1", &filed.change).unwrap());
            fake.here.sort();
            let mut before = here.to_vec();
            before.sort();
            assert_eq!(fake.here, before);
        }
    }

    #[test]
    fn a_message_goes_to_trash_or_out_of_spam_and_comes_back() {
        for (here, to, path, there) in [
            (&["in"][..], Put::Trash, "Trash", &["tr"][..]),
            (&["in", "sh", "b26"], Put::Trash, "Trash", &["tr"]),
            (&["UNREAD", "in"], Put::Trash, "Trash", &["UNREAD", "tr"]),
            // Archived in Gmail, it is in no folder at all.
            (&[], Put::Trash, "Trash", &["tr"]),
            (&["sp"], Put::Inbox, "Inbox", &["in"]),
            (&["UNREAD", "sp"], Put::Inbox, "Inbox", &["UNREAD", "in"]),
        ] {
            let mut fake = Fake::with_message_in(here);
            let filed = put(&mut fake, "M1", to).unwrap();
            assert_eq!((filed.path.as_str(), filed.made_folder, fake.here.as_slice()), (path, false, there.iter().map(|h| h.to_string()).collect::<Vec<_>>().as_slice()));
            assert_eq!(fake.changes.len(), 1, "one move and nothing else");
            assert!(unfile(&mut fake, "M1", &filed.change).unwrap());
            fake.here.sort();
            let mut before = here.to_vec();
            before.sort();
            assert_eq!(fake.here, before);
        }
    }

    #[test]
    fn a_message_that_isnt_where_it_was_changes_nothing() {
        for (here, to, why) in [
            (&["tr"][..], Put::Trash, "already"), (&["sp"], Put::Trash, "already"), (&["se"], Put::Trash, "in Sent"), (&["in", "se"], Put::Trash, "in Sent"),
            (&["in"], Put::Inbox, "isn't in Spam"), (&["tr"], Put::Inbox, "isn't in Spam"), (&["sh"], Put::Inbox, "isn't in Spam"), (&[], Put::Inbox, "isn't in Spam"),
        ] {
            let mut fake = Fake::with_message_in(here);
            let refused = put(&mut fake, "M1", to).unwrap_err();
            assert!(refused.text.contains(why), "{refused}");
            assert!(fake.changes.is_empty());
        }
        for (role, here, to) in [(Role::Trash, "in", Put::Trash), (Role::Inbox, "sp", Put::Inbox)] {
            let mut fake = Fake::with_message_in(&[here]);
            fake.folders.retain(|f| f.role != role);
            assert!(put(&mut fake, "M1", to).unwrap_err().text.contains("Couldn't find") && fake.changes.is_empty());
        }
        // Taken out of Trash, or thrown away after it was rescued.
        for (start, to, now) in [("in", Put::Trash, "sh"), ("sp", Put::Inbox, "tr")] {
            let mut fake = Fake::with_message_in(&[start]);
            let filed = put(&mut fake, "M1", to).unwrap();
            fake.here = vec![now.into()];
            assert!(!unfile(&mut fake, "M1", &filed.change).unwrap());
            assert_eq!(fake.here, [now]);
        }
    }

    #[test]
    fn undoing_leaves_a_message_that_was_moved_since() {
        for now in [&["sh"][..], &["b26-11", "tr"]] {
            let mut fake = Fake::with_message_in(&["in"]);
            let filed = file_bill(&mut fake, Layout::Month(MonthStyle::Number), "2026-11-05").unwrap();
            fake.here = now.iter().map(|h| h.to_string()).collect();
            assert!(!unfile(&mut fake, "M1", &filed.change).unwrap());
            assert_eq!(fake.here, now);
        }
    }

    #[test]
    fn the_layout_is_guessed_from_the_folders_already_there() {
        let guess = |months: &[(&str, &str)]| {
            let mut all = vec![plain_folder("t", None, "Topic")];
            for (i, (year, month)) in months.iter().enumerate() {
                all.push(plain_folder(&format!("y{i}"), Some("t"), year));
                all.push(plain_folder(&format!("m{i}"), Some(&format!("y{i}")), month));
            }
            Folders(all).suggested_layout("t")
        };
        assert_eq!(guess(&[]), Layout::Straight);
        assert_eq!(guess(&[("Taxes", "03")]), Layout::Straight);
        assert_eq!(guess(&[("2025", "Receipts")]), Layout::Year);
        assert_eq!(guess(&[("2025", "03")]), Layout::Month(MonthStyle::Number));
        assert_eq!(guess(&[("2025", "2025-03")]), Layout::Month(MonthStyle::YearAndNumber));
        assert_eq!(guess(&[("2025", "2024-03")]), Layout::Year, "a month of another year");
        assert_eq!(guess(&[("2025", "03 - March")]), Layout::Month(MonthStyle::NumberDashName));
        assert_eq!(guess(&[("2025", "May")]), Layout::Month(MonthStyle::Name));
        assert_eq!(guess(&[("2025", "May"), ("2025", "Jun")]), Layout::Month(MonthStyle::Short));
    }

    #[test]
    fn only_real_folders_are_offered_and_their_names_are_cleaned() {
        let mut fake = Fake::with_message_in(&[]);
        fake.folders.push(plain_folder("x", None, "Odd\u{202e}\r\nname"));
        // Two folders inside each other, as only a broken answer could say.
        fake.folders.extend([plain_folder("l1", Some("l2"), "Loop"), plain_folder("l2", Some("l1"), "Loop")]);
        let paths: Vec<String> = fake.folders().unwrap().choices().into_iter().map(|c| c.path).filter(|p| !p.contains("Loop")).collect();
        assert_eq!(paths, ["Archive", "Bills", "Bills > 2025", "Bills > 2025 > december", "Bills > 2026", "Bills > 2026 > 11", "Odd name", "Shopping"]);
    }

    #[test]
    fn what_the_window_sends_is_understood() {
        use crate::review::Choice;
        let place = |text: &str| serde_json::from_str::<Place>(text);
        assert!(matches!(place(r#"{"topic":"b"}"#), Ok(Place::Topic(id)) if id == "b"));
        assert!(matches!(place(r#"{"folder":"b"}"#), Ok(Place::Folder(id)) if id == "b"));
        assert!(place(r#"{"path":"Bills"}"#).is_err());
        let put = |text: &str| serde_json::from_value::<Put>(text.into());
        assert_eq!((put("trash").unwrap(), put("inbox").unwrap(), put("spam").is_err()), (Put::Trash, Put::Inbox, true));
        assert_eq!(serde_json::from_str::<Layout>(r#"{"month":"year-and-number"}"#).unwrap(), Layout::Month(MonthStyle::YearAndNumber));
        for (text, choice) in [("done", Choice::Done), ("later", Choice::Later), ("mark-read", Choice::MarkRead), ("put-back", Choice::PutBack)] {
            assert_eq!(serde_json::from_value::<Choice>(text.into()).unwrap(), choice);
        }
        let filed = SetAside::Filed { path: "Bills".into(), change: Move { from: Vec::new(), to: None } };
        for (state, text) in [(SetAside::MarkedRead, "marked-read"), (filed, "filed")] {
            assert_eq!(serde_json::to_value(state).unwrap()["state"], text, "the names in STATES in app.js");
        }
    }

    #[test]
    fn topics_belong_to_one_account_and_outlast_turning_it_off() {
        let store = TempStore::new("filing");
        let folders = Fake::with_message_in(&[]).folders().unwrap();
        let [a, b] = ["a@x.example", "b@x.example"].map(|address| Account::new(Provider::Gmail, address));
        store.allow_changes(&a, true).unwrap();
        store.save_topic(&a, &folders, "b26", Layout::Year).unwrap();
        store.save_topic(&a, &folders, "b26", Layout::Straight).unwrap();
        assert!(store.save_topic(&a, &folders, "tr", Layout::Straight).is_err());
        store.remember_topic(&a, "shop@x.example", "b26").unwrap();
        store.allow_changes(&a, false).unwrap();
        let saved = store.filing(&a).unwrap();
        assert_eq!(saved.topics, [Topic { folder: "b26".into(), path: "Bills > 2026".into(), layout: Layout::Straight }]);
        assert_eq!((saved.allowed, saved.last_topic("shop@x.example").as_deref()), (false, Some("b26")));
        assert_eq!(store.filing(&b).unwrap(), Filing::default());

        store.remove_topic(&a, "b26").unwrap();
        assert_eq!(store.filing(&a).unwrap(), Filing::default());
        std::fs::write(store.file(FILE), "{").unwrap();
        assert!(store.filing(&a).unwrap_err().contains("damaged") && store.allow_changes(&a, true).is_err());
        store.forget_filing(&a).unwrap();
        assert_eq!(store.filing(&a).unwrap(), Filing::default());
    }
}
