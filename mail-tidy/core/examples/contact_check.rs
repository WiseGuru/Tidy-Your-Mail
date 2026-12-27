//! Looks for secrets in a real account's contacts, without the app window.
//!
//!     contact_check fastmail           reads the token from standard input
//!     contact_check icloud <address>   reads the app-specific password from standard input
//!     contact_check gmail <client.json>    prints a Google sign-in link to open
//!
//! Prints only how many of each kind were found in which part of a contact, so the
//! output is safe to share. Changes and saves nothing, and doesn't use 1Password.
use mail_tidy_core::contacts::{secrets, Cards};
use mail_tidy_core::{gmail, google, icloud, jmap};
use std::collections::BTreeMap;
use std::io::Read;

const USAGE: &str = "Usage: contact_check fastmail | icloud <address> | gmail <client.json>";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match read(&args) {
        Ok(read) => print_counts(&read),
        Err(why) => {
            eprintln!("{}", why.chars().filter(|c| !c.is_control()).collect::<String>());
            std::process::exit(1);
        }
    }
}

fn read(args: &[&str]) -> Result<Cards, String> {
    Ok(match args {
        ["fastmail"] => jmap::Client::connect(&secret_from_input()?)?.contact_cards()?,
        ["icloud", address] => icloud::contact_cards(address, secret_from_input()?.trim())?,
        ["gmail", file] => {
            let file = std::fs::read_to_string(file).map_err(|e| format!("Couldn't read the client file: {e}"))?;
            let credentials = google::sign_in(&file, |url| println!("Open this link to sign in:\n\n{url}\n"), || false)?;
            // Nothing can be created below /dev/null, so no cache is written.
            gmail::Client::connect(credentials, |_| "/dev/null/gmail-cache.json".into())?.contact_cards()?
        }
        _ => return Err(USAGE.into()),
    })
}

fn secret_from_input() -> Result<String, String> {
    let mut secret = String::new();
    std::io::stdin().read_to_string(&mut secret).map_err(|e| format!("Couldn't read the sign-in: {e}"))?;
    Ok(secret)
}

fn print_counts(read: &Cards) {
    println!("Contacts read: {}{}", read.cards.len(), if read.cut { ", and there are more" } else { "" });
    let mut fields: BTreeMap<_, usize> = BTreeMap::new();
    let mut finds: BTreeMap<_, usize> = BTreeMap::new();
    for card in &read.cards {
        for field in &card.fields {
            *fields.entry(field.place).or_default() += 1;
        }
        for find in secrets::find(card) {
            *finds.entry((find.kind, card.fields[find.field].place, card.fields[find.field].editable)).or_default() += 1;
        }
    }
    for (place, n) in fields {
        println!("Fields read, {place:?}: {n}");
    }
    println!("Finds: {}", finds.values().sum::<usize>());
    for ((kind, place, editable), n) in finds {
        println!("  {n:>4}  {} in {place:?}{}", kind.name(), if editable { "" } else { ", to remove by hand" });
    }
}
