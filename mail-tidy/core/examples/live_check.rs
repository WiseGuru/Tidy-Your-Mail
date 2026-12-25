//! Tries the mail code against a real account, without the app window.
//!
//!     live_check fastmail               reads the token from standard input
//!     live_check gmail <client.json>    prints a Google sign-in link to open
//!
//! Prints counts only, never senders, subjects or addresses, so the output is
//! safe to share. Saves nothing: no sign-in and no mail details.
use mail_tidy_core::{analyze::analyze, bad_sites, gmail, google, jmap, phishing::Auth, Mailbox, People, ReadItem};
use std::collections::BTreeMap;
use std::io::Read;
use std::time::Instant;

/// The newest messages to read. Trash, contacts and who was written to are read as well.
const LIMIT: usize = 100;

/// Nothing can be created below /dev/null, so the Gmail cache is never written
/// and an interrupted check leaves no mail details behind.
const NO_CACHE: &str = "/dev/null/gmail-cache.json";

const USAGE: &str = "Usage: live_check fastmail   (token on standard input)\n       live_check gmail <client.json>";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let started = Instant::now();
    let scanned = match args[..] {
        ["fastmail"] => check_fastmail(),
        ["gmail", client_file] => check_gmail(client_file),
        _ => Err(USAGE.into()),
    };
    eprintln!();
    match scanned {
        Ok(mut mailbox) => {
            bad_sites::Lists::download().compare(&mut mailbox);
            print_counts(&mailbox);
            println!("Finished in {} seconds.", started.elapsed().as_secs());
        }
        Err(why) => {
            eprintln!("{}", printable(&why));
            std::process::exit(1);
        }
    }
}

fn check_fastmail() -> Result<Mailbox, String> {
    let mut token = String::new();
    std::io::stdin().read_to_string(&mut token).map_err(|e| format!("Couldn't read the token: {e}"))?;
    let client = jmap::Client::connect(&token)?;
    println!("Fastmail says the token is read-only: {:?}", client.read_only);
    client.scan(LIMIT, &People::default(), show_progress)
}

fn check_gmail(client_file: &str) -> Result<Mailbox, String> {
    let client_file = std::fs::read_to_string(client_file).map_err(|e| format!("Couldn't read the client file: {e}"))?;
    let credentials = google::sign_in(&client_file, |url| println!("Open this link to sign in:\n\n{url}\n"), || false)?;
    gmail::Client::connect(credentials, |_| NO_CACHE.into())?.scan(LIMIT, &People::default(), show_progress)
}

fn show_progress(label: &str, done: usize, of: usize) {
    eprint!("\r\x1b[K{label} ({done} of {of})");
}

/// Error text can quote the server, so it can't be allowed to control the terminal.
fn printable(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// Each id or address in a web address, replaced by its length.
fn without_ids(address: &str) -> String {
    const FIXED: &[&str] = &["https", "app", "fastmail", "com", "mail", "Inbox", "u", "google", "authuser", "all", "spam"];
    let mut out = String::new();
    let mut rest = address;
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_%+".contains(c))).unwrap_or(rest.len());
        let (word, after) = if end == 0 { rest.split_at(first.len_utf8()) } else { rest.split_at(end) };
        if end == 0 || FIXED.contains(&word) {
            out.push_str(word);
        } else {
            out.push_str(&format!("[{} characters]", word.len()));
        }
        rest = after;
    }
    out
}

/// How often each reason was given in a list, most frequent first. The reasons
/// are the app's own sentences, so they say nothing about the mail.
fn print_reasons(list: &str, items: &[ReadItem]) {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for reason in items.iter().flat_map(|i| &i.reasons) {
        *counts.entry(reason).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("Reasons in \"{list}\", for {} listed:", items.len());
    for (reason, n) in counts {
        println!("  {n:>4}  {reason}");
    }
}

fn print_counts(mailbox: &Mailbox) {
    let count = |f: fn(&&mail_tidy_core::Message) -> bool| mailbox.messages.iter().filter(f).count();
    println!("Kept messages read:   {} of {}", count(|m| !m.trashed && !m.spam), mailbox.total);
    println!("Trash messages read:  {}", count(|m| m.trashed));
    println!("Spam messages read:   {}", count(|m| m.spam));
    println!("Unread, pinned, filed: {}, {}, {}", count(|m| m.unread), count(|m| m.pinned), count(|m| m.filed));
    println!("Mailing list mail:    {}", count(|m| m.bulk));
    println!("Without a sender:     {}", count(|m| m.from_email.is_empty()));
    println!("Contacts, written to: {}, {}", mailbox.people.contacts.len(), mailbox.people.written_to.len());

    // Untrusted: a check was recorded, but not under the name this app expects for the service.
    let auth = |wanted| mailbox.messages.iter().filter(|m| m.auth == wanted).count();
    println!(
        "Sender checks:        {} passed, {} failed, {} unclear, {} untrusted, {} missing",
        auth(Auth::Pass), auth(Auth::Fail), auth(Auth::Unclear), auth(Auth::Untrusted), auth(Auth::Missing)
    );

    let report = analyze(mailbox, chrono::Utc::now(), false);
    let contacts = report.read_known.iter().filter(|i| i.contact).count();
    println!("Contacts, others:     {}, {}", contacts, report.read_known.len() - contacts);
    println!("Act soon, services:   {}, {}", report.read_urgent.len(), report.read_services.len());
    println!("Not sure:             {}", report.read_check.len());
    println!("Possible scams:       {} listed, {} texts read", report.read_suspicious.len(), count(|m| m.body.is_some()));
    println!("Real mail in Spam:    {}", report.spam_rescues.len());
    println!("Looks like spam:      {}", report.likely_spam.len());
    let address = [&report.read_known, &report.read_urgent, &report.read_services, &report.read_check, &report.spam_rescues].into_iter().flatten().find_map(|i| i.web_address.as_deref());
    println!("Web address shape:    {}", address.map_or("nothing listed to open".into(), without_ids));
    println!("Could go, rules:      {}, {}", report.delete_groups.len(), report.rules.len());
    print_reasons("Act soon", &report.read_urgent);
    print_reasons("Services you use", &report.read_services);
    print_reasons("Not sure", &report.read_check);
    print_reasons("Possible scams", &report.read_suspicious);
    print_reasons("Looks like spam", &report.likely_spam);
    for notice in &report.notices {
        println!("Notice: {}", printable(notice));
    }
}
