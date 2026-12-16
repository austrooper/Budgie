//! Long dictations: transcribe (and, from Phase 3, clean) in pieces while the speaker is still talking.
//! Port of longform.py. Every second the cutter checks what has been recorded since the last cut;
//! past MIN_PIECE (+2 s) it cuts at the quietest moment between MIN_PIECE and MAX_PIECE.
//! Pieces are saved to a recovery file as they finish. Short dictations never cut and use the normal path.

use crate::audio::Recorder;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RATE: usize = 16000;
const MIN_PIECE: f64 = 25.0;
const MAX_PIECE: f64 = 45.0;
const WINDOW: f64 = 0.25;
const CONTINUES: [&str; 10] = ["and", "but", "or", "so", "because", "which", "that", "then", "until", "while"];

pub type TranscribeFn = Arc<dyn Fn(&[f32]) -> Result<String> + Send + Sync>;
pub type CleanFn = Arc<dyn Fn(&str) -> Result<String> + Send + Sync>;

#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub raw: String,
    pub text: String,
    pub asr_ms: u64,
    pub clean_ms: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LongResult {
    pub pieces: Vec<Piece>,
}

fn continues(t: &str) -> bool {
    let word: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    CONTINUES.contains(&word.to_lowercase().as_str())
}

fn lower_first(t: &str) -> String {
    let mut c = t.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

impl LongResult {
    pub fn raw(&self) -> String {
        self.pieces.iter().filter(|p| !p.raw.is_empty()).map(|p| p.raw.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// A boundary becomes a paragraph break only when the previous piece ended a sentence and the
    /// next does not continue it ("And...", "but..."); otherwise the pieces run on.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for p in &self.pieces {
            let mut t = p.text.trim().to_string();
            if t.is_empty() {
                continue;
            }
            if out.is_empty() {
                out = t;
                continue;
            }
            let last = out.trim_end().chars().last();
            let ends = matches!(last, Some('.' | '!' | '?' | ':'));
            if ends && !continues(&t) {
                out += "\n\n";
                out += &t;
            } else {
                if continues(&t) && last == Some('.') {
                    out = out.trim_end().to_string();
                    out.pop();
                    out.push(',');
                    t = lower_first(&t);
                } else if t.chars().next().is_some_and(|c| c.is_uppercase())
                    && !ends
                    && !t.split_whitespace().next().is_some_and(is_upper_word)
                {
                    t = lower_first(&t); // mid-sentence cut: continue in lower case
                }
                out += " ";
                out += &t;
            }
        }
        out
    }
}

/// Python str.isupper(): has a cased character and no lower-case ones.
fn is_upper_word(w: &str) -> bool {
    w.chars().any(|c| c.is_alphabetic()) && !w.chars().any(|c| c.is_lowercase())
}

/// Sample index of the quietest WINDOW between lo and hi seconds into `audio`.
pub fn quietest_cut(audio: &[f32], lo: f64, hi: f64) -> usize {
    let w = (WINDOW * RATE as f64) as usize;
    let a = (lo * RATE as f64) as usize;
    let b = audio.len().min((hi * RATE as f64) as usize);
    if b < a + w {
        return b;
    }
    let n = (b - a) / w;
    let mut best = (f64::MAX, 0usize);
    for i in 0..n {
        let s = &audio[a + i * w..a + (i + 1) * w];
        let e = s.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / w as f64;
        if e < best.0 {
            best = (e, i);
        }
    }
    a + best.1 * w + w / 2
}

struct Shared {
    result: Mutex<LongResult>,
    cut: Mutex<usize>,
    stop: (Mutex<bool>, Condvar),
    recovery: Mutex<Option<PathBuf>>,
}

pub struct LongDictation {
    recorder: Arc<Recorder>,
    transcribe: TranscribeFn,
    clean: CleanFn,
    recovery_dir: PathBuf,
    shared: Arc<Shared>,
    workers: Mutex<Option<(JoinHandle<()>, JoinHandle<()>, Sender<Option<usize>>)>>,
}

impl LongDictation {
    pub fn new(recorder: Arc<Recorder>, transcribe: TranscribeFn, clean: CleanFn, recovery_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            recorder, transcribe, clean, recovery_dir,
            shared: Arc::new(Shared {
                result: Mutex::new(LongResult::default()),
                cut: Mutex::new(0),
                stop: (Mutex::new(false), Condvar::new()),
                recovery: Mutex::new(None),
            }),
            workers: Mutex::new(None),
        })
    }

    pub fn start(self: &Arc<Self>) {
        *self.shared.stop.0.lock().unwrap() = false;
        *self.shared.result.lock().unwrap() = LongResult::default();
        *self.shared.cut.lock().unwrap() = 0;
        *self.shared.recovery.lock().unwrap() = None;
        let (tx, rx) = channel::<Option<usize>>();
        let me = self.clone();
        let tx2 = tx.clone();
        let cutter = std::thread::Builder::new().name("long-cutter".into()).spawn(move || me.cut_loop(&tx2)).unwrap();
        let me = self.clone();
        let cleaner = std::thread::Builder::new()
            .name("long-cleaner".into())
            .spawn(move || {
                while let Ok(Some(i)) = rx.recv() {
                    me.clean_piece(i);
                }
            })
            .unwrap();
        *self.workers.lock().unwrap() = Some((cutter, cleaner, tx));
    }

    /// Called with the full recording after stop. None if no piece was cut (use the normal path).
    pub fn finish(&self, audio: &[f32]) -> Option<LongResult> {
        let (cutter, cleaner, tx) = self.workers.lock().unwrap().take()?;
        {
            let (m, cv) = &self.shared.stop;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let _ = cutter.join();
        let cut = *self.shared.cut.lock().unwrap();
        let had = !self.shared.result.lock().unwrap().pieces.is_empty();
        if had && audio.len().saturating_sub(cut) > RATE / 2 {
            self.piece(&audio[cut..], cut, audio.len(), &tx);
        }
        let _ = tx.send(None);
        let _ = cleaner.join();
        had.then(|| self.shared.result.lock().unwrap().clone())
    }

    fn cut_loop(&self, tx: &Sender<Option<usize>>) {
        loop {
            {
                let (m, cv) = &self.shared.stop;
                let g = cv.wait_timeout_while(m.lock().unwrap(), Duration::from_secs(1), |s| !*s).unwrap().0;
                if *g {
                    return;
                }
            }
            let cut = *self.shared.cut.lock().unwrap();
            let pending = self.recorder.samples_recorded().saturating_sub(cut) as f64 / RATE as f64;
            if pending < MIN_PIECE + 2.0 {
                continue;
            }
            let audio = self.recorder.audio_since(cut);
            let end = quietest_cut(&audio, MIN_PIECE, MAX_PIECE.min(audio.len() as f64 / RATE as f64 - 1.0));
            self.piece(&audio[..end], cut, cut + end, tx);
            *self.shared.cut.lock().unwrap() += end;
        }
    }

    fn piece(&self, audio: &[f32], start: usize, end: usize, tx: &Sender<Option<usize>>) {
        let mut p = Piece { start, end, ..Default::default() };
        let t = Instant::now();
        match (self.transcribe)(audio) {
            Ok(raw) => p.raw = raw,
            Err(e) => p.error = Some(format!("transcribe: {e:#}")),
        }
        p.asr_ms = t.elapsed().as_millis() as u64;
        let i = {
            let mut r = self.shared.result.lock().unwrap();
            r.pieces.push(p);
            r.pieces.len() - 1
        };
        let _ = tx.send(Some(i));
    }

    fn clean_piece(&self, i: usize) {
        let raw = self.shared.result.lock().unwrap().pieces[i].raw.clone();
        let t = Instant::now();
        let (text, err) = if raw.is_empty() {
            (String::new(), None)
        } else {
            match (self.clean)(&raw) {
                Ok(t) => (t, None),
                Err(e) => (raw.clone(), Some(format!("clean: {e:#}"))), // never lose the words
            }
        };
        {
            let mut r = self.shared.result.lock().unwrap();
            let p = &mut r.pieces[i];
            p.text = text;
            if err.is_some() {
                p.error = err;
            }
            p.clean_ms = t.elapsed().as_millis() as u64;
        }
        self.save_recovery();
    }

    fn save_recovery(&self) {
        let res = (|| -> std::io::Result<()> {
            let mut rec = self.shared.recovery.lock().unwrap();
            if rec.is_none() {
                std::fs::create_dir_all(&self.recovery_dir)?;
                let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                *rec = Some(self.recovery_dir.join(format!("dictation-{stamp}.txt")));
            }
            let text = self.shared.result.lock().unwrap().text();
            std::fs::write(rec.as_ref().unwrap(), text + "\n")
        })();
        if let Err(e) = res {
            crate::log!("recovery save failed: {e}");
        }
    }
}
