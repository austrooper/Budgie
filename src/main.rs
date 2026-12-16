//! wisperclone-rs: hold Ctrl+Win (or the configured combo), speak, release; the cleaned-up text lands
//! at the cursor and on the clipboard. Tray icon, on-screen pill and chimes as in the Python app.
//!
//! wisperclone-rs [--root DIR] [--config FILE] [--combo KEYS] [--toggle KEYS]
//! wisperclone-rs --settings              the settings window on its own (exit code 3 = "Save and restart")
//! wisperclone-rs --list-mics
//! wisperclone-rs --mic-check SECONDS      record from the configured microphone and transcribe, no keys, no paste
//!
//! --root is the Python wisperclone folder (models, venv runtime, config.toml); default ..\wisperclone.
//! --combo / --toggle override the config keys, e.g. to run beside the Python app without both reacting.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use wisperclone_rs::overlay::Overlay;
use wisperclone_rs::session::{self, Ui};
use wisperclone_rs::tray::{self, Tray};
use wisperclone_rs::{asr::Parakeet, audio, config::Config, context::Target, hotkey, log, runtime, sounds, win32};
use windows_sys::Win32::UI::WindowsAndMessaging::{MF_CHECKED, MF_GRAYED};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn open_in_notepad(p: &Path) {
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")));
    if !p.exists() {
        let _ = std::fs::write(p, "");
    }
    let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
}

fn title_case(s: &str) -> String {
    s.split('+').map(|p| p.split(' ').map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    }).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("+")
}

/// The pill, tray colour and chimes, as the Python run_live wires them.
struct LiveUi {
    pill: Overlay,
    tray: Tray,
    ptt: Arc<Mutex<hotkey::PushToTalk>>,
    sounds: bool,
    ready_tip: String,
}

impl LiveUi {
    fn idle(&self) {
        if self.ptt.lock().unwrap().enabled {
            self.tray.set_state(tray::State::Ready, Some(&self.ready_tip));
        } else {
            self.tray.set_state(tray::State::Paused, Some("paused"));
        }
    }
}

impl Ui for LiveUi {
    fn recording(&self, label: &str) {
        self.tray.set_state(tray::State::Recording, Some("listening"));
        self.pill.recording(label);
    }
    fn locked(&self) {
        self.pill.locked();
    }
    fn working(&self, step: &str) {
        self.tray.set_state(tray::State::Working, Some("working"));
        self.pill.working(step);
    }
    fn done(&self, text: &str, kind: &str) {
        self.pill.done(text, kind);
        self.idle();
    }
    fn chime(&self, name: &str) {
        if self.sounds {
            sounds::play(name);
        }
    }
    fn live(&self, text: &str) {
        self.pill.live(text);
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list-mics") {
        for d in audio::list_devices()? {
            println!("{d}");
        }
        return Ok(());
    }
    let root = PathBuf::from(arg(&args, "--root").unwrap_or_else(|| "../wisperclone".into()));
    let root = std::fs::canonicalize(&root).with_context(|| format!("Python wisperclone folder {root:?}"))?;
    let cfg_path = arg(&args, "--config").map(PathBuf::from).unwrap_or_else(|| root.join("config.toml"));
    let mut cfg = Config::load(&cfg_path)?;
    if let Some(c) = arg(&args, "--combo") {
        cfg.hotkey.combo = c;
    }
    if let Some(t) = arg(&args, "--toggle") {
        cfg.hotkey.toggle = t;
    }
    if args.iter().any(|a| a == "--settings") {
        let code = wisperclone_rs::settings::run(&cfg_path, &root)?;
        std::process::exit(code);
    }
    if args.iter().any(|a| a == "--demo-ui") {
        return demo_ui(&cfg);
    }
    let mic_check = arg(&args, "--mic-check").map(|s| s.parse::<f64>()).transpose()?;
    let wait: f64 = arg(&args, "--wait-for-lock").map(|s| s.parse()).transpose()?.unwrap_or(0.0);
    if mic_check.is_none() && !win32::claim_single_instance("wisperclone-rs", wait) {
        anyhow::bail!("wisperclone-rs is already running; this copy will exit");
    }
    let rec = Arc::new(audio::Recorder::new(audio::mic_opener(&cfg.audio.device), cfg.audio.keep_mic_open)?);

    if let Some(secs) = mic_check {
        let dictation = load(&root, &cfg)?;
        println!("Recording {secs} s from {:?} ...", if cfg.audio.device.is_empty() { "default" } else { &cfg.audio.device });
        rec.start();
        let mut peak = 0f32;
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
            peak = peak.max(rec.level());
        }
        let a = rec.stop();
        println!("captured {} samples ({:.2} s at 16 kHz), loudest block RMS {peak:.4}", a.len(), a.len() as f64 / 16000.0);
        println!("heard: {:?}", dictation.transcribe(&a)?);
        return Ok(());
    }
    run_live(root, cfg, args, rec)
}

