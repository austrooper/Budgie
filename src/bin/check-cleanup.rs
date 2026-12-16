//! Check the Rust cleanup against the Python one, then (optionally) run it on the real model.
//!
//! check-cleanup [--root DIR] <reference-dir> [--live]
//!
//! Part 1, requests: for every case in python-cleanup.json (tools/python-cleanup-reference.py), the
//! Rust cleaner must send Ollama the same request as Python (messages, schema, token budget, time
//! limit) and, with the model replaced by the same stand-in, end with the same text.
//! Part 2, rules: the deterministic passes must give the same output on the captured strings.
//! Part 3, --live: each sample through the real Ollama model, as email and as an AI prompt.

use anyhow::Result;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};
use std::time::Instant;
use wisperclone_rs::cleanup::{self, Chat, Cleaner, clean_text};
use wisperclone_rs::config::Config;
use wisperclone_rs::context::Target;

/// Records each request and answers from a queue of replies (Python json.dumps formatting).
struct Recorder {
    calls: Mutex<Vec<Value>>,
    replies: Mutex<mpsc::Receiver<String>>,
}

impl Chat for &'static Recorder {
    fn chat(&self, messages: &[Value], num_predict: usize, timeout: f64, schema: Option<&Value>) -> Result<String> {
        self.calls.lock().unwrap().push(json!({
            "messages": messages, "num_predict": num_predict, "timeout": timeout, "schema": schema,
        }));
        Ok(self.replies.lock().unwrap().try_recv()?)
    }
}

