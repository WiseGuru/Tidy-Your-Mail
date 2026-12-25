//! Prints ui/sample-report.js, which lets ui/index.html open in any browser.
fn main() {
    let practice = mail_tidy_core::overview::practice(chrono::Utc::now());
    println!("// Invented mail. Regenerate with: npm run sample");
    println!("window.SAMPLE_REPORT = {};", serde_json::to_string_pretty(&practice).unwrap());
}
