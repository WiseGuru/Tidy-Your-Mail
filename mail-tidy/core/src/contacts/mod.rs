//! Secrets that the person keeps in contacts: finding them, copying them to
//! 1Password and then taking them out of the contact.
//!
//! What is found stays in memory. The window names a find by its number and never
//! gets the secret. `Finds::remove` is the only way to change a contact, and it
//! holds the owner's two conditions: 1Password has the record, which is looked up
//! again each time, and the person said that they saw it there.

pub mod onepassword;
pub mod secrets;
mod vcard;

pub(crate) use vcard::{cut as cut_from_vcard, field as vcard_field, read as read_vcard};

use crate::problem::Problem;
use onepassword::{Op, Record, Saved, Vault};
use secrets::{Card, Find, Shown};
use serde::Serialize;
use std::collections::BTreeMap;

/// The contacts of one account, and what to know about reading them.
#[derive(Default)]
pub struct Cards {
    pub cards: Vec<Card>,
    /// There were more than the app reads.
    pub cut: bool,
}

/// The only change this app can make to a contact.
pub trait ContactChanger {
    /// Takes the secret out of its field, if that is still exactly as it was found.
    fn take_out(&mut self, find: &Find) -> Result<(), Problem>;
}

pub(crate) const CHANGED_SINCE: &str = "This contact has changed since it was checked, so nothing was removed. Check contacts again.";
pub(crate) const NOT_CONFIRMED: &str = "The app couldn't confirm that the secret was removed. Look at the contact, then check contacts again.";

struct Held {
    account: String,
    find: Find,
    saved: Option<Saved>,
    /// 1Password gave back exactly what the contact holds.
    verified: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: u32,
    /// The account's id.
    pub account: String,
    #[serde(flatten)]
    pub shown: Shown,
    /// Where it is in 1Password, once that was checked.
    pub saved: Option<SavedIn>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SavedIn {
    pub title: String,
    pub vault: String,
}

/// What the last check of contacts found, until the app closes.
#[derive(Default)]
pub struct Finds {
    next: u32,
    held: BTreeMap<u32, Held>,
}

const DIFFERENT: &str = "The item in 1Password doesn't hold the same as the contact, so the contact stays as it is. Look at the item in 1Password. If you delete it, you can save it again.";
const NOT_LISTED: &str = "That isn't in the list any more. Check contacts again.";

impl Finds {
    /// Replaces what was found in this account. What is in 1Password already stays so.
    pub fn replace(&mut self, account: &str, cards: &[Card]) {
        let before = std::mem::take(&mut self.held);
        let (mut old, others): (Vec<_>, Vec<_>) = before.into_iter().partition(|(_, held)| held.account == account);
        self.held = others.into_iter().collect();
        for find in cards.iter().flat_map(secrets::find) {
            let same = old.iter().position(|(_, held)| held.find.is(&find));
            let (id, held) = same.map(|at| old.swap_remove(at)).unwrap_or_else(|| {
                self.next += 1;
                (self.next, Held { account: account.into(), find, saved: None, verified: false })
            });
            self.held.insert(id, held);
        }
    }

    pub fn forget(&mut self, account: &str) {
        self.held.retain(|_, held| held.account != account);
    }

    /// The person says that it isn't a secret.
    pub fn hide(&mut self, id: u32) {
        self.held.remove(&id);
    }

    pub fn list(&self) -> Vec<Listed> {
        let saved = |held: &Held| held.saved.as_ref().filter(|_| held.verified).map(|s| SavedIn { title: held.find.title(), vault: s.vault_name().into() });
        self.held.iter().map(|(id, held)| Listed { id: *id, account: held.account.clone(), shown: held.find.shown(), saved: saved(held) }).collect()
    }

    /// The account a find is in.
    pub fn account_of(&self, id: u32) -> Result<&str, String> {
        self.held.get(&id).map(|held| held.account.as_str()).ok_or_else(|| NOT_LISTED.into())
    }

    /// Copies it to 1Password, reads it back and compares.
    pub fn save(&mut self, id: u32, op: &Op, vault: &Vault) -> Result<(), String> {
        let held = self.held.get_mut(&id).ok_or(NOT_LISTED)?;
        held.verified = false;
        // An earlier try may have saved it and then failed to check it.
        if let Some(saved) = &held.saved {
            match op.compare(saved, held.find.value())? {
                Record::Same => {
                    held.verified = true;
                    return Ok(());
                }
                // Saving again would only add another one like it.
                Record::Different => return Err(DIFFERENT.into()),
                Record::Gone => held.saved = None,
            }
        }
        let saved = match op.look_for(vault, &held.find)? {
            Some(saved) => saved,
            None => op.create(vault, &held.find)?,
        };
        let saved = held.saved.insert(saved);
        match op.compare(saved, held.find.value())? {
            Record::Same => held.verified = true,
            Record::Different => return Err(DIFFERENT.into()),
            Record::Gone => return Err("1Password doesn't have the new item. The contact stays as it is. Try again.".into()),
        }
        Ok(())
    }

