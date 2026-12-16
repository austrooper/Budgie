//! Soft start/stop chimes, synthesised in code (no sound files). Port of sounds.py.
//! Two short bell-like notes: sine plus a touch of overtone, 4 ms fade-in, exponential fade-out,
//! quiet. "start" rises (E5 -> B5), "stop" falls. Played asynchronously from memory.

use std::sync::OnceLock;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const RATE: usize = 44100;
const VOLUME: f64 = 0.22;

fn render(notes: &[(f64, f64)]) -> Vec<u8> {
    let note_len = (RATE as f64 * 0.28) as usize;
    let total = (RATE as f64 * (notes.iter().map(|n| n.1).fold(0.0, f64::max) + 0.3)) as usize;
    let mut out = vec![0f64; total];
    for &(f, off) in notes {
        let i0 = (off * RATE as f64) as usize;
        for k in 0..note_len.min(total - i0) {
            let t = k as f64 / RATE as f64;
            let w = 2.0 * std::f64::consts::PI * f * t;
            let tone = w.sin() + 0.18 * (2.0 * w).sin() + 0.05 * (3.0 * w).sin();
            out[i0 + k] += tone * (t / 0.004).min(1.0) * (-t / 0.075).exp();
        }
    }
    let peak = out.iter().fold(0f64, |m, x| m.max(x.abs()));
    let pcm: Vec<i16> = out.iter().map(|x| (x / peak * VOLUME * 32767.0) as i16).collect();
    let data_len = pcm.len() * 2;
    let mut wav = Vec::with_capacity(44 + data_len);
    wav.extend(b"RIFF");
    wav.extend(((36 + data_len) as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes()); // PCM
    wav.extend(1u16.to_le_bytes()); // mono
    wav.extend((RATE as u32).to_le_bytes());
    wav.extend((RATE as u32 * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data_len as u32).to_le_bytes());
    for s in pcm {
        wav.extend(s.to_le_bytes());
    }
    wav
}

static START: OnceLock<Vec<u8>> = OnceLock::new();
static STOP: OnceLock<Vec<u8>> = OnceLock::new();

/// Plays "start" or "stop". The WAV lives in a static, so asynchronous playback from memory is safe.
pub fn play(name: &str) {
    let wav = match name {
        "start" => START.get_or_init(|| render(&[(659.25, 0.0), (987.77, 0.07)])),
        _ => STOP.get_or_init(|| render(&[(987.77, 0.0), (659.25, 0.07)])),
    };
    unsafe { PlaySoundW(wav.as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}
