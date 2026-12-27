//! Secrets that the person keeps in contacts: finding them, copying them to
//! 1Password, and changing the contact.
//!
//! What is found stays in memory. The window names a contact and what is in it by
//! number. It gets a secret only when the person presses Show or Edit, through
//! `reveal`, `texts` and `review`. `Finds::apply` is the only way to change a
//! contact. It makes the changes that the person reviewed and no others, and where
//! the review said that something is in 1Password, it looks again first.

mod edits;
pub mod onepassword;
pub mod secrets;
mod shown;
mod vcard;

pub use edits::{Change, Edit};
pub(crate) use edits::holds;
pub use shown::{Editable, Leaving, Listed, Outcome, Review, Reviewed};
pub(crate) use vcard::{change as change_vcard, read as read_vcard};

use crate::problem::Problem;
use crate::{clean_text, MAX_NAME};
use onepassword::{Entry, Failure, Op, Record, Saved, Vault};
use secrets::{Card, Field, Find, Kind, Place};
use shown::{hidden, marked, pieces, Piece, ReviewedField, ShownField, ShownItem, ShownPart};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// The contacts of one account, and what to know about reading them.
#[derive(Default)]
pub struct Cards {
    pub cards: Vec<Card>,
    /// There were more than the app reads.
    pub cut: bool,
}

/// The only change this app can make to a contact.
pub trait ContactChanger {
    /// Changes the text of fields that are still exactly as they were found, all
    /// of them or none. Returns the contact as it is then.
    fn change(&mut self, edit: &Edit) -> Result<Card, Problem>;
}

pub(crate) const CHANGED_SINCE: &str = "This contact has changed since it was checked, so nothing was saved. Check contacts again.";
pub(crate) const NOT_CONFIRMED: &str = "The app couldn't confirm the change. Look at the contact, then check contacts again.";
const DIFFERENT: &str = "The item in 1Password doesn't hold the same as the contact. Look at the item in 1Password. If you delete it, you can save it again.";
const NOT_LISTED: &str = "That isn't in the list any more. Check contacts again.";
const IN_1PASSWORD: &str = "This is in 1Password already, so it can't be changed here.";
const NO_NAME: &str = "A contact needs a name. Leave at least one part of it.";

/// Something to save in 1Password.
struct Part {
    id: u32,
    field: usize,
    range: Range<usize>,
    kind: Kind,
    /// The person picked it.
    picked: bool,
    /// The person said what it is.
    labeled: bool,
    item: Option<u32>,
}

/// An item this app made in 1Password.
struct Item {
    id: u32,
    entry: Entry,
    saved: Saved,
    /// 1Password gave back exactly what the contact holds.
    verified: bool,
}

struct Held {
    account: String,
    card: Card,
    parts: Vec<Part>,
    items: Vec<Item>,
    /// New text for fields, by their place in the card.
    draft: BTreeMap<usize, String>,
    /// What the person said isn't a secret, until the next check.
    dropped: Vec<String>,
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

impl Held {
    fn value(&self, part: &Part) -> &str {
        &self.card.fields[part.field].text[part.range.clone()]
    }

    fn secrets(&self) -> Vec<&str> {
        self.parts.iter().filter(|p| p.kind.is_secret()).map(|p| self.value(p)).collect()
    }

    /// Text on one line, without any secret in it.
    fn safe(&self, text: &str) -> String {
        let shown = pieces(text, &hidden(text, std::iter::empty(), &self.secrets()), false);
        clean_text(&shown.iter().map(|p| if p.hidden { "•••" } else { &p.text }).collect::<String>(), MAX_NAME)
    }

    fn name(&self) -> String {
        let name = self.safe(&self.card.name);
        if name.is_empty() { "a contact without a name".into() } else { name }
    }

    fn pieces_of(&self, field: usize, reveal: bool) -> Vec<Piece> {
        let text = &self.card.fields[field].text;
        let here = self.parts.iter().filter(|p| p.field == field && p.kind.is_secret()).map(|p| p.range.clone());
        pieces(text, &hidden(text, here, &self.secrets()), reveal)
    }

    /// What of a part the window may have.
    fn text_of(&self, part: &Part, reveal: bool) -> String {
        match (part.kind.is_secret(), reveal) {
            (true, false) => String::new(),
            (false, false) => self.safe(self.value(part)),
            _ => marked(self.value(part)),
        }
    }

    fn verified(&self, part: &Part) -> Option<&Item> {
        part.item.and_then(|id| self.items.iter().find(|i| i.id == id && i.verified))
    }

    /// Whether the changed text has the part less often than the contact does.
    fn is_leaving(&self, part: &Part) -> bool {
        let value = self.value(part);
        self.draft.get(&part.field).is_some_and(|new| new.matches(value).count() < self.card.fields[part.field].text.matches(value).count())
    }

