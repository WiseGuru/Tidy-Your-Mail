//! Finds out how well the chosen AI model picks folders, from mail that is already in one.
//!
//!     folder_check <app data folder> [<engine program>]
//!
//! Goes by the saved results of the last check and by the AI model chosen in the app. A
//! remote service needs the same yes as in the app, and its key on standard input. The
//! second argument is only for a model file.
//!
//! Prints only how often both agree, so the output is safe to share. Saves nothing.
use chrono::Utc;
use mail_tidy_core::accounts::Store;
use mail_tidy_core::ai::history::{check_consent, FolderHistory};
use mail_tidy_core::ai::run::{Agreement, Model, Watch};
use mail_tidy_core::ai::settings::Choice;
use std::io::Read;
use std::path::PathBuf;

const USAGE: &str = "Usage: folder_check <app data folder> [<engine program>]";

fn main() {
    if let Err(why) = check() {
        eprintln!("{}", why.chars().filter(|c| !c.is_control()).collect::<String>());
        std::process::exit(1);
    }
}

fn check() -> Result<(), String> {
    let mut args = std::env::args().skip(1).map(PathBuf::from);
    let (folder, program) = (args.next().ok_or(USAGE)?, args.next().unwrap_or_default());
    // Otherwise a mistyped folder would look like one without accounts.
    if !folder.is_dir() {
        return Err("There is no such folder.".into());
    }
    let store = Store::new(folder);
    let settings = store.ai_settings()?;
    check_consent(&settings)?;
    let key = if matches!(settings.choice, Choice::Remote { .. }) { Some(key_from_input()?) } else { None };
    let model = Model::open(&settings.choice, key.as_deref(), &program, &|| false)?;
    let watch = Watch { progress: &|done, of| eprintln!("{done} of {of} senders"), cancelled: &|| false };
    let mut all = Agreement::default();
    for account in store.list()? {
        let (history, known) = FolderHistory::with_known_folders(&store, &account, Utc::now())?;
        let found = model.check_folders(&history, &known, &watch)?;
        all.same += found.same;
        all.different += found.different;
        all.none += found.none;
        all.unusable += found.unusable;
    }
    println!("Same folder:      {}", all.same);
    println!("Different folder: {}", all.different);
    println!("No folder chosen: {}", all.none);
    println!("No usable answer: {}", all.unusable);
    Ok(())
}

fn key_from_input() -> Result<String, String> {
    let mut key = String::new();
    std::io::stdin().read_to_string(&mut key).map_err(|e| format!("Couldn't read the key: {e}"))?;
    Some(key.trim().to_string()).filter(|k| !k.is_empty()).ok_or_else(|| "Give the service's key on standard input.".into())
}
