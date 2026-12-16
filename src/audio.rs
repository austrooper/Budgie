//! Microphone capture at 16 kHz mono. Port of audio.py.
//!
//! The device stream is opened through a `StreamOpener`, so a test can feed WAV audio instead
//! of the microphone. The real opener uses cpal (WASAPI), downmixes to mono and resamples to 16 kHz.

use anyhow::{Context, Result, anyhow};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

pub const SAMPLE_RATE: usize = 16000;
pub const BLOCK: usize = 512; // 32 ms

/// Receives 16 kHz mono blocks.
pub type Sink = Arc<dyn Fn(&[f32]) + Send + Sync>;
/// Keeps a stream alive; dropping it closes the device.
pub type StreamHandle = Box<dyn Send>;
pub type StreamOpener = Arc<dyn Fn(Sink) -> Result<StreamHandle> + Send + Sync>;

struct Buffers {
    recording: bool,
    samples: Vec<f32>,
    pre: VecDeque<Vec<f32>>,
}

pub struct Recorder {
    keep_open: bool,
    pre_blocks: usize,
    bufs: Arc<Mutex<Buffers>>,
    level: Arc<AtomicU32>,
    stream: Mutex<Option<StreamHandle>>, // also serialises open/close
    opener: StreamOpener,
}

impl Recorder {
    pub fn new(opener: StreamOpener, keep_open: bool) -> Result<Self> {
        let r = Self {
            keep_open,
            pre_blocks: (250 * SAMPLE_RATE / 1000 / BLOCK).max(1),
            bufs: Arc::new(Mutex::new(Buffers { recording: false, samples: vec![], pre: VecDeque::new() })),
            level: Arc::new(AtomicU32::new(0)),
            stream: Mutex::new(None),
            opener,
        };
        if keep_open {
            *r.stream.lock().unwrap() = Some(r.open()?);
        }
        Ok(r)
    }

    fn open(&self) -> Result<StreamHandle> {
        let (bufs, level, pre_blocks) = (self.bufs.clone(), self.level.clone(), self.pre_blocks);
        (self.opener)(Arc::new(move |block: &[f32]| {
            let rms = (block.iter().map(|x| x * x).sum::<f32>() / block.len().max(1) as f32).sqrt();
            level.store(rms.to_bits(), Ordering::Relaxed);
            let mut b = bufs.lock().unwrap();
            if b.recording {
                b.samples.extend_from_slice(block);
            } else {
                b.pre.push_back(block.to_vec());
                while b.pre.len() > pre_blocks {
                    b.pre.pop_front();
                }
            }
        }))
    }

    /// Input loudness (RMS of the latest block), for a level meter.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub fn is_recording(&self) -> bool {
        self.bufs.lock().unwrap().recording
    }

    pub fn start(&self) {
        let mut stream = self.stream.lock().unwrap();
        {
            let mut b = self.bufs.lock().unwrap();
            b.samples = if self.keep_open { b.pre.iter().flatten().copied().collect() } else { vec![] };
            b.recording = true;
        }
        if !self.keep_open && stream.is_none() {
            match self.open() {
                Ok(s) => *stream = Some(s),
                Err(e) => crate::log!("microphone could not start: {e:#}"),
            }
        }
    }

    /// Audio recorded so far from sample `start` on, without stopping (for long dictations).
    pub fn audio_since(&self, start: usize) -> Vec<f32> {
        let b = self.bufs.lock().unwrap();
        b.samples.get(start..).map(|s| s.to_vec()).unwrap_or_default()
    }

    pub fn samples_recorded(&self) -> usize {
        self.bufs.lock().unwrap().samples.len()
    }

    pub fn stop(&self) -> Vec<f32> {
        let mut stream = self.stream.lock().unwrap();
        let out = {
            let mut b = self.bufs.lock().unwrap();
            b.recording = false;
            b.pre.clear();
            std::mem::take(&mut b.samples)
        };
        if !self.keep_open {
            stream.take(); // closes the device
        }
        out
    }
}