fn load(root: &Path, cfg: &Config) -> Result<Arc<session::Dictation>> {
    let t0 = Instant::now();
    let env = runtime::init(root)?;
    let mut asr = Parakeet::new(&env, &Config::resolve(root, &cfg.asr.model_dir), cfg.asr.device != "cpu")?;
    asr.warm_up()?;
    log!("Parakeet ready in {:.1}s", t0.elapsed().as_secs_f64());
    let personal = cfg.personal(root);
    log!("Personal context: {}", personal.summary());
    let d = Arc::new(session::Dictation::new(
        cfg.clone(),
        asr,
        cfg.cleaner(),
        personal,
        Arc::new(session::SystemOutput),
        runtime::data_dir().join("recovery"),
    ));
    let w = d.clone();
    std::thread::Builder::new().name("warm-ollama".into()).spawn(move || w.warm_cleanup())?;
    Ok(d)
}

/// Starts a fresh copy that waits for our single-instance lock; the caller then quits.
fn spawn_restart(args: &[String]) -> bool {
    let mut a: Vec<String> = args.to_vec();
    if let Some(i) = a.iter().position(|x| x == "--wait-for-lock") {
        a.drain(i..(i + 2).min(a.len()));
    }
    a.extend(["--wait-for-lock".into(), "30".into()]);
    match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(&a).spawn()) {
        Ok(_) => true,
        Err(e) => {
            log!("restart failed: {e}");
            false
        }
    }
}

fn run_live(root: PathBuf, cfg: Config, args: Vec<String>, rec: Arc<audio::Recorder>) -> Result<()> {
    // Crisp pill text on high-DPI screens; must run before any window is created.
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    log!("=== started, Python root {}", root.display());
    let (r1, r2) = (rec.clone(), rec.clone());
    let pill = Overlay::start(Box::new(move || r1.level()), Box::new(move || r2.is_recording()), &cfg.feedback.follow, cfg.feedback.pill_opacity);
    pill.working("Loading models");

    let (tx, rx) = mpsc::channel();
    let ptt = Arc::new(Mutex::new(hotkey::PushToTalk::new(
        &cfg.hotkey.combo,
        &cfg.hotkey.toggle,
        cfg.hotkey.tap_seconds,
        Box::new(win32::tap_unassigned_key),
        tx,
    )?));
    let combo = title_case(&cfg.hotkey.combo);
    let (quit_tx, quit_rx) = mpsc::channel::<i32>();
    let ui: Arc<Mutex<Option<Arc<LiveUi>>>> = Arc::new(Mutex::new(None));

    let menu: Vec<tray::MenuItem> = {
        let (p1, p2, c1) = (ptt.clone(), ptt.clone(), combo.clone());
        let ui2 = ui.clone();
        let (q1, q2, q3) = (quit_tx.clone(), quit_tx.clone(), quit_tx.clone());
        let (restart_args, settings_args) = (args.clone(), args.clone());
        let settings_open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        vec![
            Some((Box::new(move || (format!("Budgie · {}", if p1.lock().unwrap().enabled { format!("hold {c1}") } else { "paused".into() }), MF_GRAYED)), None)),
            None,
            Some((
                Box::new(move || ("Pause dictation".into(), if p2.lock().unwrap().enabled { 0 } else { MF_CHECKED })),
                Some(Arc::new(move || {
                    if let Some(u) = ui2.lock().unwrap().clone() {
                        let on = {
                            let mut p = u.ptt.lock().unwrap();
                            p.enabled = !p.enabled;
                            p.enabled
                        };
                        u.idle();
                        u.pill.notice(if on { "Dictation on" } else { "Dictation paused" }, 1.5);
                    }
                })),
            )),
            None,
            Some((
                Box::new(|| ("Settings…".into(), 0)),
                Some(Arc::new(move || {
                    // One window at a time; "Save and restart" (exit code 3) restarts this app.
                    if settings_open.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    let mut a: Vec<String> = settings_args.clone();
                    if let Some(i) = a.iter().position(|x| x == "--wait-for-lock") {
                        a.drain(i..(i + 2).min(a.len()));
                    }
                    a.push("--settings".into());
                    let status = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(&a).status());
                    settings_open.store(false, std::sync::atomic::Ordering::SeqCst);
                    match status {
                        Ok(s) if s.code() == Some(wisperclone_rs::settings::EXIT_RESTART) => {
                            if spawn_restart(&settings_args) {
                                let _ = q3.send(0);
                            }
                        }
                        Ok(_) => {}
                        Err(e) => log!("settings window failed: {e}"),
                    }
                })),
            )),
            Some((
                Box::new(|| ("History".into(), 0)),
                Some(Arc::new(|| {
                    let h = runtime::data_dir().join("history.jsonl");
                    match session::write_history_view(&h, 50) {
                        Ok(v) => open_in_notepad(&v),
                        Err(e) => log!("history view failed: {e}"),
                    }
                })),
            )),
            Some((Box::new(|| ("Log".into(), 0)), Some(Arc::new(|| open_in_notepad(&runtime::log_path()))))),
            None,
            Some((
                Box::new(|| ("Restart (apply settings)".into(), 0)),
                Some(Arc::new(move || {
                    if spawn_restart(&restart_args) {
                        let _ = q1.send(0);
                    }
                })),
            )),
            Some((Box::new(|| ("Quit".into(), 0)), Some(Arc::new(move || { let _ = q2.send(0); })))),
        ]
    };
    let tray = Tray::start("Budgie", menu);
    let live = Arc::new(LiveUi { pill, tray, ptt: ptt.clone(), sounds: cfg.feedback.sounds, ready_tip: format!("ready, hold {combo} to dictate") });
    *ui.lock().unwrap() = Some(live.clone());

    // Models load on a worker so the tray and pill respond meanwhile.
    let (live2, cfg2, root2, ptt2, quit3) = (live.clone(), cfg.clone(), root.clone(), ptt.clone(), quit_tx.clone());
    std::thread::Builder::new().name("load".into()).spawn(move || {
        let dictation = match load(&root2, &cfg2) {
            Ok(d) => d,
            Err(e) => {
                log!("start-up failed: {e:#}");
                live2.pill.done(&format!("Start-up failed: {e:#}"), "warn");
                live2.tray.set_state(tray::State::Paused, Some(&format!("start-up failed: {e:#}")));
                return;
            }
        };
        let resolve_cfg = cfg2.clone();
        let (session, jobs) = session::Session::new(rec, live2.clone(), dictation, Box::new(move || Target::foreground(&resolve_cfg)));
        let s = session.clone();
        std::thread::Builder::new().name("worker".into()).spawn(move || s.run_worker(jobs)).unwrap();
        // One thread runs start/stop/lock strictly in key order.
        let s = session.clone();
        std::thread::Builder::new().name("hotkey-events".into()).spawn(move || {
            while let Ok(e) = rx.recv() {
                s.on_event(e);
            }
        }).unwrap();
        std::thread::Builder::new().name("keyboard-hook".into()).spawn(move || {
            let tid = AtomicU32::new(0);
            if let Err(e) = win32::run_hook(Box::new(move |vk, down| ptt2.lock().unwrap().on_key(vk, down)), &tid) {
                log!("keyboard hook failed: {e:#}");
                let _ = quit3.send(1);
            }
        }).unwrap();
        live2.idle();
        let combo = title_case(&cfg2.hotkey.combo);
        live2.pill.notice(&format!("Ready · hold {combo} to dictate"), 2.5);
        log!(
            "Ready. Hold [{}] to dictate, tap it to go hands-free{}. Quit from the tray icon.",
            cfg2.hotkey.combo,
            if cfg2.hotkey.toggle.is_empty() { String::new() } else { format!("; [{}] starts and stops hands-free", cfg2.hotkey.toggle) }
        );
    })?;

    let code = quit_rx.recv().unwrap_or(0);
    log!("=== quitting");
    live.tray.stop();
    live.pill.quit();
    std::thread::sleep(Duration::from_millis(100));
    std::process::exit(code)
}