    fn listed(&self, id: u32, reveal: bool) -> Listed {
        let fields = self.card.fields.iter().enumerate();
        let fields = fields.map(|(i, f)| ShownField { place: f.place, label: self.safe(&f.label), editable: f.editable, pieces: self.pieces_of(i, reveal) }).collect();
        let parts = self.parts.iter().map(|p| ShownPart {
            id: p.id, kind: p.kind, name: p.kind.name(), text: self.text_of(p, reveal), found: !p.picked, item: self.verified(p).map(|i| i.id),
        });
        let items = self.items.iter().filter(|i| i.verified).map(|item| {
            let (removable, by_hand): (Vec<&Part>, Vec<&Part>) = self.parts.iter().filter(|p| p.item == Some(item.id)).partition(|p| self.card.fields[p.field].editable);
            ShownItem {
                id: item.id,
                title: item.entry.title.clone(),
                vault: item.saved.vault_name().into(),
                removable: !removable.is_empty(),
                by_hand: !by_hand.is_empty(),
                removing: !removable.is_empty() && removable.iter().all(|p| self.is_leaving(p)),
            }
        });
        Listed { id, account: self.account.clone(), contact: self.name(), fields, parts: parts.collect(), items: items.collect(), changed: !self.draft.is_empty() }
    }

    /// The contact as it would be with the changes.
    fn changed(&self) -> Card {
        let mut card = self.card.clone();
        for (at, text) in &self.draft {
            card.fields[*at].text.clone_from(text);
        }
        card.name = card.fields.iter().filter(|f| f.place == Place::Name).map(|f| f.text.trim()).collect::<Vec<_>>().join(" ");
        card
    }

    /// Takes on the changes, unless they would leave the contact without a name.
    fn set_draft(&mut self, draft: BTreeMap<usize, String>) -> Result<(), String> {
        let before = std::mem::replace(&mut self.draft, draft);
        let has_name = |card: &Card| card.fields.iter().any(|f| f.place == Place::Name && !f.text.trim().is_empty());
        if has_name(&self.card) && !has_name(&self.changed()) {
            self.draft = before;
            return Err(NO_NAME.into());
        }
        Ok(())
    }

    fn edit(&self) -> Edit {
        let change = |(at, new): (&usize, &String)| {
            let field = &self.card.fields[*at];
            Change { place: field.place, key: field.key.clone(), old: field.text.clone(), new: (!new.trim().is_empty()).then(|| new.clone()) }
        };
        Edit { card: self.card.id.clone(), changes: self.draft.iter().map(change).collect() }
    }

    fn reviewed(&self, id: u32, reveal: bool) -> Reviewed {
        let changed = self.changed();
        // What the person typed can hold a secret too.
        let typed = secrets::find(&changed);
        let mut secrets = self.secrets();
        secrets.extend(typed.iter().map(|f| &changed.fields[f.field].text[f.range.clone()]));
        let fields = self.draft.iter().map(|(at, new)| {
            let field = &self.card.fields[*at];
            let here = typed.iter().filter(|f| f.field == *at).map(|f| f.range.clone());
            let after = if new.trim().is_empty() { Vec::new() } else { pieces(new, &hidden(new, here, &secrets), reveal) };
            ReviewedField { place: field.place, label: self.safe(&field.label), before: self.pieces_of(*at, reveal), after }
        });
        let leaving = self.parts.iter().filter(|p| self.is_leaving(p));
        let leaving = leaving.map(|p| Leaving { name: p.kind.name(), text: self.text_of(p, reveal), in_1password: self.verified(p).is_some() });
        Reviewed { id, account: self.account.clone(), contact: self.name(), fields: fields.collect(), leaving: leaving.collect() }
    }

    /// Looks up again what the review called saved. Fails if any of it is gone.
    fn check_leaving(&mut self, op: Option<&Op>) -> Result<(), String> {
        let leaving: Vec<u32> = self.parts.iter().filter(|p| self.is_leaving(p)).filter_map(|p| self.verified(p)).map(|i| i.id).collect();
        for item in self.items.iter_mut().filter(|i| leaving.contains(&i.id)) {
            match op.ok_or(Failure::Missing)?.compare(&item.saved, &item.entry)? {
                Record::Same => {}
                Record::Gone => {
                    item.verified = false;
                    return Err("The item isn't in 1Password any more. The contact stays as it is. Save it again first.".into());
                }
                Record::Different => {
                    item.verified = false;
                    return Err(DIFFERENT.into());
                }
            }
        }
        Ok(())
    }
}

/// What the last check of contacts found, until the app closes.
#[derive(Default)]
pub struct Finds {
    next: u32,
    held: BTreeMap<u32, Held>,
    /// Moves on with every change, so that only what was reviewed can be saved.
    version: u32,
}

impl Finds {
    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// Anything that could change what a review says goes through here.
    fn at(&mut self, id: u32) -> Result<&mut Held, String> {
        self.version += 1;
        self.held.get_mut(&id).ok_or_else(|| NOT_LISTED.into())
    }