/// json.dumps({"kind": k, "text": t}) with Python's default separators and ASCII escaping.
fn py_dumps(kind: &str, text: &str) -> String {
    let esc = |s: &str| {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                    let mut b = [0u16; 2];
                    for u in c.encode_utf16(&mut b) {
                        o.push_str(&format!("\\u{:04x}", u));
                    }
                }
                c => o.push(c),
            }
        }
        o.push('"');
        o
    };
    format!("{{\"kind\": {}, \"text\": {}}}", esc(kind), esc(text))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root_arg = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).cloned();
    let refdir = args.iter().find(|a| !a.starts_with("--") && Some(*a) != root_arg.as_ref()).cloned().unwrap_or_else(|| "reference".into());
    let live = args.iter().any(|a| a == "--live");
    let root = std::fs::canonicalize(root_arg.unwrap_or_else(|| "../wisperclone".into()))?;
    let cfg = Config::load(&root.join("config.toml"))?;
    let py: Value = serde_json::from_str(&std::fs::read_to_string(PathBuf::from(&refdir).join("python-cleanup.json"))?)?;
    let t0 = Instant::now();
    let personal = cfg.personal(&root);
    println!("personal context loaded in {} ms: {}", t0.elapsed().as_millis(), personal.summary());
    let mut failures = 0;
    let mut check = |ok: bool, what: String| {
        if !ok {
            failures += 1;
            println!("FAIL  {what}");
        }
        ok
    };
    check(personal.summary() == py["summary"].as_str().unwrap_or(""), format!("summary differs: python {}", py["summary"]));
    check(personal.profile == py["profile"].as_str().unwrap_or(""), "profile text differs".into());

    // ---------------------------------------------------------------- part 1: requests
    let (tx, rx) = mpsc::channel();
    let rec: &'static Recorder = Box::leak(Box::new(Recorder { calls: Mutex::new(vec![]), replies: Mutex::new(rx) }));
    let c = &cfg.cleanup;
    let cleaner = Cleaner::new(Box::new(rec), c.timeout_seconds, &c.polish);
    let gpu = Mutex::new(());
    let cases = py["cases"].as_array().unwrap();
    let (mut same_calls, mut same_text) = (0, 0);
    for case in cases {
        let raw = case["raw"].as_str().unwrap();
        let app = case["app"].as_str().unwrap();
        let force = case["force_text"].as_bool().unwrap();
        let target = Target::for_app(&cfg, app, "");
        rec.calls.lock().unwrap().clear();
        if case["third_person"].as_bool().unwrap_or(false) {
            tx.send(py_dumps("prompt", "Write a briefing for the user on Kubernetes."))?;
            tx.send(py_dumps("prompt", "Write me a briefing on Kubernetes."))?;
        } else {
            tx.send(py_dumps("text", raw))?;
        }
        let (text, info) = clean_text(Some(&cleaner), &personal, c.skip_below_words, &c.polish, raw, &target, force, &gpu, &|_| {});
        while rx_drain(&rec.replies) {}
        let label = format!("{} / {app}{}", case["sample"].as_str().unwrap(), if force { " / piece" } else { "" });
        let calls = Value::Array(rec.calls.lock().unwrap().clone());
        if check(calls == case["calls"], format!("{label}: request differs\n{}", first_diff(&calls, &case["calls"]))) {
            same_calls += 1;
        }
        let py_text = case["text"].as_str().unwrap();
        if check(text == py_text, format!("{label}: final text differs\n      rust:   {text}\n      python: {py_text}")) {
            same_text += 1;
        }
        let py_terms: Vec<String> = case["rec"]["terms_matched"].as_array().map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect()).unwrap_or_default();
        check(info.terms_matched == py_terms, format!("{label}: matched terms differ\n      rust:   {:?}\n      python: {py_terms:?}", info.terms_matched));
        check(info.rejected.as_deref() == case["rec"]["cleanup_rejected"].as_str(), format!("{label}: length check differs"));
    }
    println!("requests: {same_calls} of {} identical to Python; final text: {same_text} of {} identical", cases.len(), cases.len());

    // ---------------------------------------------------------------- part 2: rules
    let passes = py["passes"].as_array().unwrap();
    let mut same = 0;
    for p in passes {
        let t = p["in"].as_str().unwrap();
        let short: String = t.chars().take(40).collect();
        let matched = personal.matched_terms(t);
        let py_matched: Vec<String> = p["matched"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().into()).collect();
        let ok = [
            check(cleanup::standardise_slang(t) == p["slang"].as_str().unwrap(), format!("slang {short:?}\n      rust:   {}\n      python: {}", cleanup::standardise_slang(t), p["slang"])),
            check(cleanup::ensure_paragraphs(t) == p["paragraphs"].as_str().unwrap(), format!("paragraphs {short:?}")),
            check(matched == py_matched, format!("matched terms {short:?}\n      rust:   {matched:?}\n      python: {py_matched:?}")),
            check(personal.enforce_spelling(t, &matched) == p["spelling"].as_str().unwrap(), format!("spelling {short:?}\n      rust:   {}\n      python: {}", personal.enforce_spelling(t, &matched), p["spelling"])),
            check(
                json!([cleanup::plausible(t, &t.chars().take(t.chars().count() / 3).collect::<String>(), "text"), cleanup::plausible(t, &t.repeat(2), "prompt")]) == p["plausible"],
                format!("plausible {short:?}"),
            ),
        ];
        if ok.iter().all(|&x| x) {
            same += 1;
        }
    }
    println!("rules: {same} of {} strings identical on all five passes", passes.len());

    // ---------------------------------------------------------------- part 3: live model
    if live {
        let real = cfg.cleaner().expect("cleanup is disabled in config.toml");
        let t = Instant::now();
        real.warm_up()?;
        println!("\nOllama {} warm in {:.1}s", c.model, t.elapsed().as_secs_f64());
        let samples: Value = serde_json::from_str(&std::fs::read_to_string(PathBuf::from(&refdir).join("python.json"))?)?;
        for app in ["outlook.exe", "claude.exe"] {
            let target = Target::for_app(&cfg, app, "");
            for (name, s) in samples.as_object().unwrap() {
                if name == "long-5min" {
                    continue;
                }
                let raw = s["text"].as_str().unwrap();
                let t = Instant::now();
                let (text, info) = clean_text(Some(&real), &personal, c.skip_below_words, &c.polish, raw, &target, false, &gpu, &|_| {});
                let status = match (&info.error, &info.rejected) {
                    (Some(e), _) => format!("ERROR {e}"),
                    (_, Some(_)) => "REJECTED (raw kept)".into(),
                    _ => info.kind.clone().unwrap_or_default(),
                };
                println!("\n[{name} -> {app}] {} ms, {status}\n{text}", t.elapsed().as_millis());
            }
        }
    }

    if failures == 0 {
        println!("\nALL PASS");
        Ok(())
    } else {
        println!("\n{failures} FAILURE(S)");
        std::process::exit(1)
    }
}

fn rx_drain(r: &Mutex<mpsc::Receiver<String>>) -> bool {
    r.lock().unwrap().try_recv().is_ok()
}

/// Where two JSON values first differ, for a readable failure.
fn first_diff(a: &Value, b: &Value) -> String {
    fn walk(a: &Value, b: &Value, path: String) -> Option<String> {
        match (a, b) {
            (Value::Array(x), Value::Array(y)) => {
                if x.len() != y.len() {
                    return Some(format!("{path}: {} items vs {}", x.len(), y.len()));
                }
                x.iter().zip(y).enumerate().find_map(|(i, (p, q))| walk(p, q, format!("{path}[{i}]")))
            }
            (Value::Object(x), Value::Object(y)) => {
                let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
                keys.into_iter().find_map(|k| walk(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), format!("{path}.{k}")))
            }
            (Value::String(x), Value::String(y)) if x != y => {
                let i = x.chars().zip(y.chars()).take_while(|(p, q)| p == q).count();
                let ctx = |s: &str| s.chars().skip(i.saturating_sub(30)).take(80).collect::<String>();
                Some(format!("      {path} at char {i}\n      rust:   {:?}\n      python: {:?}", ctx(x), ctx(y)))
            }
            _ if a != b => Some(format!("      {path}: rust {a} vs python {b}")),
            _ => None,
        }
    }
    walk(a, b, "calls".into()).unwrap_or_default()
}
