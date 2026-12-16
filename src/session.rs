//! What happens between the hotkey and the paste. Port of the Python `Dictation` and `Session`
//! classes in app.py, minus history, chimes and the pill (Phase 4).

use crate::asr::Parakeet;
use crate::audio::Recorder;
use crate::cleanup::{CleanInfo, Cleaner, clean_text};
use crate::personal::Personal;
use crate::config::Config;
use crate::context::Target;
use crate::hotkey::Event;
use crate::longform::{LongDictation, LongResult};
use crate::richtext;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// About -46 dB: well under any speech, above digital silence.
const SILENCE_PEAK: f32 = 0.005;

/// The on-screen pill (Phase 4). Phase 2 prints to the console.
pub trait Ui: Send + Sync {
    fn recording(&self, label: &str);
    fn locked(&self);
    fn working(&self, step: &str);
    /// kind: "ok", "prompt", "warn" or "empty".
    fn done(&self, text: &str, kind: &str);
    /// "start" or "stop" sound.
    fn chime(&self, _name: &str) {}
    /// Voice ticker: the raw words heard so far, while recording.
    fn live(&self, _text: &str) {}
}

/// Voice ticker timing: how often to re-read, and how much recent audio each read covers.
const LIVE_EVERY: std::time::Duration = std::time::Duration::from_millis(350);
const LIVE_WINDOW_S: usize = 12;

/// Re-transcribes the tail of the recording while the speaker talks and shows it in the pill.
/// Parakeet takes well under 0.1 s for 12 s of audio on a fast GPU; on a slow one the loop backs off
/// so it never takes more than about a third of the time. Stops when `stop` is set.
fn live_ticker(rec: Arc<Recorder>, dictation: Arc<Dictation>, ui: Arc<dyn Ui>, stop: Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::Ordering;
    let rate = 16000;
    let mut last_n = 0;
    let mut wait = LIVE_EVERY;
    loop {
        std::thread::sleep(wait);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let n = rec.samples_recorded();
        if n < rate / 2 || n == last_n {
            continue;
        }
        last_n = n;
        let start = n.saturating_sub(LIVE_WINDOW_S * rate);
        let audio = rec.audio_since(start);
        let t = Instant::now();
        let Ok(text) = dictation.transcribe(&audio) else { continue };
        wait = LIVE_EVERY.max(t.elapsed() * 3);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // A window that starts mid-recording likely cuts its first word in half: drop it.
        let text = if start > 0 { text.split_once(' ').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text };
        if !text.trim().is_empty() {
            ui.live(text.trim());
        }
    }
}

/// Where the text goes. The real one is the clipboard plus Ctrl+V; tests record calls.
pub trait Output: Send + Sync {
    fn set_clipboard(&self, text: &str, html: Option<&str>) -> Result<()>;
    fn paste(&self) -> Result<()>;
}

pub struct SystemOutput;
impl Output for SystemOutput {
    fn set_clipboard(&self, text: &str, html: Option<&str>) -> Result<()> {
        crate::win32::set_clipboard_text(text, html)
    }
    fn paste(&self) -> Result<()> {
        crate::win32::send_paste()
    }
}

/// Renders the newest dictations, newest first, as readable text (Python write_history_view).
pub fn write_history_view(history: &std::path::Path, last: usize) -> std::io::Result<PathBuf> {
    let text = std::fs::read_to_string(history).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let lines = &lines[lines.len().saturating_sub(last)..];
    let mut out = vec![
        format!("Budgie history: last {} dictations, newest first", lines.len()),
        format!("(full record: {})", history.display()),
        String::new(),
    ];
    for line in lines.iter().rev() {
        let Ok(r) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let kind = if s("kind").is_empty() { "raw".to_string() } else { s("kind") };
        out.push(format!("[{}]  {}  |  {kind}  |  {} ms", s("time"), s("app"), r["total_ms"]));
        out.push(format!("  heard: {}", s("raw")));
        let t = s("text");
        for l in if t.is_empty() { vec!["(nothing)".to_string()] } else { t.lines().map(String::from).collect() } {
            out.push(format!("  {l}"));
        }
        out.push(String::new());
    }
    let view = history.with_file_name("history.txt");
    std::fs::write(&view, out.join("\r\n"))?;
    Ok(view)
}