    /// Replaces what was found in this account. What the person picked and what is
    /// in 1Password already stays so, where the contact still holds it.
    pub fn replace(&mut self, account: &str, cards: &[Card]) {
        self.version += 1;
        let before = std::mem::take(&mut self.held);
        let (old, others): (BTreeMap<_, _>, BTreeMap<_, _>) = before.into_iter().partition(|(_, held)| held.account == account);
        self.held = others;
        let mut old: HashMap<String, (u32, Held)> = old.into_iter().map(|(id, held)| (held.card.id.clone(), (id, held))).collect();
        for card in cards {
            let (id, mut old) = old.remove(&card.id).unzip();
            old.iter_mut().for_each(|old| old.dropped.clear());
            if let Some(held) = self.renewed(account, card.clone(), old) {
                let id = id.unwrap_or_else(|| self.number());
                self.held.insert(id, held);
            }
        }
    }

    /// Goes through a contact. None if it holds nothing to move.
    fn renewed(&mut self, account: &str, card: Card, old: Option<Held>) -> Option<Held> {
        let mut held = Held { account: account.into(), card, parts: Vec::new(), items: Vec::new(), draft: BTreeMap::new(), dropped: Vec::new() };
        let mut finds = secrets::find(&held.card);
        let dropped = old.as_ref().map(|old| old.dropped.clone()).unwrap_or_default();
        let is_kept = |f: &Find| !dropped.iter().any(|d| *d == held.card.fields[f.field].text[f.range.clone()]);
        finds.retain(is_kept);
        let mut names = secrets::usernames(&held.card, &finds);
        names.retain(is_kept);
        finds.extend(names);
        for Find { field, range, kind } in finds {
            let id = self.number();
            held.parts.push(Part { id, field, range, kind, picked: false, labeled: false, item: None });
        }
        if let Some(mut old) = old {
            for mut part in std::mem::take(&mut old.parts).into_iter().filter(|p| p.picked || p.labeled || p.item.is_some()) {
                let Some((field, range)) = found_again(&held.card.fields, &old.card.fields[part.field], &part.range) else { continue };
                held.parts.retain(|p| p.field != field || !overlap(&p.range, &range));
                (part.field, part.range) = (field, range);
                held.parts.push(part);
            }
            old.items.retain(|item| held.parts.iter().any(|p| p.item == Some(item.id)));
            held.items = old.items;
        }
        held.dropped = dropped;
        held.parts.sort_by_key(|p| (p.field, p.range.start));
        // A username that the app only suggested says nothing by itself.
        held.parts.iter().any(|p| p.kind.is_secret() || p.picked || p.labeled || p.item.is_some()).then_some(held)
    }

    pub fn forget(&mut self, account: &str) {
        self.version += 1;
        self.held.retain(|_, held| held.account != account);
    }

    /// Forgets everything, for when the window is closed and the app goes on.
    pub fn clear(&mut self) {
        self.version += 1;
        self.held.clear();
    }

    /// Takes the contact off the list. It stays as it is.
    pub fn hide(&mut self, id: u32) {
        self.version += 1;
        self.held.remove(&id);
    }

    pub fn list(&self) -> Vec<Listed> {
        self.held.iter().map(|(id, held)| held.listed(*id, false)).collect()
    }

    /// The contact with its secrets, for when the person presses Show.
    pub fn reveal(&self, id: u32) -> Result<Listed, String> {
        self.held.get(&id).map(|held| held.listed(id, true)).ok_or_else(|| NOT_LISTED.into())
    }

    /// The text of each field as it is written, with the changes so far, for when
    /// the person presses Edit.
    pub fn texts(&self, id: u32) -> Result<Vec<Editable>, String> {
        let held = self.held.get(&id).ok_or(NOT_LISTED)?;
        let text = |i: usize, f: &Field| held.draft.get(&i).unwrap_or(&f.text).clone();
        Ok(held.card.fields.iter().enumerate().map(|(i, f)| Editable { field: i, place: f.place, label: clean_text(&f.label, MAX_NAME), text: text(i, f), editable: f.editable }).collect())
    }

    /// Adds what the person picked in a field. `start` and `end` count in UTF-16.
    pub fn highlight(&mut self, id: u32, field: usize, start: usize, end: usize) -> Result<(), String> {
        const MAX_PICKED: usize = 1000;
        let new = self.number();
        let held = self.at(id)?;
        let text = held.card.fields.get(field).map(|f| f.text.as_str()).ok_or(NOT_LISTED)?;
        let place = |at| shown::from_utf16(text, at).ok_or("Select the text once more.");
        let (start, end) = (place(start)?, place(end)?);
        let range = if start < end { secrets::trimmed(text, start..end) } else { start..start };
        if range.is_empty() {
            return Err("Select some text first.".into());
        }
        if range.len() > MAX_PICKED {
            return Err("That is too much for one part. Select less.".into());
        }
        if held.parts.iter().any(|p| p.field == field && overlap(&p.range, &range) && p.item.is_some()) {
            return Err(IN_1PASSWORD.into());
        }
        let is_there = |p: &Part| p.field == field && p.range == range;
        if held.parts.iter().any(is_there) {
            return Err("That is in the list already.".into());
        }
        held.parts.retain(|p| p.field != field || !overlap(&p.range, &range));
        let others: Vec<Kind> = held.parts.iter().map(|p| p.kind).collect();
        let kind = secrets::suggest(&held.card.fields[field], range.clone(), &others);
        held.parts.push(Part { id: new, field, range, kind, picked: true, labeled: false, item: None });
        held.parts.sort_by_key(|p| (p.field, p.range.start));
        Ok(())
    }

