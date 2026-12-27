//! Which model reads mail, if any. Keys aren't here: the app keeps those in the
//! system's password store.

use super::client::{is_nearby, server_address};
use crate::accounts::{delete, Store};
use crate::write_private;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

pub(crate) const FILE: &str = "ai.json";
pub const FIREWORKS_PLACE: &str = "api.fireworks.ai";
pub const CLAUDE_PLACE: &str = "api.anthropic.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Service {
    Fireworks,
    Claude,
    /// Any other that speaks the same format as most.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum Choice {
    #[default]
    Off,
    /// A model file that the app runs on this computer.
    File { path: PathBuf },
    /// The person's own server.
    Server { address: String, model: String },
    Remote {
        service: Service,
        /// Only for `Service::Other`.
        #[serde(default)]
        address: String,
        model: String,
    },
}

impl Choice {
    /// Where the mail goes, which is also what a key and the person's consent are
    /// for. None if it stays in the app.
    pub fn place(&self) -> Option<&str> {
        match self {
            Choice::Off | Choice::File { .. } => None,
            Choice::Remote { service: Service::Fireworks, .. } => Some(FIREWORKS_PLACE),
            Choice::Remote { service: Service::Claude, .. } => Some(CLAUDE_PLACE),
            Choice::Server { address, .. } | Choice::Remote { address, .. } => Some(address),
        }
    }

    /// Whether what it reads stays on this computer or in the home network.
    pub fn stays_home(&self) -> bool {
        match self {
            Choice::Off | Choice::File { .. } => true,
            Choice::Server { address, .. } => server_address(address).is_ok_and(|url| is_nearby(&url)),
            Choice::Remote { .. } => false,
        }
    }

    /// The model's own name, without where it runs.
    pub fn model(&self) -> String {
        match self {
            Choice::Server { model, .. } | Choice::Remote { model, .. } => model.clone(),
            Choice::Off | Choice::File { .. } => self.label(),
        }
    }

    /// Names the model in what it wrote, so that another one reads the mail again.
    pub fn label(&self) -> String {
        match self {
            Choice::Off => String::new(),
            Choice::File { path } => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            Choice::Server { address, model } => format!("{model} at {address}"),
            Choice::Remote { service: Service::Other, address, model } => format!("{model} at {address}"),
            Choice::Remote { model, .. } => model.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub choice: Choice,
    /// The places the person agreed to send mail to. See `Choice::place`.
    #[serde(default)]
    pub agreed: BTreeSet<String>,
    /// The places she agreed to send her mail history to, as `history` describes it.
    /// A yes to reading mail doesn't cover that.
    #[serde(default)]
    pub agreed_history: BTreeSet<String>,
    /// The places with a saved key.
    #[serde(default)]
    pub keys: BTreeSet<String>,
    /// Whether a model can look at pictures, once that was tried.
    #[serde(default)]
    pub sight: Option<Sight>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sight {
    /// `Choice::label` of the model.
    pub model: String,
    pub sees: bool,
}

/// The file beside a model file that lets it see, as its makers name them.
pub fn eyes_beside(model: &Path) -> Option<PathBuf> {
    let files = fs::read_dir(model.parent()?).ok()?;
    let mut eyes: Vec<PathBuf> = files.filter_map(|f| Some(f.ok()?.path())).filter(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        name.starts_with("mmproj") && name.ends_with(".gguf") && is_gguf(p)
    }).collect();
    eyes.sort();
    eyes.into_iter().next()
}

impl Settings {
    /// Whether the chosen model can look at pictures. None if that isn't known.
    pub fn sees(&self) -> Option<bool> {
        match &self.choice {
            Choice::Off => None,
            Choice::File { path } => Some(eyes_beside(path).is_some()),
            choice => self.sight.as_ref().filter(|s| s.model == choice.label()).map(|s| s.sees),
        }
    }

    /// Whether the chosen model may be told who writes to her and how often.
    pub fn may_send_history(&self) -> bool {
        self.choice != Choice::Off && (self.choice.stays_home() || self.choice.place().is_some_and(|place| self.agreed_history.contains(place)))
    }

    /// Her yes to that, for the service she was asked about. It counts only if that is
    /// still the chosen one.
    pub fn agree_to_history(&mut self, place: &str) -> Result<(), String> {
        if self.choice.place() != Some(place) {
            return Err("Another AI model was chosen in the meantime. Try again.".into());
        }
        self.agreed_history.insert(place.to_string());
        Ok(())
    }

    /// Takes back everything she agreed to for this place, with its key.
    pub fn forget_place(&mut self, place: &str) {
        self.keys.remove(place);
        self.agreed.remove(place);
        self.agreed_history.remove(place);
    }
}

/// Whether the file calls itself a GGUF model. The engine finds out the rest.
pub fn is_gguf(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && &start == b"GGUF"
}

impl Store {
    pub fn ai_settings(&self) -> Result<Settings, String> {
        match fs::read(self.file(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "The saved AI settings are damaged. Choose them again in Settings.".into()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(format!("Couldn't read the AI settings: {e}")),
        }
    }

    /// Turning it off also deletes everything the model wrote.
    pub fn save_ai_settings(&self, settings: &Settings) -> Result<(), String> {
        let bytes = serde_json::to_vec(settings).map_err(|e| e.to_string())?;
        write_private(&self.file(FILE), &bytes).map_err(|e| format!("Couldn't save the AI settings: {e}"))?;
        if settings.choice == Choice::Off {
            for account in self.list()? {
                delete(&self.readings_file(&account))?;
                delete(&self.folder_choices_file(&account))?;
                delete(&self.theme_choices_file(&account))?;
            }
        }
        Ok(())
    }
}