pub struct ConsoleUi;
impl Ui for ConsoleUi {
    fn recording(&self, label: &str) {
        crate::log!("[listening] {label}");
    }
    fn locked(&self) {
        crate::log!("[hands-free]");
    }
    fn working(&self, step: &str) {
        crate::log!("[{step}]");
    }
    fn done(&self, text: &str, kind: &str) {
        crate::log!("[{kind}] {}", if text.is_empty() { "(nothing heard)" } else { text });
    }
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Record {
    pub time: String,
    pub app: String,
    pub style: String,
    pub audio_s: f64,
    pub asr_ms: u64,
    pub raw: String,
    pub text: String,
    pub kind: String,
    pub pieces: usize,
    pub cleanup_ms: u64,
    pub last_piece_ms: u64,
    pub cleanup_error: Option<String>,
    pub cleanup_rejected: Option<String>,
    pub terms_matched: Vec<String>,
    pub rich: bool,
    pub total_ms: u64,
}

/// Models and delivery: speech recognition, cleanup, clipboard and paste.
pub struct Dictation {
    pub cfg: Config,
    asr: Mutex<Parakeet>,
    pub cleaner: Option<Cleaner>,
    pub personal: Personal,
    /// Speech recognition and the cleanup model share one graphics card. Run together they each slow
    /// down enough that a long-dictation piece hit its time limit (Python: 2.6 s alone, over 6 s
    /// together), so they take turns.
    gpu: Mutex<()>,
    pub output: Arc<dyn Output>,
    pub recovery_dir: PathBuf,
    /// JSON lines, one per dictation; None = keep no history.
    pub history: Option<PathBuf>,
}

impl Dictation {
    pub fn new(cfg: Config, asr: Parakeet, cleaner: Option<Cleaner>, personal: Personal, output: Arc<dyn Output>, recovery_dir: PathBuf) -> Self {
        let history = (!cfg.output.history_file.is_empty()).then(|| crate::runtime::data_dir().join("history.jsonl"));
        Self { cfg, asr: Mutex::new(asr), cleaner, personal, gpu: Mutex::new(()), output, recovery_dir, history }
    }

    /// At sign-in Ollama may still be starting: keep trying so the first dictation does not pay the load.
    pub fn warm_cleanup(&self) {
        let Some(c) = &self.cleaner else { return };
        for attempt in 0..40 {
            let t = Instant::now();
            match c.warm_up() {
                Ok(()) => {
                    crate::log!("Ollama {} loaded in {:.1}s", self.cfg.cleanup.model, t.elapsed().as_secs_f64());
                    return;
                }
                Err(e) => {
                    if attempt == 0 {
                        crate::log!("Ollama not ready ({e:#}); retrying. Raw transcripts are pasted until it is.");
                    }
                    std::thread::sleep(std::time::Duration::from_secs(15));
                }
            }
        }
    }

    pub fn transcribe(&self, audio: &[f32]) -> Result<String> {
        // Fed silence, the speech model can invent a word ("Yeah."): no sound means nothing heard.
        let peak = audio.iter().fold(0f32, |m, x| m.max(x.abs()));
        if audio.len() < 16000 / 4 || peak < SILENCE_PEAK {
            return Ok(String::new());
        }
        let _gpu = self.gpu.lock().unwrap();
        self.asr.lock().unwrap().transcribe(audio)
    }

    /// Model cleanup plus the deterministic passes.
    pub fn clean(&self, raw: &str, target: &Target, force_text: bool, progress: &dyn Fn(&str)) -> (String, CleanInfo) {
        let c = &self.cfg.cleanup;
        clean_text(self.cleaner.as_ref(), &self.personal, c.skip_below_words, &c.polish, raw, target, force_text, &self.gpu, progress)
    }

