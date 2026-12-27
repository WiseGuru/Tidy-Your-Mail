//! Reads the messages that the app lists under Client emails and Review, so that models can be
//! compared on real mail. For the owner of the mail only, and never in this repo.
//!
//!     real_sample <the app's data folder> <account id> <most messages> <file to write>
//!
//! Takes the account's sign-in for reading from standard input: for iCloud, the app-specific password. Prints only counts.
//! The file holds whole messages: keep it private, and delete it afterwards.

use mail_tidy_core::accounts::Store;
use mail_tidy_core::source::Sources;
use mail_tidy_core::{gmail, icloud, jmap, overview, Provider};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::{Read, Write};

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, id, most, file] = args.as_slice() else { return Err("See the top of real_sample.rs for what to give it.".into()) };
    let most: usize = most.parse().map_err(|_| "The most messages has to be a number.")?;
    let store = Store::new(folder.into());
    let account = store.find(id)?;
    let mut secret = String::new();
    std::io::stdin().read_to_string(&mut secret).map_err(|e| e.to_string())?;
    let mut mail: Box<dyn Sources> = match account.provider {
        Provider::Fastmail => Box::new(jmap::Client::connect(&secret)?),
        // Nothing can be created there, so no mail details are written.
        Provider::Gmail => Box::new(gmail::Client::connect(serde_json::from_str(secret.trim()).map_err(|_| "That isn't a Google sign-in.")?, |_| "/dev/null/none".into())?),
        Provider::ICloud => Box::new(icloud::Client::connect(&account.address, &secret)?),
        #[cfg(feature = "phone")]
        Provider::Yahoo | Provider::Other => return Err("The desktop app doesn't connect this service.".into()),
    };
    let all = overview::overview(&store, chrono::Utc::now())?.unwrap_or_default();
    let lists = [("known", all.read_known), ("urgent", all.read_urgent), ("service", all.read_services), ("check", all.read_check), ("rescue", all.spam_rescues)];
    let listed = lists.into_iter().flat_map(|(list, items)| items.into_iter().map(move |i| (i, list)));
    let listed: Vec<_> = listed.filter(|(i, _)| i.account == *id).collect();
    // Evenly from the whole list, not only the newest.
    let step = (listed.len() as f64 / most as f64).max(1.0);
    let picked: Vec<_> = (0..listed.len().min(most)).filter_map(|n| listed.get((n as f64 * step) as usize)).collect();

    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(file).map_err(|e| format!("Couldn't write the file: {e}"))?;
    let mut written = 0;
    for (item, list) in &picked {
        let Some(id) = &item.id else { continue };
        let Some(source) = mail.source(id)? else { continue };
        let headers: Vec<_> = source.headers.iter().map(|h| json!([h.name, h.value])).collect();
        let line = json!({
            "id": format!("{}-{written}", account.id()), "list": list, "name": item.from_name, "from": item.from_email, "subject": item.subject, "received_at": item.received_at,
            "confirmed": item.confirmed, "sender": item.sender, "attachments": source.attachments, "folders": item.destinations.iter().map(|d| &d.path).collect::<Vec<_>>(), "all_headers": headers, "text": source.text,
        });
        writeln!(out, "{line}").map_err(|e| e.to_string())?;
        written += 1;
    }
    Ok(format!("{:?}: {} listed, {written} read.", account.provider, listed.len()))
}

fn main() {
    match run() {
        Ok(done) => println!("{done}"),
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    }
}
