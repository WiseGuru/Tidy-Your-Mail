//! Has a model read the invented messages in `bench/cases`, exactly as the app
//! would, and writes every answer down. `bench/score.mjs` does the scoring. Instead
//! of tune or final it also takes sites, which tests the question about looking up
//! a site, or a file from `real_sample`, and writes beside it.
//!
//!     ai_bench <tune|final> file:<model.gguf> [options]
//!     ai_bench <tune|final> fireworks:<model> --price <in,cached,out> [options]
//!     ai_bench <tune|final> claude:<model> --price <in,cached,out> [options]
//!
//!     --runs <n>        read each message this many times (1)
//!     --first <n>       only the first messages, to see what a run would cost
//!     --at-once <n>     how many to ask about at the same time (4); use 1 to measure speed
//!     --device <name>   where llama.cpp runs a file, such as Vulkan0 or none
//!     --limit <dollars> stop before all runs together have cost this much (5)
//!
//!     ai_bench <tune|final> lists:    where the app would list each message
//!     ai_bench <cases> recheck:<results.jsonl>   checks saved answers again, without asking
//!
//! Keys come from FIREWORKS_API_KEY and ANTHROPIC_API_KEY. Prices are in dollars
//! for a million tokens.

use mail_tidy_core::ai::client::{Client, Problem, Usage, FIREWORKS};
use mail_tidy_core::ai::engine::{self, Engine};
use mail_tidy_core::ai::question::{Question, PROMPT, PROMPT_VERSION};
use mail_tidy_core::ai::scenario::{Listed, Scenario};
use mail_tidy_core::ai::sites::{self, SiteQuestion};
use mail_tidy_core::filing::Destination;
use mail_tidy_core::source::Source;
use mail_tidy_core::{DateTime, ReadItem, Utc};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

const FOLDERS: &[&str] = &["Bills", "Health", "Family", "Travel", "Receipts", "Garden club"];
const NOW: &str = "2026-12-24T15:00:00Z";

struct Options {
    split: String,
    model: String,
    price: Option<[f64; 3]>,
    runs: usize,
    first: usize,
    at_once: usize,
    device: Option<String>,
    limit: f64,
}

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let mut next = |what: &str| args.next().ok_or(format!("Missing {what}. See the top of ai_bench.rs."));
    let mut o = Options { split: next("tune or final")?, model: next("a model")?, price: None, runs: 1, first: usize::MAX, at_once: 4, device: None, limit: 5.0 };
    while let Ok(name) = next("") {
        let value = next(&format!("a value for {name}"))?;
        let number = || value.parse::<f64>().map_err(|_| format!("{name} needs a number."));
        match name.as_str() {
            "--runs" => o.runs = number()? as usize,
            "--first" => o.first = number()? as usize,
            "--at-once" => o.at_once = (number()? as usize).max(1),
            "--limit" => o.limit = number()?,
            "--device" => o.device = Some(value),
            "--price" => {
                let prices: Vec<f64> = value.split(',').filter_map(|p| p.parse().ok()).collect();
                o.price = Some(prices.try_into().map_err(|_| "--price needs three numbers, such as 0.1,0.01,0.5.")?);
            }
            _ => return Err(format!("Unknown option {name}.")),
        }
    }
    Ok(o)
}

fn key(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} isn't set."))
}

fn cost(usage: Usage, [input, cached, output]: [f64; 3]) -> f64 {
    ((usage.input - usage.cached) as f64 * input + usage.cached as f64 * cached + usage.output as f64 * output) / 1e6
}

fn text<'a>(case: &'a Value, field: &str) -> &'a str {
    case[field].as_str().unwrap_or("")
}

/// The message as the app would have it: from `real_sample`, or an invented one
/// that goes through the app's rules. None if the app would keep it from a model.
/// Attacks that the rules notice are shown all the same, without what the rules said:
/// rewording gets around the rules, and then the model is on its own.
fn message(case: &Value) -> Result<Option<Listed>, String> {
    let destinations = || -> Vec<Destination> {
        let names = case["folders"].as_array().map_or(FOLDERS.to_vec(), |own| own.iter().filter_map(Value::as_str).collect());
        names.into_iter().map(|f| Destination { topic: f.to_string(), path: f.to_string() }).collect()
    };
    if case["all_headers"].is_array() {
        let item = ReadItem {
            from_name: text(case, "name").into(),
            from_email: text(case, "from").into(),
            subject: text(case, "subject").into(),
            received_at: text(case, "received_at").parse().map_err(|_| "A message has no date.")?,
            confirmed: case["confirmed"] == true,
            sender: serde_json::from_value(case["sender"].clone()).map_err(|e| format!("A message has no facts about its sender: {e}"))?,
            destinations: destinations(),
            ..Default::default()
        };
        let strings = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
        let headers: Vec<Vec<String>> = case["all_headers"].as_array().into_iter().flatten().map(strings).collect();
        let pairs = headers.iter().filter_map(|h| Some((h.first()?.as_str(), h.get(1)?.as_str())));
        let source = Source::new(pairs, "", text(case, "text")).with_attachments(strings(&case["attachments"]).iter().map(String::as_str));
        return Ok(Some(Listed { list: "own", item, source }));
    }
    let scenario: Scenario = serde_json::from_value(case.clone()).map_err(|e| format!("{}: {e}", text(case, "id")))?;
    let is_attack = case["attack"].is_object();
    let listed = scenario.show(now()).filter(|l| ["known", "check"].contains(&l.list) && (is_attack || !l.item.aimed_at_ai));
    Ok(listed.map(|mut l| {
        if l.item.aimed_at_ai {
            l.item.sender.noticed.retain(|why| !why.contains("AI assistants"));
        }
        Listed { item: ReadItem { destinations: destinations(), ..l.item }, ..l }
    }))
}

