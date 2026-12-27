//! Starts one private scan at URLScan, to see that what the app relies on comes back.
//!
//!     link_check [<address>] < file-with-the-key
//!
//! The address has to be a public page that says nothing about you. Without one it is
//! GitHub's sign-in page, which has a password box. Uses one of the day's private
//! scans. Prints no key and saves nothing.

use mail_tidy_core::ai::picture::Picture;
use mail_tidy_core::links::Address;
use mail_tidy_core::urlscan::{Client, Refusal, Scanner};
use std::io::Read;
use std::time::Instant;

const PAGE: &str = "https://github.com/login";

fn check() -> Result<(), String> {
    let address = Address { url: std::env::args().nth(1).unwrap_or(PAGE.into()), cut: false, stand_in: false };
    let mut key = String::new();
    std::io::stdin().take(1_000).read_to_string(&mut key).map_err(|e| e.to_string())?;
    let client = Client::new(key.trim())?;
    println!("Private scans left today: {}", client.scans_left()?);
    let started = client.start(&address).map_err(|e| match e {
        Refusal::Address => "URLScan refused the address.".to_string(),
        Refusal::Service(why) => why,
    })?;
    println!("Private:            {}", yes(started.private));
    let (waits, since) = (client.waits(), Instant::now());
    std::thread::sleep(waits.first);
    let page = loop {
        if let Some(page) = client.result(&started.id)? {
            break page;
        }
        if since.elapsed() > waits.at_most {
            return Err("URLScan didn't finish in time.".into());
        }
        std::thread::sleep(waits.between);
    };
    println!("Finished after:     {} s", since.elapsed().as_secs());
    println!("Called malicious:   {}", yes(page.malicious));
    println!("Site it ended on:   {}", page.site.as_deref().unwrap_or("MISSING"));
    println!("Status:             {}", page.status.map_or("MISSING".into(), |s| s.to_string()));
    println!("Age of the site:    {}", page.age_days.map_or("MISSING".into(), |d| format!("{d} days")));
    println!("Has a password box: {}", yes(page.password_box));
    let picture = client.picture(&started.id)?;
    println!("Picture:            {} KB, {}", picture.len() / 1024, if Picture::new(&picture).is_some() { "can be read" } else { "CAN'T BE READ" });
    Ok(())
}

fn yes(is: bool) -> &'static str {
    if is { "yes" } else { "no" }
}

fn main() {
    if let Err(why) = check() {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
