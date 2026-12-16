//! Compare the Rust speech recognition with the Python app on its test recordings.
//!
//! compare-asr <wisperclone-dir> [reference-dir] [--cpu]
//! reference-dir holds python.json and *.feats.f32 from tools/python-reference.py.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::time::Instant;
use wisperclone_rs::{asr, audio::read_wav, runtime};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cpu = args.iter().any(|a| a == "--cpu");
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let root = PathBuf::from(pos.first().context("usage: wisperclone-rs <wisperclone-dir> [reference-dir] [--cpu]")?);
    let reference = pos.get(1).map(PathBuf::from);

    let env = runtime::init(&root)?;

    let t0 = Instant::now();
    let mut model = asr::Parakeet::new(&env, &root.join("models").join("parakeet-tdt-0.6b-v2"), !cpu)?;
    println!("loaded in {:.1}s ({})", t0.elapsed().as_secs_f64(), if cpu { "cpu" } else { "cuda" });
    let t0 = Instant::now();
    model.warm_up()?;
    println!("warm-up {:.1}s", t0.elapsed().as_secs_f64());

    let py: serde_json::Value = match &reference {
        Some(r) => serde_json::from_str(&std::fs::read_to_string(r.join("python.json"))?)?,
        None => serde_json::Value::Null,
    };
    let mut wavs: Vec<PathBuf> = std::fs::read_dir(root.join("tests").join("samples"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "wav"))
        .collect();
    wavs.sort();

    println!("\n| sample | audio s | text | rust s | python s | front-end max diff |\n|---|---|---|---|---|---|");
    let mut rows = Vec::new();
    for wav in wavs {
        let stem = wav.file_stem().unwrap().to_string_lossy().to_string();
        let audio = read_wav(&wav)?;
        let mut best = f64::MAX;
        let mut text = String::new();
        for _ in 0..3 {
            let t = Instant::now();
            text = model.transcribe(&audio)?;
            best = best.min(t.elapsed().as_secs_f64());
        }
        let p = &py[&stem];
        let py_text = p["text"].as_str().unwrap_or("");
        let verdict = if py.is_null() { "n/a".to_string() } else if py_text == text { "match".to_string() } else { "DIFF".to_string() };
        let diff = match &reference {
            Some(r) => {
                let bytes = std::fs::read(r.join(format!("{stem}.feats.f32")))?;
                let refv: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
                let (ours, _) = model.front.compute(&audio);
                anyhow::ensure!(refv.len() == ours.len(), "{stem}: feature size {} vs {}", ours.len(), refv.len());
                format!("{:.2e}", ours.iter().zip(&refv).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max))
            }
            None => "n/a".into(),
        };
        println!("| {stem} | {:.1} | {verdict} | {best:.3} | {:.3} | {diff} |", audio.len() as f64 / 16000.0, p["best_s"].as_f64().unwrap_or(f64::NAN));
        rows.push((stem, text, py_text.to_string(), verdict));
    }
    for (stem, text, py_text, verdict) in rows {
        println!("\n[{stem}] {verdict}\n  rust:   {text}");
        if verdict == "DIFF" {
            println!("  python: {py_text}");
        }
    }
    Ok(())
}
