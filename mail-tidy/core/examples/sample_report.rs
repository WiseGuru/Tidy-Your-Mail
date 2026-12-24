//! Prints ui/sample-report.js, which lets ui/index.html open in any browser.
fn main() {
    let now = chrono::Utc::now();
    let report = mail_tidy_core::analyze::analyze(&mail_tidy_core::sample::mailbox(now), now, true);
    println!("// Invented mail. Regenerate with: npm run sample");
    println!("window.SAMPLE_REPORT = {};", serde_json::to_string_pretty(&report).unwrap());
}