/// A 16 kHz mono 16-bit WAV as samples in [-1, 1).
pub fn read_wav(p: &std::path::Path) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(p)?;
    let s = r.spec();
    anyhow::ensure!(s.sample_rate == 16000 && s.channels == 1 && s.bits_per_sample == 16, "{p:?}: need 16 kHz mono 16-bit");
    Ok(r.samples::<i16>().map(|x| x.map(|v| v as f32 / 32768.0)).collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------- microphone via cpal

/// Opens the named input device (substring match, case-insensitive; "" or "default" = system default).
pub fn mic_opener(device: &str) -> StreamOpener {
    let device = device.trim().to_lowercase();
    Arc::new(move |sink: Sink| open_mic(&device, sink))
}

pub fn list_devices() -> Result<Vec<String>> {
    use cpal::traits::{DeviceTrait, HostTrait};
    Ok(cpal::default_host().input_devices()?.filter_map(|d| d.name().ok()).collect())
}

fn open_mic(device: &str, sink: Sink) -> Result<StreamHandle> {
    // cpal streams are not Send, so each lives on its own thread until the handle is dropped.
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let device = device.to_string();
    let thread = std::thread::Builder::new().name("microphone".into()).spawn(move || {
        match build_stream(&device, sink) {
            Ok(stream) => {
                let _ = ready_tx.send(Ok(()));
                let _ = stop_rx.recv(); // until the handle is dropped
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        }
    })?;
    ready_rx.recv().map_err(|_| anyhow!("microphone thread ended"))??;
    struct Handle(Option<mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);
    impl Drop for Handle {
        fn drop(&mut self) {
            drop(self.0.take());
            if let Some(t) = self.1.take() {
                let _ = t.join();
            }
        }
    }
    Ok(Box::new(Handle(Some(stop_tx), Some(thread))))
}

fn build_stream(device: &str, sink: Sink) -> Result<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = if device.is_empty() || device == "default" {
        host.default_input_device().context("no default microphone")?
    } else {
        host.input_devices()?
            .find(|d| d.name().map(|n| n.to_lowercase().contains(device)).unwrap_or(false))
            .with_context(|| format!("no microphone matching {device:?}; have: {:?}", list_devices().unwrap_or_default()))?
    };
    let cfg = dev.default_input_config()?;
    let (rate, channels) = (cfg.sample_rate().0 as usize, cfg.channels() as usize);
    let mut conv = Converter::new(rate, sink)?;
    let err = |e| crate::log!("microphone error: {e}");
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_input_stream(
            &cfg.into(),
            move |d: &[f32], _: &_| conv.push(d.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32)),
            err,
            None,
        )?,
        cpal::SampleFormat::I16 => dev.build_input_stream(
            &cfg.into(),
            move |d: &[i16], _: &_| {
                conv.push(d.chunks(channels).map(|f| f.iter().map(|&s| s as f32 / 32768.0).sum::<f32>() / channels as f32))
            },
            err,
            None,
        )?,
        f => anyhow::bail!("unsupported microphone sample format {f:?}"),
    };
    stream.play()?;
    Ok(stream)
}

/// Mono at the device rate -> 16 kHz blocks of BLOCK samples.
struct Converter {
    resampler: Option<rubato::FftFixedIn<f32>>,
    input: Vec<f32>,
    output: Vec<f32>,
    sink: Sink,
}

impl Converter {
    fn new(rate: usize, sink: Sink) -> Result<Self> {
        let resampler = if rate == SAMPLE_RATE { None } else { Some(rubato::FftFixedIn::new(rate, SAMPLE_RATE, 1024, 2, 1)?) };
        Ok(Self { resampler, input: vec![], output: vec![], sink })
    }

    fn push(&mut self, mono: impl Iterator<Item = f32>) {
        use rubato::Resampler;
        match &mut self.resampler {
            None => self.output.extend(mono),
            Some(r) => {
                self.input.extend(mono);
                let need = r.input_frames_next();
                while self.input.len() >= need {
                    let chunk: Vec<f32> = self.input.drain(..need).collect();
                    if let Ok(out) = r.process(&[chunk], None) {
                        self.output.extend_from_slice(&out[0]);
                    }
                }
            }
        }
        while self.output.len() >= BLOCK {
            let block: Vec<f32> = self.output.drain(..BLOCK).collect();
            (self.sink)(&block);
        }
    }
}