    /// Takes it out of the contact. `confirmed` is the person's word that they saw
    /// it in 1Password. `changer` is only asked for once everything else is settled.
    pub fn remove(&mut self, id: u32, confirmed: bool, op: &Op, changer: impl FnOnce() -> Result<Box<dyn ContactChanger>, String>) -> Result<(), String> {
        let held = self.held.get_mut(&id).ok_or(NOT_LISTED)?;
        let saved = held.saved.as_ref().filter(|_| held.verified).ok_or("Save it to 1Password first.")?;
        if !confirmed {
            return Err("Look at the item in 1Password first, then tick the box.".into());
        }
        if !held.find.shown().removable {
            return Err("The app can't take this out by itself. Remove it in your contacts.".into());
        }
        let record = op.compare(saved, held.find.value())?;
        if record != Record::Same {
            held.verified = false;
            return Err(if record == Record::Gone { "The item isn't in 1Password any more. The contact stays as it is. Save it again first." } else { DIFFERENT }.into());
        }
        changer()?.take_out(&held.find)?;
        let Some(gone) = self.held.remove(&id) else { return Ok(()) };
        for held in self.held.values_mut().filter(|held| held.account == gone.account) {
            held.find.after(&gone.find);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use onepassword::tests::{op, vault, State};
    use secrets::tests::{card, field};
    use secrets::Place;
    use std::sync::{Arc, Mutex};

    pub(crate) fn find_in(card: &Card) -> Find {
        secrets::find(card).remove(0)
    }

    struct Changer(Arc<Mutex<Vec<String>>>);
    impl ContactChanger for Changer {
        fn take_out(&mut self, find: &Find) -> Result<(), Problem> {
            self.0.lock().unwrap().push(find.rest().unwrap_or_default());
            Ok(())
        }
    }

    fn found() -> Finds {
        let mut finds = Finds::default();
        finds.replace("a", &[card("Nora", vec![field(Place::Note, "", "PIN: 4821\npw: Sunny24")])]);
        finds
    }

    #[test]
    fn nothing_is_removed_until_it_is_saved_checked_and_confirmed() {
        let mut finds = found();
        let state = State::shared();
        let op = op(&state);
        let changes: Arc<Mutex<Vec<String>>> = Default::default();
        let changer = || Ok(Box::new(Changer(changes.clone())) as Box<dyn ContactChanger>);

        assert!(finds.remove(1, true, &op, changer).unwrap_err().contains("Save it to 1Password first"));
        finds.save(1, &op, &vault()).unwrap();
        assert_eq!(finds.list()[0].saved, Some(SavedIn { title: "PIN from Nora".into(), vault: "Private".into() }));
        assert!(finds.list()[1].saved.is_none());
        assert!(finds.remove(1, false, &op, changer).unwrap_err().contains("tick the box"));
        assert!(changes.lock().unwrap().is_empty());

        // It was deleted in 1Password in the meantime.
        let items = std::mem::take(&mut state.lock().unwrap().items);
        assert!(finds.remove(1, true, &op, changer).unwrap_err().contains("isn't in 1Password any more"));
        assert!(finds.list()[0].saved.is_none() && changes.lock().unwrap().is_empty());
        state.lock().unwrap().items = items;
        assert!(finds.remove(1, true, &op, changer).is_err());

        finds.save(1, &op, &vault()).unwrap();
        assert!(finds.remove(1, true, &op, || Err("Not allowed".into())).is_err());
        finds.remove(1, true, &op, changer).unwrap();
        assert_eq!(*changes.lock().unwrap(), ["PIN: \npw: Sunny24"]);
        // The other one in the same note is still found where it is now.
        finds.save(2, &op, &vault()).unwrap();
        finds.remove(2, true, &op, changer).unwrap();
        assert_eq!(changes.lock().unwrap()[1], "PIN: \npw: ");
        assert!(finds.list().is_empty() && finds.remove(1, true, &op, changer).is_err());
    }

    #[test]
    fn saving_again_makes_no_second_item() {
        let mut finds = found();
        let state = State::shared();
        let op = op(&state);
        state.lock().unwrap().fail_reading = true;
        assert!(finds.save(1, &op, &vault()).is_err());
        assert!(finds.list()[0].saved.is_none());
        assert!(finds.save(1, &op, &vault()).is_err());
        state.lock().unwrap().fail_reading = false;
        finds.save(1, &op, &vault()).unwrap();
        assert_eq!(state.lock().unwrap().items.len(), 1);
        // Nor does it after the app was closed.
        let mut finds = found();
        finds.save(1, &op, &vault()).unwrap();
        assert_eq!(state.lock().unwrap().items.len(), 1);
    }

    #[test]
    fn something_else_in_1password_does_not_count() {
        let mut finds = found();
        let state = State::shared();
        state.lock().unwrap().spoil = true;
        assert!(finds.save(1, &op(&state), &vault()).unwrap_err().contains("doesn't hold the same"));
        assert!(finds.list()[0].saved.is_none());
        assert!(finds.save(1, &op(&state), &vault()).is_err());
        assert_eq!(state.lock().unwrap().items.len(), 1);
    }

    #[test]
    fn a_new_check_keeps_what_was_saved_and_other_accounts() {
        let mut finds = found();
        let state = State::shared();
        finds.save(1, &op(&state), &vault()).unwrap();
        finds.replace("b", &[card("Bank PIN", vec![field(Place::Phone, "", "7777")])]);
        finds.replace("a", &[card("Nora", vec![field(Place::Note, "", "PIN: 4821\npw: Sunny24")])]);
        let ids = |finds: &Finds| finds.list().iter().map(|l| (l.id, l.saved.is_some())).collect::<Vec<_>>();
        assert_eq!(ids(&finds), [(1, true), (2, false), (3, false)]);
        finds.replace("a", &[card("Nora", vec![field(Place::Note, "", "PIN: 4822")])]);
        assert_eq!(ids(&finds), [(3, false), (4, false)]);
        finds.hide(4);
        finds.forget("b");
        assert!(finds.list().is_empty());
    }
}
