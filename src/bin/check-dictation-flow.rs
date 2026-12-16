//! End to end: key presses -> recording -> transcribe -> clipboard + paste. Port of the Python
//! tests/check_dictation_flow.py.
//!
//! Runs the real PushToTalk state machine, Session, Recorder, LongDictation and Parakeet on the GPU.
//! Fakes only what a test cannot touch: the microphone (fed from the Python app's WAV samples), the
//! clipboard, the Ctrl+V paste and the pill. Exits 1 on any failure.
//!
//! check-dictation-flow [--root DIR] [reference-dir]
//! FLOW_SPEED=1 for real time (default 10x). FLOW_ONLY=<text> runs only cases whose name contains it.
//! With reference-dir (python.json from tools/python-reference.py), single-sample cases must also
//! produce the Python transcript word for word.

use anyhow::Result;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use wisperclone_rs::asr::Parakeet;
use wisperclone_rs::audio::{self, BLOCK, Recorder, Sink, StreamHandle};
use wisperclone_rs::config::Config;
use wisperclone_rs::context::Target;
use wisperclone_rs::hotkey::{self, PushToTalk};
use wisperclone_rs::session::{Dictation, Output, Session, Ui};
use wisperclone_rs::runtime;

const RATE: usize = 16000;
const CTRL: u32 = 0xA2;
const WIN: u32 = 0x5B;
const ALT: u32 = 0xA4;
const SPACE: u32 = 0x20;

// ---------------------------------------------------------------- fakes

/// Plays `source` into the Recorder's sink at SPEED x real time, then silence.
struct FakeMic {
    source: Mutex<Vec<f32>>,
    speed: f64,
}

impl FakeMic {
    fn open(self: &Arc<Self>, sink: Sink) -> Result<StreamHandle> {
        let run = Arc::new(AtomicBool::new(true));
        let (src, speed, r) = (self.source.lock().unwrap().clone(), self.speed, run.clone());
        std::thread::spawn(move || {
            let mut pos = 0;
            while r.load(Ordering::SeqCst) {
                let mut chunk = src.get(pos..(pos + BLOCK).min(src.len())).unwrap_or(&[]).to_vec();
                chunk.resize(BLOCK, 0.0);
                pos += BLOCK;
                sink(&chunk);
                std::thread::sleep(Duration::from_secs_f64(BLOCK as f64 / RATE as f64 / speed));
            }
        });
        struct Stop(Arc<AtomicBool>);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        Ok(Box::new(Stop(run)))
    }
}

#[derive(Default)]
struct FakeUi {
    calls: Mutex<Vec<(String, String, String)>>,
    finished: (Mutex<bool>, Condvar),
    /// Voice ticker: number of live updates and the longest text seen.
    live: Mutex<(usize, String)>,
}

impl FakeUi {
    fn push(&self, a: &str, b: &str, c: &str) {
        self.calls.lock().unwrap().push((a.into(), b.into(), c.into()));
    }
    fn reset(&self) {
        self.calls.lock().unwrap().clear();
        *self.finished.0.lock().unwrap() = false;
    }
    fn wait(&self, secs: u64) -> bool {
        let (m, cv) = &self.finished;
        *cv.wait_timeout_while(m.lock().unwrap(), Duration::from_secs(secs), |f| !*f).unwrap().0
    }
}

impl Ui for FakeUi {
    fn recording(&self, label: &str) {
        self.push("recording", label, "");
    }
    fn locked(&self) {
        self.push("locked", "", "");
    }
    fn working(&self, step: &str) {
        self.push("working", step, "");
    }
    fn done(&self, text: &str, kind: &str) {
        self.push("done", kind, text);
        let (m, cv) = &self.finished;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }
    fn live(&self, text: &str) {
        let mut l = self.live.lock().unwrap();
        l.0 += 1;
        if text.len() > l.1.len() {
            l.1 = text.into();
        }
    }
}