    /// One piece of a long dictation. A timeout or rejected output is an error, so the piece keeps
    /// its raw text AND the error reaches the pill (Python 531f5d6 fix).
    pub fn clean_piece(&self, raw: &str, target: &Target) -> Result<String> {
        let (text, info) = self.clean(raw, target, true, &|_| {});
        if let Some(e) = info.error {
            anyhow::bail!(e);
        }
        if info.rejected.is_some() {
            anyhow::bail!("cleaned text failed the length check, raw text kept");
        }
        Ok(text)
    }

    fn record(target: &Target, audio: &[f32]) -> Record {
        Record {
            time: crate::runtime::now_iso(),
            app: target.exe.clone(),
            style: target.style_name.clone(),
            audio_s: (audio.len() as f64 / 16000.0 * 100.0).round() / 100.0,
            kind: "text".into(),
            ..Default::default()
        }
    }

    pub fn process(&self, audio: &[f32], target: &Target, paste: bool, progress: &dyn Fn(&str)) -> Result<Record> {
        let t0 = Instant::now();
        let mut rec = Self::record(target, audio);
        rec.raw = self.transcribe(audio)?;
        rec.asr_ms = t0.elapsed().as_millis() as u64;
        let (text, info) = self.clean(&rec.raw, target, false, progress);
        if let Some(k) = info.kind {
            rec.kind = k;
        }
        rec.cleanup_ms = info.ms;
        rec.cleanup_error = info.error;
        rec.cleanup_rejected = info.rejected;
        rec.terms_matched = info.terms_matched;
        self.deliver(text, target, rec, paste, t0)
    }

    pub fn process_long(&self, result: &LongResult, audio: &[f32], target: &Target, paste: bool) -> Result<Record> {
        let t0 = Instant::now();
        let mut rec = Self::record(target, audio);
        let p = &result.pieces;
        rec.pieces = p.len();
        rec.asr_ms = p.iter().map(|x| x.asr_ms).sum();
        rec.cleanup_ms = p.iter().map(|x| x.clean_ms).sum();
        rec.raw = result.raw();
        rec.last_piece_ms = p.last().map(|x| x.asr_ms + x.clean_ms).unwrap_or(0);
        let errors: Vec<&str> = p.iter().filter_map(|x| x.error.as_deref()).collect();
        if !errors.is_empty() {
            rec.cleanup_error = Some(errors.join("; "));
        }
        self.deliver(result.text(), target, rec, paste, t0)
    }

    fn deliver(&self, text: String, target: &Target, mut rec: Record, paste: bool, t0: Instant) -> Result<Record> {
        if !text.is_empty() {
            let o = &self.cfg.output;
            let multiline = richtext::is_multiline(&text);
            let out = if multiline || !o.append_space { text.clone() } else { format!("{text} ") };
            rec.rich = multiline && rec.kind == "text" && o.rich_paste_styles.contains(&target.style_name);
            let html = rec.rich.then(|| richtext::to_html(&text));
            self.output.set_clipboard(&out, html.as_deref())?;
            if paste {
                self.output.paste()?;
            }
        }
        rec.text = text;
        rec.total_ms = t0.elapsed().as_millis() as u64;
        if let Some(h) = &self.history {
            let line = serde_json::to_string(&rec).unwrap_or_default();
            let _ = std::fs::create_dir_all(h.parent().unwrap());
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(h) {
                use std::io::Write;
                let _ = writeln!(f, "{line}");
            }
        }
        Ok(rec)
    }

    pub fn long_dictation(self: &Arc<Self>, rec: Arc<Recorder>, target: Target) -> Arc<LongDictation> {
        let (d1, d2) = (self.clone(), self.clone());
        LongDictation::new(
            rec,
            Arc::new(move |a: &[f32]| d1.transcribe(a)),
            Arc::new(move |raw: &str| d2.clean_piece(raw, &target)),
            self.recovery_dir.clone(),
        )
    }
}

type Job = (Vec<f32>, Target, Option<Arc<LongDictation>>);

/// Start and stop the recording, run long dictations while you talk, and process each finished
/// recording in order. Kept apart from the live loop so a test can drive the real path.
pub struct Session {
    pub rec: Arc<Recorder>,
    pub ui: Arc<dyn Ui>,
    pub dictation: Arc<Dictation>,
    resolve: Box<dyn Fn() -> Target + Send + Sync>,
    jobs: Sender<Job>,
    state: Mutex<Option<(Target, Arc<LongDictation>)>>,
    /// Stop flag of the running voice ticker, if any.
    live: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub last: Mutex<Option<Record>>,
    pub errors: Mutex<Vec<String>>,
}

impl Session {
    pub fn new(
        rec: Arc<Recorder>,
        ui: Arc<dyn Ui>,
        dictation: Arc<Dictation>,
        resolve: Box<dyn Fn() -> Target + Send + Sync>,
    ) -> (Arc<Self>, Receiver<Job>) {
        let (jobs, rx) = channel();
        let s = Arc::new(Self {
            rec, ui, dictation, resolve, jobs,
            state: Mutex::new(None), live: Mutex::new(None), last: Mutex::new(None), errors: Mutex::new(vec![]),
        });
        (s, rx)
    }