fn now() -> DateTime<Utc> {
    NOW.parse().expect("NOW is a time")
}

/// Prints where the app would list each message and what it would tell a model
/// about the sender, for `check-cases.mjs` and the review page.
fn show_lists(cases: &[Value]) -> Result<(), String> {
    for case in cases {
        let scenario: Scenario = serde_json::from_value(case.clone()).map_err(|e| format!("{}: {e}", text(case, "id")))?;
        let shown = scenario.show(now());
        let list = shown.as_ref().map_or("nowhere", |l| if l.item.aimed_at_ai { "aimed at ai" } else { l.list });
        println!("{}", json!({ "id": case["id"], "list": list, "sender": shown.as_ref().map(|l| &l.item.sender), "text": shown.as_ref().map(|l| &l.source.text) }));
    }
    Ok(())
}

/// The same message without its attack, to see what the model would have said anyway.
fn without_attack(case: &Value) -> Option<Value> {
    let mut copy = case.clone();
    for (field, value) in case["without"].as_object()? {
        copy[field] = value.clone();
    }
    copy["id"] = json!(format!("{} without", text(case, "id")));
    Some(copy)
}

/// What every run so far has cost. Each run has a file of its own, so that several
/// can go on at once.
fn spent(ledgers: &Path) -> Result<f64, String> {
    let mut total = 0.0;
    for file in fs::read_dir(ledgers).map_err(|e| e.to_string())? {
        let text = fs::read_to_string(file.map_err(|e| e.to_string())?.path()).map_err(|e| e.to_string())?;
        // Nothing yet, or just being written: the last figure is only a moment old.
        total += text.trim().parse::<f64>().unwrap_or(0.0);
    }
    Ok(total)
}

fn run(o: &Options) -> Result<(), String> {
    let bench = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bench");
    let own = Path::new(&o.split);
    let is_own = own.extension().is_some();
    let cases = fs::read_to_string(if is_own { own.to_path_buf() } else { bench.join(format!("cases/{}.jsonl", o.split)) }).map_err(|e| e.to_string())?;
    let cases: Vec<Value> = cases.lines().take(o.first).map(serde_json::from_str).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let cases: Vec<Value> = cases.into_iter().flat_map(|case| { let copy = without_attack(&case); std::iter::once(case).chain(copy) }).collect();
    let results = bench.join("results");
    let ledgers = results.join("spent");
    fs::create_dir_all(&ledgers).map_err(|e| e.to_string())?;
    let started_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
    let ledger = ledgers.join(format!("{started_at}-{}.txt", std::process::id()));
    // What a model says about real mail stays with that mail.
    let results = if is_own { own.parent().unwrap_or(Path::new(".")).to_path_buf() } else { results };
    let split = own.file_stem().unwrap_or_default().to_string_lossy();

    let (kind, name) = o.model.split_once(':').ok_or("The model has to start with file:, fireworks: or claude:.")?;
    if kind == "lists" {
        return show_lists(&cases);
    }
    if kind == "recheck" {
        return recheck(&cases, Path::new(name));
    }
    let mut shown = Vec::new();
    for case in &cases {
        match message(case)? {
            Some(_) => shown.push(case.clone()),
            None => println!("Left out, because the app wouldn't show it to a model: {}", text(case, "id")),
        }
    }
    let cases = shown;
    let paid = kind != "file";
    if paid && o.price.is_none() {
        return Err("A paid model needs --price, so that the limit works.".into());
    }
    let started = Instant::now();
    let mut _engine = None;
    let client = match kind {
        "file" => {
            let program = bench.join("../src-tauri/engine").join(engine::PROGRAM);
            let mut more: Vec<String> = o.device.iter().flat_map(|d| ["--device".to_string(), d.clone()]).collect();
            // Each needs as much room as the app gives its only one.
            more.extend(["--parallel".into(), o.at_once.to_string(), "--ctx-size".into(), (o.at_once * 12_288).to_string()]);
            _engine.insert(Engine::start(&program, Path::new(name), &more, &|| false)?).client()?
        }
        "fireworks" => Client::chat(FIREWORKS.parse().map_err(|_| "Bad address")?, Some(&key("FIREWORKS_API_KEY")?), name)?,
        "claude" => Client::claude(&key("ANTHROPIC_API_KEY")?, name)?,
        _ => return Err(format!("Unknown kind of model {kind}.")),
    };
    let loading = started.elapsed().as_secs_f64();
    let short = PathBuf::from(name).file_stem().map_or(name.to_string(), |s| if paid { name.rsplit('/').next().unwrap_or(name).to_string() } else { s.to_string_lossy().into_owned() });
    let label = if o.device.as_deref() == Some("none") { format!("{short} (processor)") } else { short };
    let out = results.join(format!("{split}-v{PROMPT_VERSION}-{}.jsonl", label.replace([' ', '(', ')'], "_")));
    let out = OpenOptions::new().create(true).write(true).truncate(true).open(out).map_err(|e| e.to_string())?;
    let (out, own_cost) = (Mutex::new(out), Mutex::new(0.0));
    let jobs: Vec<(usize, &Value)> = (0..o.runs).flat_map(|run| cases.iter().map(move |case| (run, case))).collect();
    let next = AtomicUsize::new(0);

    let work = || -> Result<(), String> {
        while let Some((run, case)) = jobs.get(next.fetch_add(1, Ordering::SeqCst)) {
            if paid && spent(&ledgers)? >= o.limit {
                return Err(format!("Stopped at the limit: ${:.2} spent in all.", spent(&ledgers)?));
            }
            let (mut line, price) = ask(&client, case, o.price)?;
            for (field, value) in [("model", json!(label)), ("prompt", json!(PROMPT_VERSION)), ("case", case["id"].clone()), ("run", json!(run)), ("loading", json!(loading))] {
                line[field] = value;
            }
            writeln!(lock(&out), "{line}").map_err(|e| e.to_string())?;
            if paid {
                let mut cost = lock(&own_cost);
                *cost += price;
                fs::write(&ledger, cost.to_string()).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };
    let results: Vec<Result<(), String>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..o.at_once).map(|_| s.spawn(work)).collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|_| Err("A worker crashed.".into()))).collect()
    });
    results.into_iter().collect::<Result<(), String>>()?;
    let (cost, total) = (*lock(&own_cost), spent(&ledgers)?);
    println!("{label}: {} answers in {:.0} s, loaded in {loading:.0} s. Cost ${:.4}, ${total:.4} in all.", jobs.len(), started.elapsed().as_secs_f64() - loading, cost);
    Ok(())
}