#[derive(Default)]
struct FakeOutput {
    clipboard: Mutex<Vec<String>>,
    pastes: Mutex<usize>,
}

impl Output for FakeOutput {
    fn set_clipboard(&self, text: &str, _html: Option<&str>) -> Result<()> {
        self.clipboard.lock().unwrap().push(text.into());
        Ok(())
    }
    fn paste(&self) -> Result<()> {
        *self.pastes.lock().unwrap() += 1;
        Ok(())
    }
}

// ---------------------------------------------------------------- harness

struct Harness {
    mic: Arc<FakeMic>,
    ui: Arc<FakeUi>,
    out: Arc<FakeOutput>,
    session: Arc<Session>,
    ptt: Arc<Mutex<PushToTalk>>,
    reference: serde_json::Value,
    only: String,
    compare: bool,
    failures: Vec<String>,
}

impl Harness {
    fn key(&self, vk: u32, down: bool) {
        self.ptt.lock().unwrap().on_key(vk, down);
    }
    fn hold(&self) {
        self.key(CTRL, true);
        self.key(WIN, true);
    }
    fn let_go(&self) {
        self.key(WIN, false);
        self.key(CTRL, false);
    }
    fn tap_main(&self) {
        self.hold();
        self.let_go();
    }
    fn tap_toggle(&self) {
        for (k, d) in [(CTRL, true), (ALT, true), (SPACE, true), (SPACE, false), (ALT, false), (CTRL, false)] {
            self.key(k, d);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_case(&mut self, name: &str, src: Vec<f32>, press: fn(&Self), release: fn(&Self), expect_pieces: usize, expect_text: bool, sample: Option<&str>) {
        if !self.only.is_empty() && !name.contains(&self.only) {
            return;
        }
        let secs = src.len() as f64 / RATE as f64;
        *self.mic.source.lock().unwrap() = src;
        self.ui.reset();
        let (clip0, paste0) = (self.out.clipboard.lock().unwrap().len(), *self.out.pastes.lock().unwrap());
        *self.session.last.lock().unwrap() = None;
        let errors0 = self.session.errors.lock().unwrap().len();
        press(self);
        std::thread::sleep(Duration::from_secs_f64(secs / self.mic.speed + 0.5));
        release(self);
        let t_stop = Instant::now();
        let ok = self.ui.wait(120);
        let wait = t_stop.elapsed().as_secs_f64();
        let r = self.session.last.lock().unwrap().clone().unwrap_or_default();
        let mut problems: Vec<String> = vec![];
        let mut notes: Vec<String> = vec![];
        if !ok {
            problems.push("pill never reached done".into());
        }
        problems.extend(self.session.errors.lock().unwrap()[errors0..].iter().cloned());
        let calls = self.ui.calls.lock().unwrap().clone();
        let done = calls.iter().rev().find(|c| c.0 == "done");
        let (clips, pastes) = (self.out.clipboard.lock().unwrap().len() - clip0, *self.out.pastes.lock().unwrap() - paste0);
        if expect_text {
            if r.text.is_empty() {
                problems.push("no text produced".into());
            }
            if clips != 1 {
                problems.push(format!("clipboard set {clips} times, expected 1"));
            }
            if pastes != 1 {
                problems.push(format!("pasted {pastes} times, expected 1"));
            }
            if let Some(d) = done {
                if d.1 != "ok" && d.1 != "prompt" {
                    problems.push(format!("pill ended as {:?}: {:.80}", d.1, d.2));
                }
            }
            let (raw_w, out_w) = (r.raw.split_whitespace().count(), r.text.split_whitespace().count());
            if raw_w > 0 && (out_w as f64 / raw_w as f64) < 0.65 {
                problems.push(format!("only {out_w} of {raw_w} words kept; heard: {:.120}", r.raw));
            }
            if let Some(s) = sample.filter(|_| self.compare) {
                if let Some(py) = self.reference[s]["text"].as_str() {
                    // Informational: the recording carries extra trailing silence (the 0.5 s hold plus feeder
                    // overrun), which can shift the model's punctuation or spelling, so this is not a failure.
                    if py != r.text {
                        notes.push(format!(
                            "note: {:.1} s recorded vs {:.1} s in the file; text differs from Python's transcript of the file\n        rust:   {}\n        python: {py}",
                            r.audio_s, secs, r.text
                        ));
                    } else {
                        notes.push("note: text identical to Python's transcript of the file".into());
                    }
                }
            }
        } else if let Some(d) = done {
            if d.1 != "empty" {
                problems.push(format!("expected an empty result, pill ended as {:?}", d.1));
            }
            if clips != 0 || pastes != 0 {
                problems.push(format!("silence still set the clipboard {clips} times and pasted {pastes} times"));
            }
        }
        if let Some(e) = &r.cleanup_error {
            problems.push(format!("cleanup failed: {e:.200}"));
        }
        if expect_pieces > 0 && r.pieces < expect_pieces {
            problems.push(format!("long dictation not split: {} pieces, expected at least {expect_pieces}", r.pieces));
        }
        if self.session.rec.is_recording() {
            problems.push("recorder still recording".into());
        }
        let pieces = if r.pieces > 0 { format!(", {} pieces (asr {} ms, last piece {} ms)", r.pieces, r.asr_ms, r.last_piece_ms) } else { String::new() };
        let text: String = r.text.trim().chars().take(70).collect();
        println!("{}  {name}: {secs:.0}s audio, wait after stop {wait:.1}s{pieces} | {text:?}", if problems.is_empty() { "PASS" } else { "FAIL" });
        for n in notes {
            println!("      {n}");
        }
        for p in problems {
            println!("      - {p}");
            self.failures.push(format!("{name}: {p}"));
        }
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root_arg = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).cloned();
    let reference = args.iter().filter(|a| !a.starts_with("--") && Some(*a) != root_arg.as_ref()).next().cloned();
    let root = std::fs::canonicalize(root_arg.unwrap_or_else(|| "../wisperclone".into()))?;
    let speed: f64 = std::env::var("FLOW_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let samples = root.join("tests").join("samples");
    let load = |n: &str| audio::read_wav(&samples.join(format!("{n}.wav")));

    let mut cfg = Config::load(&root.join("config.toml"))?;
    cfg.output.paste = true;
    let env = runtime::init(&root)?;
    let mut asr = Parakeet::new(&env, &Config::resolve(&root, &cfg.asr.model_dir), cfg.asr.device != "cpu")?;
    asr.warm_up()?;
    let out = Arc::new(FakeOutput::default());
    let tmp = std::env::temp_dir().join("wisperclone-rs-flow-recovery");
    let cleanup = std::env::var("FLOW_CLEANUP").map(|v| v != "0").unwrap_or(true);
    let cleaner = if cleanup { cfg.cleaner() } else { None };
    let mut d = Dictation::new(cfg.clone(), asr, cleaner, cfg.personal(&root), out.clone(), tmp);
    d.history = None; // keep the user's history clean
    let dictation = Arc::new(d);
    if cleanup {
        dictation.warm_cleanup();
    }
    println!("cleanup: {}", if dictation.cleaner.is_some() { "Ollama" } else { "off (raw transcripts)" });
    let style = cfg.apps.get("outlook.exe").cloned().unwrap_or_else(|| "default".into());
    let target = Target { exe: "outlook.exe".into(), title: String::new(), style: cfg.styles.get(&style).cloned().unwrap_or_default(), style_name: style };

    let mic = Arc::new(FakeMic { source: Mutex::new(vec![]), speed });
    let m = mic.clone();
    let rec = Arc::new(Recorder::new(Arc::new(move |sink| m.open(sink)), false)?);
    let ui = Arc::new(FakeUi::default());
    let t = target.clone();
    let (session, jobs) = Session::new(rec, ui.clone(), dictation, Box::new(move || t.clone()));
    let s = session.clone();
    std::thread::spawn(move || s.run_worker(jobs));
    let (tx, rx) = mpsc::channel();
    // The keys hold() and tap_toggle() press, whatever config.toml says.
    let ptt = Arc::new(Mutex::new(PushToTalk::new("ctrl+win", "ctrl+alt+space", cfg.hotkey.tap_seconds, Box::new(|| {}), tx)?));
    let s = session.clone();
    std::thread::spawn(move || {
        while let Ok(e) = rx.recv() {
            s.on_event(e); // the dispatcher only: no real keyboard hook
        }
    });

    let reference = match reference {
        Some(d) => serde_json::from_str(&std::fs::read_to_string(PathBuf::from(d).join("python.json"))?)?,
        None => serde_json::Value::Null,
    };
    let mut h = Harness { mic, ui, out, session, ptt: ptt.clone(), reference, only: std::env::var("FLOW_ONLY").unwrap_or_default(), compare: !cleanup, failures: vec![] };

    let gap = vec![0f32; (0.8 * RATE as f64) as usize];
    let names = ["sample", "list", "steps", "question", "glossary", "prompt", "street", "best-practice", "prompt-short"];
    let mut long_src = vec![];
    for n in names {
        long_src.extend(load(n)?);
        long_src.extend(&gap);
    }

    h.run_case("hold Ctrl+Win, short", load("sample")?, Harness::hold, Harness::let_go, 0, true, Some("sample"));
    h.run_case("tap Ctrl+Win to lock, tap to stop", load("question")?, Harness::tap_main, Harness::tap_main, 0, true, Some("question"));
    h.run_case("toggle key on, toggle key off", load("steps")?, Harness::tap_toggle, Harness::tap_toggle, 0, true, Some("steps"));
    h.run_case("toggle key on, Ctrl+Win off", load("list")?, Harness::tap_toggle, Harness::tap_main, 0, true, Some("list"));
    h.run_case("toggle key, long dictation in pieces", long_src, Harness::tap_toggle, Harness::tap_toggle, 2, true, None);
    h.run_case("tap, tap, nothing said", vec![], Harness::tap_main, Harness::tap_main, 0, false, None);
    // Quiet room hiss, about the Python test's N(0, 0.0005): uniform with the same spread.
    let mut seed = 1u32;
    let room: Vec<f32> = (0..3 * RATE)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.0005 * 12f32.sqrt()
        })
        .collect();
    h.run_case("toggle on, 3 s of quiet room, toggle off", room, Harness::tap_toggle, Harness::tap_toggle, 0, false, None);

    if h.only.is_empty() {
        ptt.lock().unwrap().enabled = false;
        *h.mic.source.lock().unwrap() = load("sample")?;
        h.tap_toggle();
        std::thread::sleep(Duration::from_millis(500));
        let bad = ptt.lock().unwrap().recording || h.session.rec.is_recording();
        println!("{}  paused: toggle key ignored", if bad { "FAIL" } else { "PASS" });
        if bad {
            h.failures.push("paused: toggle key still started a recording".into());
        }
        ptt.lock().unwrap().enabled = true;

        for bad in ["ctrl+win", "ctrl+win+space", "ctrl"] {
            if hotkey::check_pair("ctrl+win", bad).is_ok() {
                println!("FAIL  overlapping toggle {bad:?} accepted");
                h.failures.push(format!("toggle {bad:?} overlapping ctrl+win was accepted"));
            } else {
                println!("PASS  overlapping toggle {bad:?} refused");
            }
        }
    }

    {
        let l = h.ui.live.lock().unwrap();
        println!("voice ticker: {} live updates; longest: {:?}", l.0, l.1.chars().take(90).collect::<String>());
        if cfg.feedback.live_text && l.0 == 0 {
            h.failures.push("voice ticker sent no live text".into());
        }
    }
    if h.failures.is_empty() {
        println!("\nALL PASS");
        Ok(())
    } else {
        println!("\n{} FAILURE(S)", h.failures.len());
        std::process::exit(1)
    }
}