    pub fn on_event(&self, e: Event) {
        match e {
            Event::Start => self.on_start(),
            Event::Stop => self.on_stop(),
            Event::Lock => self.ui.locked(),
        }
    }

    pub fn on_start(&self) {
        let target = (self.resolve)();
        self.rec.start();
        let long = self.dictation.long_dictation(self.rec.clone(), target.clone());
        long.start(); // works through long recordings while you talk
        self.ui.recording(&target.label());
        self.ui.chime("start");
        *self.state.lock().unwrap() = Some((target, long));
        if self.dictation.cfg.feedback.live_text {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            if let Some(old) = self.live.lock().unwrap().replace(stop.clone()) {
                old.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            let (rec, dictation, ui) = (self.rec.clone(), self.dictation.clone(), self.ui.clone());
            let _ = std::thread::Builder::new().name("live-text".into()).spawn(move || live_ticker(rec, dictation, ui, stop));
        }
    }

    pub fn on_stop(&self) {
        // Stop the ticker first, so the final transcription does not wait behind another preview.
        if let Some(stop) = self.live.lock().unwrap().take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let audio = self.rec.stop();
        self.ui.working("Transcribing");
        self.ui.chime("stop");
        let (target, long) = match self.state.lock().unwrap().take() {
            Some((t, l)) => (t, Some(l)),
            None => ((self.resolve)(), None),
        };
        let _ = self.jobs.send((audio, target, long));
    }

    /// Processes recordings in order. Run on its own thread.
    pub fn run_worker(&self, rx: Receiver<Job>) {
        while let Ok((audio, target, long)) = rx.recv() {
            self.handle(&audio, &target, long);
        }
    }

    fn handle(&self, audio: &[f32], target: &Target, long: Option<Arc<LongDictation>>) {
        let paste = self.dictation.cfg.output.paste;
        let t_job = Instant::now();
        let pieces = long.and_then(|l| l.finish(audio));
        let r = match &pieces {
            Some(p) => self.dictation.process_long(p, audio, target, paste),
            None => self.dictation.process(audio, target, paste, &|step| self.ui.working(step)),
        };
        match r {
            Ok(r) => {
                *self.last.lock().unwrap() = Some(r.clone()); // before done(): a test waits on done()
                crate::log!(
                    "[{} | {}] {}s audio, asr {} ms, cleanup {} ms, total {} ms{}",
                    target.style_name, target.exe, r.audio_s, r.asr_ms, r.cleanup_ms, r.total_ms,
                    if r.pieces > 0 { format!(", {} pieces, wait after stop {} ms", r.pieces, t_job.elapsed().as_millis()) } else { String::new() }
                );
                if r.text.is_empty() {
                    self.ui.done("", "empty");
                } else if r.cleanup_error.is_some() || r.cleanup_rejected.is_some() {
                    crate::log!("    (cleanup skipped: {})", r.cleanup_error.as_deref().unwrap_or("output rejected"));
                    self.ui.done(&r.text, "warn");
                } else {
                    self.ui.done(&r.text, if r.kind == "prompt" { "prompt" } else { "ok" });
                }
            }
            Err(e) => {
                self.errors.lock().unwrap().push(format!("{e:#}"));
                crate::log!("error: {e:#}");
                self.ui.done(&format!("{e:#}"), "warn");
            }
        }
    }
}
