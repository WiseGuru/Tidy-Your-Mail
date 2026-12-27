//! A change to one contact: new text for fields it already has. There is no way to
//! describe adding a field, or adding or deleting a contact.

use super::secrets::{Card, Field, Place};
use super::CHANGED_SINCE;
use crate::problem::Problem;

/// One contact and what to change in it. Like `Card`, it can't be printed.
pub struct Edit {
    pub(crate) card: String,
    pub(crate) changes: Vec<Change>,
}

pub struct Change {
    pub(crate) place: Place,
    pub(crate) key: String,
    /// What the field has to hold still.
    pub(crate) old: String,
    /// None if the field goes.
    pub(crate) new: Option<String>,
}

impl Edit {
    /// What the contact will hold, if `card` is still as it was found.
    pub(crate) fn expected(&self, card: &Card) -> Result<Vec<Field>, Problem> {
        let mut fields: Vec<Option<Field>> = card.fields.iter().cloned().map(Some).collect();
        for change in &self.changes {
            let is_it = |f: &&mut Option<Field>| f.as_ref().is_some_and(|f| f.place == change.place && f.key == change.key && f.text == change.old);
            let field = fields.iter_mut().find(is_it).ok_or(CHANGED_SINCE)?;
            if !field.as_ref().is_some_and(|f| f.editable) {
                return Err("The app can't change this part of a contact.".into());
            }
            match &change.new {
                Some(new) => field.iter_mut().for_each(|f| f.text.clone_from(new)),
                None => *field = None,
            }
        }
        Ok(fields.into_iter().flatten().collect())
    }
}

/// Whether the contact holds this. Keys can count the fields, so they may differ.
/// So may blanks around a text and the form of line endings, which services tidy up.
pub(crate) fn holds(card: &Card, expected: &[Field]) -> bool {
    let tidy = |text: &str| text.trim().replace("\r\n", "\n");
    card.fields.len() == expected.len() && card.fields.iter().zip(expected).all(|(a, b)| a.place == b.place && a.label == b.label && tidy(&a.text) == tidy(&b.text))
}

/// More than a contact needs, and little enough for every service.
const MAX_TEXT: usize = 100_000;

/// What the person typed, in the form that the field has. The window turns every
/// line ending into `\n`. None if the field stays as it is.
pub(super) fn typed(field: &Field, text: &str) -> Result<Option<String>, String> {
    let plain = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text = plain(text);
    if text == plain(&field.text) {
        return Ok(None);
    }
    if text.len() > MAX_TEXT.max(field.text.len()) {
        return Err("That text is too long for a contact.".into());
    }
    let has_lines = field.place == Place::Note || field.text.contains(['\n', '\r']);
    if text.contains('\n') && !has_lines {
        return Err("Only a note can have more than one line.".into());
    }
    if text.chars().any(|c| c.is_control() && c != '\n' && !field.text.contains(c)) {
        return Err("That text has a character that contacts can't hold.".into());
    }
    if field.text.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::super::secrets::tests::{card, field};
    use super::*;

    #[test]
    fn typed_text_takes_the_form_of_the_field() {
        let typed = |place, old: &str, new: &str| super::typed(&field(place, "", old), new);
        assert_eq!(typed(Place::Note, "a\r\nb", "a\nb"), Ok(None));
        assert_eq!(typed(Place::Note, "a\r\nb", "a\nc"), Ok(Some("a\r\nc".into())));
        assert_eq!(typed(Place::Note, "a", "a\nc"), Ok(Some("a\nc".into())));
        assert_eq!(typed(Place::Phone, "1", ""), Ok(Some(String::new())));
        assert!(typed(Place::Phone, "1", "1\nNOTE:x").is_err() && typed(Place::Name, "1", "1\r2").is_err());
        assert!(typed(Place::Note, "a", "a\u{0}").is_err() && typed(Place::Note, "a", &"x".repeat(MAX_TEXT + 1)).is_err());
        // What is there already may stay.
        assert_eq!(typed(Place::Note, "a\u{b}b", "a\u{b}"), Ok(Some("a\u{b}".into())));
    }

    #[test]
    fn a_change_fits_only_what_was_found() {
        let mut card = card("Nora", vec![field(Place::Note, "", "Tea"), field(Place::Phone, "home", "1")]);
        let change = |place, old: &str, new: Option<&str>| Change { place, key: "k".into(), old: old.into(), new: new.map(str::to_string) };
        let edit = |changes| Edit { card: "c1".into(), changes };
        let both = edit(vec![change(Place::Note, "Tea", None), change(Place::Phone, "1", Some("2"))]);
        let expected = both.expected(&card).ok().unwrap();
        assert_eq!(expected.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["2", "Nora"]);
        assert!(!holds(&card, &expected));
        let mut now = Card { fields: expected.clone(), ..card.clone() };
        now.fields[0].text = " 2\r\n".into();
        assert!(holds(&now, &expected));
        now.fields[0].text = "2 1".into();
        assert!(!holds(&now, &expected));
        assert_eq!(edit(vec![change(Place::Note, "Coffee", None)]).expected(&card).err().unwrap().text, CHANGED_SINCE);
        card.fields[0].editable = false;
        assert!(both.expected(&card).err().unwrap().text.contains("can't change"));
    }
}
