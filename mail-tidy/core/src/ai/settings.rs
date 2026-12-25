//! Which model reads mail, if any. Keys aren't here: the app keeps those in the
//! system's password store.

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
    /// The places with a saved key.
    #[serde(default)]
    pub keys: BTreeSet<String>,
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
            }
        }
        Ok(())
    }
}