/// --demo-ui: shows the tray icon and steps the pill through every state, about 2 s each, with a
/// fake voice level. No models, no keys, no paste. Quits by itself.
fn demo_ui(cfg: &Config) -> Result<()> {
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let t0 = Instant::now();
    let pill = Overlay::start(
        Box::new(move || 0.02 * (1.0 + (t0.elapsed().as_secs_f32() * 3.0).sin())),
        Box::new(|| true),
        &cfg.feedback.follow,
        cfg.feedback.pill_opacity,
    );
    let tray = Tray::start("wisperclone-rs", vec![Some((Box::new(|| ("wisperclone-rs demo".into(), MF_GRAYED)), None))]);
    let step = |s: f32| std::thread::sleep(Duration::from_secs_f32(s));
    pill.working("Loading models");
    step(2.0);
    tray.set_state(tray::State::Ready, Some("ready"));
    pill.notice("Ready · hold Ctrl+Win to dictate", 2.0);
    step(2.2);
    tray.set_state(tray::State::Recording, Some("listening"));
    sounds::play("start");
    pill.recording("outlook · email");
    step(1.0);
    let words = "Hi Sarah, so the plan is first we finish the data load on Monday, then we run the test migration on Wednesday";
    let w: Vec<&str> = words.split(' ').collect();
    for n in [3, 8, 14, w.len()] {
        pill.live(&w[..n].join(" ")); // voice ticker
        step(0.6);
    }
    pill.locked();
    step(2.0);
    tray.set_state(tray::State::Working, Some("working"));
    sounds::play("stop");
    pill.working("Transcribing");
    step(1.5);
    pill.working("Cleaning up");
    step(1.5);
    pill.done("Hi Sarah, the plan is to finish the data load on Monday and run the test migration on Wednesday.", "ok");
    tray.set_state(tray::State::Ready, Some("ready"));
    step(2.0);
    pill.done("Write a one-page briefing on Kubernetes for a CFO.", "prompt");
    step(2.0);
    pill.done("ollama timed out", "warn");
    step(3.0);
    pill.done("", "empty");
    tray.set_state(tray::State::Paused, Some("paused"));
    step(3.0);
    tray.stop();
    pill.quit();
    step(0.2);
    println!("demo done");
    Ok(())
}