    /// The person says what a part is.
    pub fn label(&mut self, id: u32, part: u32, kind: Kind) -> Result<(), String> {
        let part = self.at(id)?.parts.iter_mut().find(|p| p.id == part).ok_or(NOT_LISTED)?;
        if part.item.is_some() {
            return Err(IN_1PASSWORD.into());
        }
        (part.kind, part.labeled) = (kind, true);
        Ok(())
    }

    /// The person says that it isn't a secret, or that it shouldn't be saved. The
    /// contact stays listed, so that something else in it can be picked.
    pub fn drop_part(&mut self, id: u32, part: u32) -> Result<(), String> {
        let held = self.at(id)?;
        let at = held.parts.iter().position(|p| p.id == part).ok_or(NOT_LISTED)?;
        if held.parts[at].item.is_some() {
            return Err(IN_1PASSWORD.into());
        }
        let value = held.value(&held.parts[at]).to_string();
        held.dropped.push(value);
        held.parts.remove(at);
        Ok(())
    }

    /// Copies what isn't in 1Password yet there, as one item, reads it back and compares.
    pub fn save(&mut self, id: u32, op: &Op, vault: &Vault) -> Result<(), String> {
        let new = self.number();
        let held = self.at(id)?;
        // An earlier try may have saved it and then failed to check it.
        if let Some(at) = held.items.iter().position(|i| !i.verified) {
            let item = &mut held.items[at];
            match op.compare(&item.saved, &item.entry)? {
                Record::Same => item.verified = true,
                // Saving again would only add another one like it.
                Record::Different => return Err(DIFFERENT.into()),
                Record::Gone => {
                    let gone = held.items.remove(at).id;
                    held.parts.iter_mut().filter(|p| p.item == Some(gone)).for_each(|p| p.item = None);
                }
            }
        }
        let parts: Vec<&Part> = held.parts.iter().filter(|p| p.item.is_none()).collect();
        let title = match parts[..] {
            [] if held.items.is_empty() => return Err("Select what to save first.".into()),
            [] => return Ok(()),
            [one] => format!("{} from {}", one.kind.name(), held.name()),
            _ => held.name(),
        };
        let entry = Entry { title, parts: parts.iter().map(|p| (p.kind, held.value(p).to_string())).collect() };
        let saved = match op.look_for(vault, &entry)? {
            Some(saved) => saved,
            None => op.create(vault, &entry)?,
        };
        held.parts.iter_mut().filter(|p| p.item.is_none()).for_each(|p| p.item = Some(new));
        held.items.push(Item { id: new, entry, saved, verified: false });
        let Some(item) = held.items.last_mut() else { return Ok(()) };
        match op.compare(&item.saved, &item.entry)? {
            Record::Same => item.verified = true,
            Record::Different => return Err(DIFFERENT.into()),
            Record::Gone => return Err("1Password doesn't have the new item. Try again.".into()),
        }
        Ok(())
    }

    /// Adds taking out what is in this item to the changes. `confirmed` is the
    /// person's word that they saw it in 1Password.
    pub fn stage_removal(&mut self, id: u32, item: u32, confirmed: bool) -> Result<(), String> {
        let held = self.at(id)?;
        if !held.items.iter().any(|i| i.id == item && i.verified) {
            return Err("Save it to 1Password first.".into());
        }
        if !confirmed {
            return Err("Look at the item in 1Password first, then tick the box.".into());
        }
        let mut draft = held.draft.clone();
        // The last ones first, so that the places of the others stay right.
        for part in held.parts.iter().rev().filter(|p| p.item == Some(item) && held.card.fields[p.field].editable && !held.is_leaving(p)) {
            let value = held.value(part);
            match held.draft.get(&part.field) {
                None => _ = draft.entry(part.field).or_insert_with(|| held.card.fields[part.field].text.clone()).drain(part.range.clone()),
                // The person changed the field, so it may be anywhere.
                Some(_) => {
                    let text = draft.entry(part.field).or_default();
                    let mut places = text.match_indices(value).map(|(at, _)| at);
                    let (Some(at), None) = (places.next(), places.next()) else {
                        return Err("You changed this text, so the app can't tell what to take out. Use Edit instead.".into());
                    };
                    text.replace_range(at..at + value.len(), "");
                }
            }
        }
        if draft == held.draft {
            return Err("The app can't take this out by itself. Remove it in your contacts.".into());
        }
        held.set_draft(draft)
    }

    /// Adds what the person typed to the changes: the new text of some fields.
    pub fn stage_edit(&mut self, id: u32, texts: &[(usize, String)]) -> Result<(), String> {
        let held = self.at(id)?;
        let mut draft = held.draft.clone();
        for (at, text) in texts {
            let field = held.card.fields.get(*at).ok_or(NOT_LISTED)?;
            match edits::typed(field, text)? {
                None => _ = draft.remove(at),
                Some(_) if !field.editable => return Err("The app can't change this part of a contact. Change it in your contacts.".into()),
                Some(text) => _ = draft.insert(*at, text),
            }
        }
        held.set_draft(draft)
    }

