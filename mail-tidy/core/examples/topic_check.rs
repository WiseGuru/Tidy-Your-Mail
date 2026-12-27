//! Finds out how much list mail has a topic, and how often an AI model agrees with the
//! app's own lists.
//!
//!     topic_check <app data folder> [--ai [<engine program>]]
//!
//! Goes by the saved results of the last check. With `--ai` it asks the model chosen in the
//! app, which needs the same yes as in the app and, for a remote service, its key on
//! standard input. The last argument is only for a model file.
//!
//! Prints only counts, so the output is safe to share. Saves nothing.
use chrono::Utc;
use mail_tidy_core::accounts::Store;
use mail_tidy_core::ai::history::{check_consent, SenderHistory};
use mail_tidy_core::ai::run::{Agreement, Model, Watch};
use mail_tidy_core::ai::settings::Choice;
use mail_tidy_core::themes::share;
use std::io::Read;
use std::path::{Path, PathBuf};

const USAGE: &str = "Usage: topic_check <app data folder> [--ai [<engine program>]]";

fn main() {
    if let Err(why) = check() {
        eprintln!("{}", why.chars().filter(|c| !c.is_control()).collect::<String>());
        std::process::exit(1);
    }
}

fn check() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or(USAGE)?);
    // Otherwise a mistyped folder would look like one without accounts.
    if !folder.is_dir() {
        return Err("There is no such folder.".into());
    }
    let store = Store::new(folder);
    let found = share(&store, Utc::now())?;
    println!("Senders of list mail: {}", found.senders);
    println!("With a topic:         {}", found.sorted);
    println!("With one from AI:     {}", found.by_ai);
    println!("Without a topic:      {}", found.senders - found.sorted - found.by_ai);
    match args.next().as_deref() {
        None => Ok(()),
        Some("--ai") => compare(&store, &PathBuf::from(args.next().unwrap_or_default())),
        Some(_) => Err(USAGE.into()),
    }
}

/// Asks the model about senders that the app's own lists sorted.
fn compare(store: &Store, program: &Path) -> Result<(), String> {
    let settings = store.ai_settings()?;
    check_consent(&settings)?;
    let key = if matches!(settings.choice, Choice::Remote { .. }) { Some(key_from_input()?) } else { None };
    let model = Model::open(&settings.choice, key.as_deref(), program, &|| false)?;
    let watch = Watch { progress: &|done, of| eprintln!("{done} of {of} senders"), cancelled: &|| false };
    let mut all = Agreement::default();
    for account in store.list()? {
        let (history, known) = SenderHistory::with_known_themes(store, &account, Utc::now())?;
        let found = model.check_themes(&history, &known, &watch)?;
        all.same += found.same;
        all.different += found.different;
        all.none += found.none;
        all.unusable += found.unusable;
    }
    println!("AI chose the same:    {}", all.same);
    println!("AI chose another:     {}", all.different);
    println!("AI chose none:        {}", all.none);
    println!("No usable answer:     {}", all.unusable);
    Ok(())
}

fn key_from_input() -> Result<String, String> {
    let mut key = String::new();
    std::io::stdin().read_to_string(&mut key).map_err(|e| format!("Couldn't read the key: {e}"))?;
    Some(key.trim().to_string()).filter(|k| !k.is_empty()).ok_or_else(|| "Give the service's key on standard input.".into())
}
