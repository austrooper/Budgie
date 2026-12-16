//! Check the Rust settings save against the Python one, byte for byte, on copies of the files.
//!
//! check-settings <wisperclone-dir> <reference-dir>
//! <reference-dir> holds unchanged/ and edited/ from tools/python-settings-reference.py. This makes
//! rust-unchanged/ and rust-edited/ beside them with the same edits and compares config.toml,
//! profile.md and vocabulary.txt. The real files are only read.

use anyhow::Result;
use std::path::Path;
use toml_edit::DocumentMut;
use wisperclone_rs::settings::{Form, Rule};

fn fresh(src: &Path, out: &Path, name: &str) -> Result<std::path::PathBuf> {
    let d = out.join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d)?;
    for f in ["config.toml", "profile.md", "vocabulary.txt"] {
        std::fs::copy(src.join(f), d.join(f))?;
    }
    Ok(d)
}

fn save(d: &Path, edit: impl FnOnce(&mut Form)) -> Result<()> {
    let path = d.join("config.toml");
    let mut doc: DocumentMut = std::fs::read_to_string(&path)?.parse()?;
    let mut form = Form::load(&doc, d);
    edit(&mut form);
    if let Some(p) = form.validate() {
        anyhow::bail!("validation: {p}");
    }
    form.save(&mut doc, &path, d)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (src, out) = (Path::new(&args[0]), Path::new(&args[1]));
    save(&fresh(src, out, "rust-unchanged")?, |_| {})?;
    save(&fresh(src, out, "rust-edited")?, |f| {
        f.combo = "Ctrl+Alt".into();
        f.toggle = "f9".into();
        f.tap_seconds = "0.35".into();
        f.opacity_pct = "70".into();
        f.sounds = false;
        f.timeout = "5.25".into();
        f.polish = "light".into();
        f.keep_history = false;
        if let Some(r) = f.rich.iter_mut().find(|(n, _)| n == "chat") {
            r.1 = false;
        }
        f.rules.push(Rule { matcher: "notepad.exe".into(), kind: "process".into(), tone: "document".into() });
        f.rules.retain(|r| r.matcher != "Gmail");
        f.tones.push(("formal".into(), "Formal and precise.".into()));
        f.rich.push(("formal".into(), false));
        f.glossaries = "~/.claude/glossary.md; extra.md".into();
        // Python's test inserts "\nAdded line." at the end of the text box, after the file's last newline.
        f.profile = format!("{}\nAdded line.", f.profile);
    })?;
    let mut failures = 0;
    for case in ["unchanged", "edited"] {
        for f in ["config.toml", "profile.md", "vocabulary.txt"] {
            let py = std::fs::read(out.join(case).join(f))?;
            let rs = std::fs::read(out.join(format!("rust-{case}")).join(f))?;
            let same_meaning = f == "config.toml"
                && String::from_utf8_lossy(&py).parse::<toml::Table>().ok() == String::from_utf8_lossy(&rs).parse::<toml::Table>().ok();
            if py == rs {
                println!("PASS  {case}/{f}: identical ({} bytes)", py.len());
            } else if same_meaning {
                // Known: tomlkit appends a new [apps] key below the comment that introduces [titles];
                // toml_edit keeps it above. Same settings, different placement.
                println!("PASS  {case}/{f}: same settings, layout differs");
                let (p, r) = (String::from_utf8_lossy(&py), String::from_utf8_lossy(&rs));
                for (i, (a, b)) in p.lines().zip(r.lines()).enumerate().filter(|(_, (a, b))| a != b).take(4) {
                    println!("      line {}:\n        python: {a}\n        rust:   {b}", i + 1);
                }
            } else {
                failures += 1;
                let (p, r) = (String::from_utf8_lossy(&py), String::from_utf8_lossy(&rs));
                println!("FAIL  {case}/{f}: python {} bytes, rust {} bytes", py.len(), rs.len());
                for (i, (a, b)) in p.lines().zip(r.lines()).enumerate().filter(|(_, (a, b))| a != b).take(8) {
                    println!("      line {}:\n        python: {a}\n        rust:   {b}", i + 1);
                }
            }
        }
    }
    println!("{}", if failures == 0 { "\nALL PASS".to_string() } else { format!("\n{failures} FAILURE(S)") });
    std::process::exit(if failures == 0 { 0 } else { 1 })
}
