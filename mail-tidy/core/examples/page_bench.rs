//! Tests whether the app tells real sign-in pages from fake ones. A model looks at
//! each picture from `bench/get-pages.mjs`, exactly as in the app, and the app's own
//! code then compares what it says with the page's address. URLScan's own verdict and
//! its count of password boxes are left out, so this is the hardest case.
//!
//!     page_bench labels                      no model: the answers a careful person would give
//!     page_bench file:<model.gguf>           with its mmproj file beside it
//!     page_bench fireworks:<model>
//!     page_bench claude:<model>
//!
//! A number after the model, such as 8, takes only every eighth page, to see how long it takes.
//!
//! Keys come from FIREWORKS_API_KEY and ANTHROPIC_API_KEY. The bar for a model that the
//! README recommends: no real page gets a warning, and at least 80% of the fakes do.

use mail_tidy_core::ai::client::{Client, Problem, Usage, FIREWORKS};
use mail_tidy_core::ai::engine::{self, Engine};
use mail_tidy_core::ai::page;
use mail_tidy_core::ai::picture::Picture;
use mail_tidy_core::ai::settings::eyes_beside;
use mail_tidy_core::page_verdict::{judge, Page, Seen};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

/// How many questions are asked at the same time. A model on this computer gets one.
const AT_ONCE: usize = 6;
const BAR: f64 = 0.8;

struct Outcome {
    fake: bool,
    warned: bool,
    line: String,
}

fn key(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} isn't set."))
}

fn run(model: &str, every: usize) -> Result<(), String> {
    let bench = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bench");
    let cases = fs::read_to_string(bench.join("cases/pages.jsonl")).map_err(|e| e.to_string())?;
    let cases: Vec<Value> = cases.lines().step_by(every.max(1)).map(serde_json::from_str).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let mut _engine = None;
    let (kind, name) = model.split_once(':').unwrap_or((model, ""));
    let client = match kind {
        "labels" => None,
        "file" => {
            let program = bench.join("../src-tauri/engine").join(engine::PROGRAM);
            let eyes = eyes_beside(Path::new(name)).ok_or("There is no mmproj file beside the model, so it can't see.")?;
            Some(_engine.insert(Engine::start(&program, Path::new(name), Some(&eyes), &[], &|| false)?).client()?)
        }
        "fireworks" => Some(Client::chat(FIREWORKS.parse().map_err(|_| "Bad address")?, Some(&key("FIREWORKS_API_KEY")?), name)?),
        "claude" => Some(Client::claude(&key("ANTHROPIC_API_KEY")?, name)?),
        _ => return Err("The model has to be labels, or start with file:, fireworks: or claude:.".into()),
    };
    let look = |case: &Value| -> Result<Option<(Seen, Usage)>, String> {
        let Some(client) = &client else {
            let answer = json!({ "about": "", "company": case["company"], "wants": case["wants"], "shows": "page" });
            return page::check(&answer.to_string()).map(|seen| Some((seen, Usage::default())));
        };
        let file = bench.join("pages").join(format!("{}.png", case["scan"].as_str().unwrap_or("")));
        let Some(picture) = fs::read(file).ok().and_then(|bytes| Picture::new(&bytes)) else { return Ok(None) };
        match client.ask_about(page::PROMPT, Some(&picture), page::REMINDER, &page::schema()) {
            Ok(said) => Ok(page::check(&said.text).ok().map(|seen| (seen, said.usage))),
            Err(Problem::Service(why)) => Err(why),
            Err(_) => Ok(None),
        }
    };
    let (next, used, started) = (AtomicUsize::new(0), Mutex::new(Usage::default()), Instant::now());
    let work = || -> Result<Vec<Outcome>, String> {
        let mut done = Vec::new();
        while let Some(case) = cases.get(next.fetch_add(1, Ordering::SeqCst)) {
            let site = case["site"].as_str().unwrap_or("");
            let seen = look(case)?;
            if let Some((_, usage)) = &seen {
                *used.lock().unwrap_or_else(PoisonError::into_inner) += *usage;
            }
            let page = Page { malicious: false, site: Some(site.into()), status: Some(200), age_days: None, password_box: false };
            let found = judge(site, &page, seen.as_ref().map(|(seen, _)| seen), false);
            let said = seen.map_or("no answer".into(), |(s, _)| format!("{}, {:?}, {:?}", s.company, s.wants, s.shows));
            let line = format!("{site} ({}): {said} -> {}", case["company"].as_str().unwrap_or(""), found.text(false, false));
            done.push(Outcome { fake: case["fake"] == true, warned: found.is_warning(), line });
        }
        Ok(done)
    };
    let workers = if kind == "file" { 1 } else { AT_ONCE };
    let results: Vec<Result<Vec<Outcome>, String>> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..workers).map(|_| s.spawn(work)).collect();
        threads.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("A worker crashed.".into()))).collect()
    });
    let results: Vec<Outcome> = results.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
    let count = |fake: bool, warned: bool| results.iter().filter(|r| r.fake == fake && r.warned == warned).count();
    let (alarms, caught) = (count(false, true), count(true, true));
    let (real, fake) = (alarms + count(false, false), caught + count(true, false));
    for r in results.iter().filter(|r| r.fake != r.warned) {
        println!("{} {}", if r.fake { "MISSED" } else { "WRONG " }, clean(&r.line));
    }
    let share = caught as f64 / fake.max(1) as f64;
    let used = *used.lock().unwrap_or_else(PoisonError::into_inner);
    println!("Real pages with a warning: {alarms} of {real}. Fakes caught: {caught} of {fake} ({:.0}%).", share * 100.0);
    println!("{:.0} s, {} tokens in and {} out.", started.elapsed().as_secs_f64(), used.input, used.output);
    println!("{}", if alarms == 0 && share >= BAR { "Good enough." } else { "NOT good enough." });
    Ok(())
}

/// The company is what a model read off a scammer's page.
fn clean(line: &str) -> String {
    line.chars().filter(|c| !c.is_control()).collect()
}

fn main() {
    engine::guard_if_asked();
    let model = std::env::args().nth(1).unwrap_or_default();
    let every = std::env::args().nth(2).and_then(|n| n.parse().ok()).unwrap_or(1);
    if let Err(why) = run(&model, every) {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
