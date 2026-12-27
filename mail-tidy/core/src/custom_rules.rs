//! Rules the person makes for where mail is listed: under "Worth reading", for mail they
//! always want to see, or under Ads. A rule has words to look for, addresses or websites
//! that mail comes from, and topics that its senders write about (see `themes`).
//!
//! A rule changes only where mail is listed. One for "Worth reading" also keeps its mail
//! from being suggested for deletion, and one for Ads never makes mail deletable. Neither
//! makes a possible scam look safe.

use crate::accounts::Store;
use crate::analyze::normalized;
use crate::phishing::{registered, Auth, PERSONAL_PROVIDERS};
use crate::{clean_address, clean_text, Message};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) const FILE: &str = "custom-rules.json";
const WHAT: &str = "custom rules";
const MAX_RULES: usize = 50;
/// Words in one rule, and senders in one rule.
const MAX_ENTRIES: usize = 30;
/// More than there can be: the app's own and hers.
const MAX_THEMES: usize = 40;
const MAX_NAME: usize = 40;
const MAX_WORDS: usize = 60;
/// A single letter would match half of all mail.
const SHORTEST_WORD: usize = 2;

/// Where a rule lists its mail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleList {
    /// "Worth reading".
    #[default]
    Read,
    Ads,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CustomRule {
    pub name: String,
    /// Words or phrases, as `normalized` writes them.
    #[serde(default)]
    pub words: Vec<String>,
    /// Whole addresses, or domains such as `club.example`.
    #[serde(default)]
    pub from: Vec<String>,
    /// Names of themes. One that is gone matches nothing.
    #[serde(default)]
    pub themes: Vec<String>,
    /// Rules saved before there was a choice are all for "Worth reading".
    #[serde(default)]
    pub list: RuleList,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Match {
    /// Anyone can write the words.
    Words,
    /// The address is confirmed, and is the one in the rule.
    Address,
    /// The address is confirmed, and belongs to the website in the rule.
    Website,
    /// The address is confirmed, and its mail is about a theme in the rule.
    Theme,
}

impl CustomRule {
    /// `texts` are where words count, already `normalized`.
    pub(crate) fn matches(&self, m: &Message, texts: &[&str]) -> Option<Match> {
        if m.auth == Auth::Pass {
            let host = m.from_email.rsplit_once('@').map_or("", |(_, host)| host);
            for from in &self.from {
                if *from == m.from_email {
                    return Some(Match::Address);
                }
                if !from.contains('@') && host.strip_suffix(from.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')) {
                    return Some(Match::Website);
                }
            }
        }
        self.words.iter().any(|w| texts.iter().any(|text| text.contains(&format!(" {w} ")))).then_some(Match::Words)
            .or_else(|| m.theme.as_ref().filter(|t| self.themes.contains(&t.name)).map(|_| Match::Theme))
    }

    /// The rule in the form the app saves, or what to tell the person about it.
    pub(crate) fn cleaned(self) -> Result<Self, String> {
        let name = clean_text(&self.name, MAX_NAME).trim().to_string();
        if name.is_empty() {
            return Err("Give the rule a name.".into());
        }
        let (mut words, mut from) = (Vec::new(), Vec::new());
        for typed in self.words.iter().map(|w| clean_text(w, MAX_WORDS)).filter(|w| !w.trim().is_empty()) {
            let word = normalized(&typed).trim().to_string();
            if word.chars().filter(|c| c.is_alphanumeric()).count() < SHORTEST_WORD {
                return Err(format!("\"{}\" is too short to look for. Use a whole word.", typed.trim()));
            }
            if !words.contains(&word) {
                words.push(word);
            }
        }
        for typed in self.from.iter().filter(|f| !f.trim().is_empty()) {
            let sender = clean_sender(typed)?;
            if !from.contains(&sender) {
                from.push(sender);
            }
        }
        let themes: Vec<String> = self.themes.iter().map(|t| clean_text(t, MAX_NAME).trim().to_string()).filter(|t| !t.is_empty()).collect::<BTreeSet<_>>().into_iter().collect();
        if words.is_empty() && from.is_empty() && themes.is_empty() {
            return Err("Add a word to look for, an address or website that the mail comes from, or a topic.".into());
        }
        if words.len() > MAX_ENTRIES || from.len() > MAX_ENTRIES || themes.len() > MAX_THEMES {
            return Err(format!("A rule can have up to {MAX_ENTRIES} words and {MAX_ENTRIES} addresses. Make a second rule for the rest."));
        }
        Ok(CustomRule { name, words, from, themes, list: self.list })
    }

    fn is_called(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.to_lowercase()
    }
}

/// An address, or the domain of a website however it was typed.
pub(crate) fn clean_sender(typed: &str) -> Result<String, String> {
    let shown = clean_text(typed, MAX_WORDS).trim().to_string();
    let wrong = || format!("\"{shown}\" isn't an email address or a website. Type it like name@example.com or example.com.");
    let lower = shown.to_lowercase();
    if lower.split_once('@').is_some_and(|(user, _)| !user.is_empty()) {
        return Some(clean_address(&lower)).filter(|a| !a.is_empty()).ok_or_else(wrong);
    }
    let host = lower.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches('@').trim_start_matches("www.");
    let host = host.split('/').next().unwrap_or("");
    let is_plain = !clean_address(&format!("a@{host}")).is_empty() && !host.starts_with('.') && !host.ends_with('.');
    let owner = registered(host).filter(|_| is_plain && host.contains('.')).ok_or_else(wrong)?;
    if PERSONAL_PROVIDERS.contains(&owner) {
        return Err(format!("Anyone can have an address at {owner}. Type the whole address instead."));
    }
    Ok(host.to_string())
}

/// What is saved. Until the person changes it, that is the rule the app comes with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rules(pub BTreeSet<CustomRule>);

impl Default for Rules {
    fn default() -> Self {
        let words = ["porsche club", "porsche clubs", "porche club"];
        Rules([CustomRule { name: "Porsche Club".into(), words: words.map(String::from).into(), from: vec!["pca.org".into()], ..Default::default() }].into())
    }
}

impl Rules {
    /// Drops whatever isn't in the form the app itself writes.
    pub(crate) fn checked(self) -> Self {
        Rules(self.0.into_iter().filter(|r| r.clone().cleaned().as_ref() == Ok(r)).take(MAX_RULES).collect())
    }
}

impl Store {
    pub fn custom_rules(&self) -> Result<BTreeSet<CustomRule>, String> {
        Ok(self.all_rules()?.0)
    }

    pub(crate) fn all_rules(&self) -> Result<Rules, String> {
        self.saved(FILE, WHAT)
    }

    /// `was` is the name of the rule that this one replaces, if any.
    pub fn save_rule(&self, rule: CustomRule, was: Option<&str>) -> Result<(), String> {
        let rule = rule.cleaned()?;
        let mut refused = None;
        self.change_saved(FILE, WHAT, |Rules(all)| {
            let others: BTreeSet<_> = all.iter().filter(|r| was != Some(r.name.as_str())).cloned().collect();
            if others.iter().any(|r| r.is_called(&rule.name)) {
                refused = Some(format!("You already have a rule called \"{}\". Use another name.", rule.name));
            } else if others.len() >= MAX_RULES {
                refused = Some(format!("You can have up to {MAX_RULES} rules. Remove one first."));
            } else {
                *all = others;
                all.insert(rule);
            }
        })?;
        refused.map_or(Ok(()), Err)
    }

    pub fn remove_rule(&self, name: &str) -> Result<(), String> {
        self.change_saved(FILE, WHAT, |Rules(all)| all.retain(|r| r.name != name))
    }

    /// Adds the rules from another computer. A rule here with the same name counts for
    /// more, unless it is only the one the app comes with.
    pub(crate) fn add_rules(&self, others: Rules) -> Result<(), String> {
        let untouched = !self.file(FILE).exists();
        self.change_saved(FILE, WHAT, |all: &mut Rules| {
            if untouched {
                *all = others;
                return;
            }
            for rule in others.0 {
                if all.0.len() < MAX_RULES && !all.0.iter().any(|r| r.is_called(&rule.name)) {
                    all.0.insert(rule);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;

    fn rule(name: &str, words: &[&str], from: &[&str]) -> CustomRule {
        let all = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
        CustomRule { name: name.into(), words: all(words), from: all(from), ..Default::default() }
    }
    fn names(store: &Store) -> Vec<String> {
        store.custom_rules().unwrap().into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn the_first_rule_can_be_changed_and_stays_gone_once_removed() {
        let store = TempStore::new("rules");
        assert_eq!(names(&store), ["Porsche Club"]);
        assert_eq!(Rules::default().checked(), Rules::default(), "in the app's own form");
        store.save_rule(rule("Garden", &["Seed swap"], &[]), None).unwrap();
        store.save_rule(rule("Car club", &["Autocross"], &["pca.org"]), Some("Porsche Club")).unwrap();
        assert_eq!(names(&store), ["Car club", "Garden"]);
        assert!(store.save_rule(rule("garden", &["Roses"], &[]), None).unwrap_err().contains("already"));
        store.save_rule(rule("garden", &["Roses"], &[]), Some("Garden")).unwrap();
        for name in ["Car club", "garden"] {
            store.remove_rule(name).unwrap();
        }
        assert!(names(&store).is_empty());

        let store = TempStore::new("rules-removed");
        store.remove_rule("Porsche Club").unwrap();
        assert!(names(&store).is_empty());
    }

    #[test]
    fn what_was_typed_is_tidied_or_explained() {
        let typed = rule(" My\nclub ", &["  Autocross!", "autocross", "", "Dr. Lee"], &["https://www.Club.example/news", "@club.example", "Ann@Gmail.com", " "]);
        assert_eq!(typed.cleaned().unwrap(), rule("My club", &["autocross", "dr lee"], &["club.example", "ann@gmail.com"]));
        for (bad, says) in [
            (rule(" ", &["club"], &[]), "name"),
            (rule("x", &[], &[" "]), "Add a word"),
            (rule("x", &["a"], &[]), "too short"),
            (rule("x", &["!!"], &[]), "too short"),
            (rule("x", &[], &["gmail.com"]), "Anyone can have"),
            (rule("x", &[], &["com"]), "isn't an email address"),
            (rule("x", &[], &["co.uk"]), "isn't an email address"),
            (rule("x", &[], &["a b@x.example"]), "isn't an email address"),
            (rule("x", &[], &["x.example OR from:y"]), "isn't an email address"),
        ] {
            let why = bad.clone().cleaned().unwrap_err();
            assert!(why.contains(says), "{bad:?}: {why}");
        }
        let many: Vec<String> = (0..=MAX_ENTRIES).map(|n| format!("word{n}")).collect();
        assert!(CustomRule { words: many, ..rule("x", &[], &[]) }.cleaned().is_err());
    }

    #[test]
    fn a_rule_saved_before_there_was_a_choice_of_list_still_opens() {
        let store = TempStore::new("rules-old");
        store.save_rule(rule("Garden", &["roses"], &[]), None).unwrap();
        std::fs::write(store.file(FILE), r#"[{"name":"Garden","words":["seed swap"],"from":[]}]"#).unwrap();
        assert_eq!(store.custom_rules().unwrap(), [rule("Garden", &["seed swap"], &[])].into());
        let ads = CustomRule { list: RuleList::Ads, ..rule("Coupons", &["coupon"], &[]) };
        store.save_rule(ads.clone(), None).unwrap();
        assert!(store.custom_rules().unwrap().contains(&ads));
        let topic = CustomRule { name: "Politics".into(), themes: vec!["Political".into()], ..Default::default() };
        store.save_rule(topic.clone(), None).unwrap();
        assert!(store.custom_rules().unwrap().contains(&topic), "a topic is enough");
        let all = store.all_rules().unwrap();
        assert_eq!(all.clone().checked(), all, "a setup file keeps the choice");
    }

    #[test]
    fn words_match_whole_and_senders_only_when_confirmed() {
        let club = rule("Club", &["seed swap"], &["club.example", "ann@mail.example"]);
        let from = |email: &str, auth| club.matches(&Message { from_email: email.into(), auth, ..Default::default() }, &[]);
        assert_eq!(from("news@club.example", Auth::Pass), Some(Match::Website));
        assert_eq!(from("news@mail.club.example", Auth::Pass), Some(Match::Website));
        assert_eq!(from("ann@mail.example", Auth::Pass), Some(Match::Address));
        for (email, auth) in [("news@notclub.example", Auth::Pass), ("news@club.example.trick.example", Auth::Pass), ("bob@mail.example", Auth::Pass), ("news@club.example", Auth::Missing), ("", Auth::Pass)] {
            assert_eq!(from(email, auth), None, "{email}");
        }
        let says = |text: &str| club.matches(&Message::default(), &[&normalized(text)]);
        assert_eq!((says("Our Seed-Swap!"), says("Seed swapping")), (Some(Match::Words), None));
    }

    #[test]
    fn rules_from_another_computer_are_added_and_checked() {
        let theirs = Rules([rule("Garden", &["roses"], &[]), rule("Choir", &["choir"], &[])].into());
        let fresh = TempStore::new("rules-fresh");
        fresh.add_rules(theirs.clone()).unwrap();
        assert_eq!(names(&fresh), ["Choir", "Garden"], "the first rule was removed there");
        let used = TempStore::new("rules-used");
        used.save_rule(rule("garden", &["seeds"], &[]), None).unwrap();
        used.add_rules(theirs).unwrap();
        assert_eq!(names(&used), ["Choir", "Porsche Club", "garden"]);

        let hostile = Rules([rule("fine", &["ok"], &[]), rule("a", &["a"], &[]), rule("b", &["Upper"], &[]), rule("c", &[], &["gmail.com"]), rule("d\u{202e}", &["ok"], &[])].into());
        assert_eq!(hostile.checked().0, [rule("fine", &["ok"], &[])].into());
    }
}