    /// Forgets the changes to one contact, or to all.
    pub fn discard(&mut self, id: Option<u32>) {
        self.version += 1;
        self.held.iter_mut().filter(|(i, _)| id.is_none_or(|id| id == **i)).for_each(|(_, held)| held.draft.clear());
    }

    /// Everything that `apply` would change.
    pub fn review(&self, reveal: bool) -> Review {
        let changed = self.held.iter().filter(|(_, held)| !held.draft.is_empty());
        Review { token: self.version, contacts: changed.map(|(id, held)| held.reviewed(*id, reveal)).collect() }
    }

    /// Makes the changes that `review` showed, one contact after the other. A
    /// contact that can't be changed keeps its changes for another try. `allowed`
    /// is asked for each contact, and `connect` once for each account.
    pub fn apply(
        &mut self, token: u32, op: Option<&Op>, allowed: impl Fn(&str) -> Result<(), String>, connect: impl Fn(&str) -> Result<Box<dyn ContactChanger>, String>,
    ) -> Result<Vec<Outcome>, String> {
        if token != self.version {
            return Err("Something changed since you looked at this. Look at the changes again.".into());
        }
        self.version += 1;
        let mut changers: HashMap<String, Box<dyn ContactChanger>> = HashMap::new();
        let mut outcomes = Vec::new();
        let ids: Vec<u32> = self.held.iter().filter(|(_, held)| !held.draft.is_empty()).map(|(id, _)| *id).collect();
        for id in ids {
            let Some(held) = self.held.get_mut(&id) else { continue };
            let contact = held.name();
            let mut change = || -> Result<Card, String> {
                allowed(&held.account)?;
                held.check_leaving(op)?;
                // Asked again, because 1Password may have kept the person busy for a while.
                allowed(&held.account)?;
                if !changers.contains_key(&held.account) {
                    changers.insert(held.account.clone(), connect(&held.account)?);
                }
                let changer = changers.get_mut(&held.account).ok_or(NOT_LISTED)?;
                Ok(changer.change(&held.edit())?)
            };
            let error = match change() {
                Ok(card) => {
                    if let Some(old) = self.held.remove(&id) {
                        let account = old.account.clone();
                        if let Some(held) = self.renewed(&account, card, Some(old)) {
                            self.held.insert(id, held);
                        }
                    }
                    None
                }
                Err(why) => Some(why),
            };
            outcomes.push(Outcome { id, contact, error });
        }
        Ok(outcomes)
    }
}

/// Where a part is in the fields of a contact that was read again.
fn found_again(fields: &[Field], old: &Field, range: &Range<usize>) -> Option<(usize, Range<usize>)> {
    let alike = || fields.iter().enumerate().filter(|(_, f)| f.place == old.place);
    if let Some((i, _)) = alike().find(|(_, f)| f.key == old.key && f.text == old.text).or_else(|| alike().find(|(_, f)| f.text == old.text)) {
        return Some((i, range.clone()));
    }
    let value = &old.text[range.clone()];
    let mut places = alike().flat_map(|(i, f)| f.text.match_indices(value).map(move |(at, _)| (i, at..at + value.len())));
    // In several places, it could be any of them.
    places.next().filter(|_| places.next().is_none())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use onepassword::tests::{op, vault, State};
    use secrets::tests::{card, field};
    use std::sync::{Arc, Mutex};

    /// The change that takes `gone` out of a field, for testing the services.
    pub(crate) fn without(card: &Card, field: usize, gone: &str) -> Edit {
        edit_of(card, &[(field, &card.fields[field].text.replacen(gone, "", 1))])
    }
    pub(crate) fn edit_of(card: &Card, texts: &[(usize, &str)]) -> Edit {
        let mut finds = Finds::default();
        finds.held.insert(1, Held { account: "a".into(), card: card.clone(), parts: vec![], items: vec![], draft: BTreeMap::new(), dropped: vec![] });
        finds.held.get_mut(&1).unwrap().draft = texts.iter().map(|(at, text)| (*at, text.to_string())).collect();
        finds.held[&1].edit()
    }

    /// A service with some contacts, which notes what it is asked to change.
    #[derive(Clone, Default)]
    struct Service {
        cards: Arc<Mutex<Vec<Card>>>,
        changes: Arc<Mutex<Vec<String>>>,
    }
    impl ContactChanger for Service {
        fn change(&mut self, edit: &Edit) -> Result<Card, Problem> {
            let mut cards = self.cards.lock().unwrap();
            let card = cards.iter_mut().find(|c| c.id == edit.card).unwrap();
            card.fields = edit.expected(card)?;
            self.changes.lock().unwrap().extend(edit.changes.iter().map(|c| format!("{}: {}", edit.card, c.new.as_deref().unwrap_or("(gone)"))));
            Ok(card.clone())
        }
    }

    struct Setup {
        finds: Finds,
        state: Arc<Mutex<State>>,
        op: Op,
        service: Service,
    }
    impl Setup {
        fn new(cards: Vec<Card>) -> Self {
            let state = State::shared();
            let mut finds = Finds::default();
            finds.replace("a", &cards);
            Setup { finds, op: op(&state), state, service: Service { cards: Arc::new(Mutex::new(cards)), ..Default::default() } }
        }
        fn note(text: &str) -> Self {
            Self::new(vec![card("Nora", vec![field(Place::Note, "", text)])])
        }
        fn id(&self) -> u32 {
            self.finds.list()[0].id
        }
        fn save(&mut self) -> Result<(), String> {
            let id = self.id();
            self.finds.save(id, &self.op, &vault())
        }
        fn remove(&mut self, item: usize, confirmed: bool) -> Result<(), String> {
            let listed = &self.finds.list()[0];
            self.finds.stage_removal(listed.id, listed.items.get(item).map_or(0, |i| i.id), confirmed)
        }
        fn apply(&mut self) -> Vec<Option<String>> {
            let token = self.finds.review(false).token;
            let connect = |_: &str| Ok(Box::new(self.service.clone()) as Box<dyn ContactChanger>);
            self.finds.apply(token, Some(&self.op), |_| Ok(()), connect).unwrap().into_iter().map(|o| o.error).collect()
        }
        fn pick(&mut self, text: &str) -> Result<(), String> {
            let id = self.id();
            let units = |text: &str| text.encode_utf16().count();
            let start = units(self.finds.held[&id].card.fields[0].text.split_once(text).unwrap().0);
            self.finds.highlight(id, 0, start, start + units(text))
        }
        fn parts(&self) -> Vec<(Kind, String, bool)> {
            let id = self.id();
            self.finds.reveal(id).unwrap().parts.into_iter().map(|p| (p.kind, p.text, p.item.is_some())).collect()
        }
        fn changes(&self) -> Vec<String> {
            self.service.changes.lock().unwrap().clone()
        }
    }
    fn json(value: impl serde::Serialize) -> String {
        serde_json::to_string(&value).unwrap()
    }

    #[test]
    fn the_whole_contact_is_listed_and_its_secrets_only_on_request() {
        let mut s = Setup::new(vec![card("Bank PIN 4821", vec![field(Place::Note, "", "Router\nuser: nora.w\npass 4821\npw: Sunny24"), field(Place::Phone, "pin 4821", "415-555-0132")]), card("Tea", vec![])]);
        let list = s.finds.list();
        assert_eq!(list.len(), 1);
        let text: Vec<_> = list[0].fields[0].pieces.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(text, ["Router\nuser: nora.w\npass ", "", "\npw: ", ""]);
        assert_eq!((list[0].contact.as_str(), list[0].fields[1].label.as_str()), ("Bank PIN •••", "pin •••"));
        assert_eq!(list[0].parts.iter().map(|p| (p.kind, p.text.as_str())).collect::<Vec<_>>(), [(Kind::Username, "nora.w"), (Kind::Password, ""), (Kind::Pin, "")]);
        let id = s.id();
        s.finds.stage_edit(id, &[(0, "pw: Sunny24, new pw: Rainy25".into())]).unwrap();
        for shown in [json(s.finds.list()), json(s.finds.review(false))] {
            assert!(!shown.contains("4821") && !shown.contains("Sunny") && !shown.contains("Rainy"), "{shown}");
        }
        assert!(json(s.finds.reveal(id).unwrap()).contains("Sunny24") && json(s.finds.review(true)).contains("Rainy25"));
        assert!(json(s.finds.texts(id).unwrap()).contains("Rainy25"));
        assert!(s.finds.reveal(99).is_err() && s.finds.texts(99).is_err());
    }

    #[test]
    fn a_picked_text_takes_the_place_of_what_it_overlaps() {
        let mut s = Setup::note("é😀 nora and Sunny24x\npw: Sunny24");
        let id = s.id();
        assert_eq!(s.parts(), [(Kind::Password, "Sunny24".into(), false)]);
        s.finds.highlight(id, 0, 3, 9).unwrap();
        s.finds.highlight(id, 0, 13, 21).unwrap();
        assert_eq!(s.parts(), [(Kind::Username, "nora".into(), false), (Kind::Password, "Sunny24x".into(), false), (Kind::Password, "Sunny24".into(), false)]);
        // The whole last line.
        s.finds.highlight(id, 0, 22, 33).unwrap();
        assert_eq!(s.parts()[2], (Kind::Other, "pw: Sunny24".into(), false));
        for (start, end) in [(2, 5), (3, 4), (5, 5), (9, 3), (0, 99)] {
            assert!(s.finds.highlight(id, 0, start, end).is_err(), "{start} {end}");
        }
        assert!(s.finds.highlight(id, 7, 0, 1).is_err() && s.finds.highlight(9, 0, 0, 1).is_err());
        assert!(s.pick("nora").unwrap_err().contains("already"));

        let part = s.finds.list()[0].parts[0].id;
        s.finds.label(id, part, Kind::Other).unwrap();
        assert_eq!(s.finds.list()[0].parts[0].text, "");
        s.finds.drop_part(id, part).unwrap();
        assert_eq!(s.parts().len(), 2);
    }

    #[test]
    fn several_parts_become_one_item_and_later_ones_another() {
        let mut s = Setup::note("user: nora.w\npw: Sunny24\nquestion: blue");
        s.save().unwrap();
        s.save().unwrap();
        assert_eq!(s.state.lock().unwrap().items.len(), 1);
        assert!(s.parts().iter().all(|p| p.2));
        let id = s.id();
        let part = s.finds.list()[0].parts[0].id;
        assert!(s.finds.label(id, part, Kind::Other).is_err() && s.finds.drop_part(id, part).is_err() && s.pick("w\npw").is_err());
        s.pick("blue").unwrap();
        s.save().unwrap();
        let titles: Vec<_> = s.finds.list()[0].items.iter().map(|i| i.title.clone()).collect();
        assert_eq!(titles, ["Nora", "Other text from Nora"]);
    }

    #[test]
    fn removing_needs_the_item_and_the_persons_word() {
        let mut s = Setup::note("user: nora.w\nPIN: 4821\npw: Sunny24");
        assert!(s.remove(0, true).unwrap_err().contains("Save it to 1Password first"));
        s.save().unwrap();
        assert!(s.remove(0, false).unwrap_err().contains("tick the box"));
        assert!(s.finds.review(false).contacts.is_empty());
        s.remove(0, true).unwrap();
        let review = s.finds.review(true);
        assert_eq!(review.contacts[0].fields[0].after[0].text, "user: \nPIN: \npw: ");
        assert!(review.contacts[0].leaving.len() == 3 && review.contacts[0].leaving.iter().all(|l| l.in_1password));
        assert!(s.finds.list()[0].items[0].removing && s.changes().is_empty());

        // It was deleted in 1Password in the meantime.
        let items = std::mem::take(&mut s.state.lock().unwrap().items);
        assert!(s.apply()[0].as_ref().unwrap().contains("isn't in 1Password any more"));
        assert!(s.changes().is_empty() && s.finds.list()[0].items.is_empty() && s.finds.list()[0].changed);
        s.state.lock().unwrap().items = items;
        s.save().unwrap();
        assert_eq!(s.apply(), [None]);
        assert_eq!(s.changes(), ["c1: user: \nPIN: \npw: "]);
        assert!(s.finds.list().is_empty());
    }

    #[test]
    fn an_item_that_holds_something_else_does_not_count() {
        let mut s = Setup::note("PIN: 4821");
        s.state.lock().unwrap().spoil = true;
        assert!(s.save().unwrap_err().contains("doesn't hold the same") && s.save().is_err());
        assert!(s.finds.list()[0].items.is_empty() && s.parts() == [(Kind::Pin, "4821".into(), false)]);
        assert_eq!(s.state.lock().unwrap().items.len(), 1);
    }

    #[test]
    fn saving_again_makes_no_second_item() {
        let mut s = Setup::note("user: nora\npw: Sunny24");
        s.state.lock().unwrap().fail_reading = true;
        assert!(s.save().is_err() && s.save().is_err());
        s.state.lock().unwrap().fail_reading = false;
        s.save().unwrap();
        assert_eq!(s.state.lock().unwrap().items.len(), 1);
        // Nor does it after the app was closed.
        let mut again = Setup::note("user: nora\npw: Sunny24");
        again.op = op(&s.state);
        again.save().unwrap();
        assert_eq!(s.state.lock().unwrap().items.len(), 1);
    }

    #[test]
    fn an_edit_is_saved_with_a_warning_and_only_as_it_was_reviewed() {
        let mut s = Setup::new(vec![card("Nora", vec![field(Place::Note, "", "Tea\npw: Sunny24"), field(Place::Phone, "", "4821")])]);
        let id = s.id();
        s.finds.stage_edit(id, &[(0, "Tea".into()), (1, "4821".into())]).unwrap();
        let review = s.finds.review(false);
        assert_eq!(review.contacts[0].leaving, [Leaving { name: "Password", text: String::new(), in_1password: false }]);
        assert_eq!(review.contacts[0].fields.len(), 1);

        s.finds.stage_edit(id, &[(0, "Coffee".into())]).unwrap();
        let connect = |_: &str| -> Result<Box<dyn ContactChanger>, String> { panic!("Nothing may be changed") };
        assert!(s.finds.apply(review.token, None, |_| Ok(()), connect).unwrap_err().contains("Something changed"));
        let token = s.finds.review(false).token;
        let refused = s.finds.apply(token, None, |_| Err("Not allowed".into()), connect).unwrap();
        assert_eq!(refused[0].error.as_deref(), Some("Not allowed"));
        // Nothing in it is called saved, so 1Password isn't needed.
        let token = s.finds.review(false).token;
        let service = s.service.clone();
        let done = s.finds.apply(token, None, |_| Ok(()), |_| Ok(Box::new(service.clone()))).unwrap();
        assert_eq!((done[0].error.clone(), s.changes()), (None, vec!["c1: Coffee".to_string()]));
        assert!(s.finds.list().is_empty());
    }

    #[test]
    fn unsaved_changes_can_be_undone_and_keep_a_name() {
        let mut s = Setup::note("pw: Sunny24");
        let id = s.id();
        assert_eq!(s.finds.stage_edit(id, &[(0, "x".into()), (1, " ".into())]).unwrap_err(), NO_NAME);
        assert!(s.finds.stage_edit(id, &[(7, "x".into())]).is_err() && !s.finds.list()[0].changed);
        s.finds.stage_edit(id, &[(1, "Nora W.".into())]).unwrap();
        assert!(s.finds.list()[0].changed);
        s.finds.stage_edit(id, &[(1, "Nora".into())]).unwrap();
        assert!(!s.finds.list()[0].changed);
        s.finds.stage_edit(id, &[(0, "x".into())]).unwrap();
        s.finds.discard(Some(id + 100));
        assert!(s.finds.list()[0].changed);
        s.finds.discard(None);
        assert!(s.finds.review(false).contacts.is_empty());
        s.finds.held.get_mut(&id).unwrap().card.fields[0].editable = false;
        assert!(s.finds.stage_edit(id, &[(0, "x".into())]).is_err());
        s.save().unwrap();
        assert!(s.remove(0, true).unwrap_err().contains("by itself") && s.finds.list()[0].items[0].by_hand);
    }

    #[test]
    fn a_removal_finds_its_place_in_text_the_person_changed() {
        let mut s = Setup::note("PIN: 4821");
        s.save().unwrap();
        let id = s.id();
        s.finds.stage_edit(id, &[(0, "My PIN: 4821, or 4821".into())]).unwrap();
        assert!(s.remove(0, true).unwrap_err().contains("Use Edit"));
        s.finds.stage_edit(id, &[(0, "My PIN: 4821".into())]).unwrap();
        s.remove(0, true).unwrap();
        assert_eq!(s.apply(), [None]);
        assert_eq!(s.changes(), ["c1: My PIN: "]);
    }

    #[test]
    fn one_that_fails_does_not_stop_the_others() {
        let named = |id: &str, text: &str| Card { id: id.into(), ..card(id, vec![field(Place::Note, "", text)]) };
        let mut s = Setup::new(vec![named("c1", "PIN: 4821"), named("c2", "PIN: 4822\nssn 123-45-6789"), named("c3", "PIN: 4823")]);
        let ids: Vec<u32> = s.finds.list().iter().map(|l| l.id).collect();
        let part = s.finds.list()[1].parts[1].id;
        s.finds.drop_part(ids[1], part).unwrap();
        for id in &ids {
            s.finds.stage_edit(*id, &[(0, "PIN: \nssn 123-45-6789\npw: Rainy25".into())]).unwrap();
        }
        s.service.cards.lock().unwrap()[0].fields[0].text = "Changed elsewhere".into();
        assert_eq!(s.apply(), [Some(CHANGED_SINCE.into()), None, None]);
        let list = s.finds.list();
        assert_eq!(list.iter().map(|l| (l.id, l.changed)).collect::<Vec<_>>(), [(ids[0], true), (ids[1], false), (ids[2], false)]);
        // What the person said isn't a secret stays off the list, and what is new is on it.
        assert_eq!(list[1].parts.iter().map(|p| p.kind).collect::<Vec<_>>(), [Kind::Password]);
        assert_eq!(list[2].parts.len(), 2);
    }

    #[test]
    fn a_new_check_keeps_what_was_saved_and_picked_and_other_accounts() {
        let mut s = Setup::note("PIN: 4821\npw: Sunny24");
        let id = s.id();
        s.save().unwrap();
        s.finds.replace("b", &[card("Bank PIN", vec![field(Place::Phone, "", "7777")])]);
        let ids = |s: &Setup| s.finds.list().iter().map(|l| (l.id, l.parts.iter().filter(|p| p.item.is_some()).count())).collect::<Vec<_>>();
        let other = s.finds.list()[1].id;
        let nora = |text: &str| card("Nora", vec![field(Place::Note, "", text)]);
        s.finds.replace("a", &[nora("PIN: 4821\npw: Sunny24")]);
        assert_eq!(ids(&s), [(id, 2), (other, 0)]);
        s.finds.replace("a", &[nora("PIN: 4822\nTea, pw: Sunny24")]);
        assert_eq!(s.parts(), [(Kind::Pin, "4822".into(), false), (Kind::Password, "Sunny24".into(), true)]);
        s.finds.drop_part(id, s.finds.list()[0].parts[0].id).unwrap();
        s.pick("Tea").unwrap();
        s.finds.replace("a", &[nora("PIN: 4822\nTea, pw: Sunny24")]);
        assert_eq!(s.parts().iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["4822", "Tea", "Sunny24"]);
        s.finds.hide(id);
        s.finds.forget("b");
        assert!(s.finds.list().is_empty());
    }
}
