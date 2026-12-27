//! What the model wrote about each message, kept in a private file for each
//! account, with the headers it read. The text of the mail is never kept.

use super::question::{Category, Caution, Importance, Reading, INSTRUCTS_AI, PROMPT_VERSION};
use crate::accounts::{Account, Store};
use crate::filing::Destination;
use crate::links::Address;
use crate::source::Header;
use crate::write_private;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    /// None if the model couldn't read this message, so that it isn't tried at every check.
    pub reading: Option<Reading>,
    pub headers: Vec<Header>,
    /// The site the model thinks is worth a scan, if URLScan has none yet.
    #[serde(default)]
    pub check_next: Option<String>,
    /// The link to that site, without its personal parts, if it may be scanned without asking.
    #[serde(default)]
    pub next_link: Option<Address>,
    /// It knew that a site the message links to is malicious.
    #[serde(default)]
    pub knew_malicious: bool,
    /// What it was told that the person said. If that changes, it reads the message again.
    #[serde(default)]
    pub owner_said: Option<String>,
    /// `Choice::label` of the model.
    pub model: String,
    pub(super) prompt: u32,
}

impl Read {
    pub fn new(reading: Option<Reading>, headers: Vec<Header>, model: &str) -> Self {
        Read { reading, headers, check_next: None, next_link: None, knew_malicious: false, owner_said: None, model: model.into(), prompt: PROMPT_VERSION }
    }
    /// For the phone, which has no folders to suggest and checks no sites.
    pub fn note(&self) -> Option<Note> {
        self.reading.as_ref().map(|r| Note::new(r, &[], self.knew_malicious))
    }
    pub(crate) fn is_current(&self, model: &str) -> bool {
        self.model == model && self.prompt == PROMPT_VERSION
    }
}

/// What the window shows of it. All but the cautions is left out if the message
/// tried to instruct the model, because models can spot that and still obey.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Note {
    pub summary: Option<String>,
    pub category: Option<Category>,
    /// Also left out if the message links to a malicious site: it mustn't come first.
    pub importance: Option<Importance>,
    pub topic: Option<String>,
    pub cautions: Vec<&'static str>,
}

impl Note {
    /// A topic counts only if the message can still be filed there.
    pub(crate) fn new(reading: &Reading, destinations: &[Destination], malicious: bool) -> Self {
        let cautions = reading.caution.map(Caution::reason).into_iter().chain(reading.instructs_ai.then_some(INSTRUCTS_AI)).collect();
        if reading.instructs_ai {
            return Note { cautions, ..Default::default() };
        }
        Note {
            summary: reading.summary.clone(),
            category: Some(reading.category),
            importance: (!malicious).then_some(reading.importance),
            topic: reading.topic.clone().filter(|t| !malicious && destinations.iter().any(|d| d.topic == *t)),
            cautions,
        }
    }
}

/// By message id.
pub type Readings = HashMap<String, Read>;

impl Store {
    pub(crate) fn readings_file(&self, account: &Account) -> PathBuf {
        self.file(&format!("ai-{}.json", account.id()))
    }

    /// A damaged file counts as empty: the mail is only read again.
    pub fn readings(&self, account: &Account) -> Readings {
        fs::read(self.readings_file(account)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Keeps only what belongs to messages that are still listed.
    pub(crate) fn save_readings(&self, account: &Account, all: &mut Readings, listed: &HashSet<String>) -> Result<(), String> {
        all.retain(|id, _| listed.contains(id));
        let bytes = serde_json::to_vec(all).map_err(|e| e.to_string())?;
        write_private(&self.readings_file(account), &bytes).map_err(|e| format!("Couldn't save what the AI wrote: {e}"))
    }
}
