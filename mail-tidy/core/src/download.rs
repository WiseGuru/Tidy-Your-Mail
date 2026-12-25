//! Downloads a public list as a whole, so that whoever keeps it learns nothing
//! about what is looked up in it.

use reqwest::blocking::Client as Http;
use reqwest::redirect;
use std::io::Read;
use std::time::Duration;

/// Far more than any of the lists.
const MAX_BYTES: u64 = 40 * 1024 * 1024;

pub(crate) fn download(address: &str) -> Result<Vec<u8>, String> {
    let couldnt = |_| "The list couldn't be downloaded.".to_string();
    let http = Http::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).redirect(redirect::Policy::none()).build().map_err(couldnt)?;
    let answer = http.get(address).send().map_err(couldnt)?;
    if !answer.status().is_success() {
        return Err(format!("The list couldn't be downloaded (error {}).", answer.status().as_u16()));
    }
    let mut bytes = Vec::new();
    answer.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "The download of the list was cut off.".to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("The list is larger than expected.".into());
    }
    Ok(bytes)
}