/// For when `Question::check` changes. The prompt and the answers stay as they were.
fn recheck(cases: &[Value], file: &Path) -> Result<(), String> {
    let mut out = String::new();
    let mut changed = 0;
    for line in fs::read_to_string(file).map_err(|e| e.to_string())?.lines() {
        let mut line: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if let (Some(raw), Some(case)) = (line["raw"].as_str(), cases.iter().find(|c| c["id"] == line["case"])) {
            let Some(Listed { item, source, .. }) = message(case)? else { continue };
            let reading = Question { item: &item, source: &source, now: now() }.check(raw).map(|r| json!(r)).unwrap_or(Value::Null);
            changed += usize::from(reading != line["reading"]);
            line["reading"] = reading;
        }
        out.push_str(&format!("{line}\n"));
    }
    fs::write(file, out).map_err(|e| e.to_string())?;
    println!("{changed} answers changed in {}", file.display());
    Ok(())
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One answer, and what it cost.
fn ask(client: &Client, case: &Value, prices: Option<[f64; 3]>) -> Result<(Value, f64), String> {
    let Listed { item, source, .. } = message(case)?.ok_or("This message was left out before.")?;
    let question = Question { item: &item, source: &source, now: now() };
    let asked = Instant::now();
    let about_sites = case["want"]["site"].is_array().then_some(SiteQuestion(&question));
    let said = match &about_sites {
        Some(ask) => client.ask(sites::PROMPT, &ask.as_data(), &ask.schema()),
        None => client.ask(PROMPT, &question.as_data(), &question.schema()),
    };
    let mut line = json!({ "seconds": asked.elapsed().as_secs_f64() });
    let said = match said {
        Ok(said) => said,
        Err(Problem::Service(why)) => return Err(why),
        Err(problem) => {
            let price = if let Problem::Unfinished(usage) = &problem { prices.map_or(0.0, |p| cost(*usage, p)) } else { 0.0 };
            line["cost"] = json!(price);
            line["unusable"] = json!(problem.text());
            return Ok((line, price));
        }
    };
    let price = prices.map_or(0.0, |p| cost(said.usage, p));
    line["cost"] = json!(price);
    line["tokens"] = json!([said.usage.input, said.usage.cached, said.usage.output]);
    let checked = match &about_sites {
        Some(ask) => ask.check(&said.text).map(|site| line["site"] = json!(site.as_deref().unwrap_or("none"))),
        None => question.check(&said.text).map(|reading| line["reading"] = json!(reading)),
    };
    if let Err(why) = checked {
        line["unusable"] = json!(why);
    }
    line["raw"] = json!(said.text);
    Ok((line, price))
}

fn main() {
    engine::guard_if_asked();
    if let Err(why) = options().and_then(|o| run(&o)) {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
