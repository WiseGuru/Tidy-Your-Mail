//! Senders the person marked as known, kept in a private file on this computer.
//!
//! A damaged file is reported and never replaced, so marks aren't lost silently.

use crate::write_private;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::Path;

pub fn load(path: &Path) -> Result<BTreeSet<String>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(format!("Couldn't read the senders you marked as known: {e}")),
    };
    serde_json::from_slice(&bytes)
        .map_err(|_| "The saved list of senders you marked as known is damaged. To start a new one, disconnect, then connect again.".into())
}

pub fn mark(path: &Path, email: &str) -> Result<(), String> {
    let mut marked = load(path)?;
    marked.insert(email.to_string());
    save(path, &marked)
}

pub fn unmark(path: &Path, email: &str) -> Result<(), String> {
    let mut marked = load(path)?;
    marked.remove(email);
    save(path, &marked)
}

fn save(path: &Path, marked: &BTreeSet<String>) -> Result<(), String> {
    let bytes = serde_json::to_vec(marked).map_err(|e| e.to_string())?;
    write_private(path, &bytes).map_err(|e| format!("Couldn't save the senders you marked as known: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of its own for each test, removed even when the test fails.
    struct TempFile(std::path::PathBuf);
    impl TempFile {
        fn new(name: &str) -> Self {
            TempFile(std::env::temp_dir().join(format!("mail-tidy-{name}-{}.json", std::process::id())))
        }
    }
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn marks_are_saved_and_removed() {
        let file = TempFile::new("marks");
        assert!(load(&file.0).unwrap().is_empty(), "no file yet");
        mark(&file.0, "a@shop.example").unwrap();
        mark(&file.0, "b@shop.example").unwrap();
        assert_eq!(load(&file.0).unwrap(), BTreeSet::from(["a@shop.example".into(), "b@shop.example".into()]));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file.0).unwrap().permissions()) & 0o777, 0o600);
        unmark(&file.0, "a@shop.example").unwrap();
        assert_eq!(load(&file.0).unwrap(), BTreeSet::from(["b@shop.example".into()]));
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let file = TempFile::new("damaged");
        std::fs::write(&file.0, "[\"a@shop.example\"").unwrap();
        assert!(load(&file.0).unwrap_err().contains("damaged"));
        assert!(mark(&file.0, "b@shop.example").is_err() && unmark(&file.0, "a@shop.example").is_err());
        assert_eq!(std::fs::read_to_string(&file.0).unwrap(), "[\"a@shop.example\"");
    }
}
