//! Log-mel front end matching NeMo's AudioToMelSpectrogramPreprocessor (inference),
//! ported line for line from the Python `MelFrontEnd` in wisperclone/asr.py.

use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const SAMPLE_RATE: usize = 16000;
pub const N_FFT: usize = 512;
const WIN_LENGTH: usize = 400;
pub const HOP_LENGTH: usize = 160;
const PREEMPH: f32 = 0.97;
const LOG_GUARD: f32 = 5.960_464_5e-8; // 2^-24
const N_BINS: usize = N_FFT / 2 + 1;

fn hz_to_mel(f: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_mel = 1000.0 / f_sp;
    let logstep = 6.4f64.ln() / 27.0;
    if f >= 1000.0 { min_log_mel + (f.max(1e-10) / 1000.0).ln() / logstep } else { f / f_sp }
}

fn mel_to_hz(m: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_mel = 1000.0 / f_sp;
    let logstep = 6.4f64.ln() / 27.0;
    if m >= min_log_mel { 1000.0 * (logstep * (m - min_log_mel)).exp() } else { f_sp * m }
}

/// Slaney-normalised triangular filters, row-major (n_mels, N_BINS).
fn mel_filterbank(n_mels: usize) -> Vec<f32> {
    let sr = SAMPLE_RATE as f64;
    let fft_freqs: Vec<f64> = (0..N_BINS).map(|i| i as f64 * (sr / 2.0) / (N_BINS - 1) as f64).collect();
    let (lo, hi) = (hz_to_mel(0.0), hz_to_mel(sr / 2.0));
    let pts: Vec<f64> = (0..n_mels + 2)
        .map(|i| mel_to_hz(lo + (hi - lo) * i as f64 / (n_mels + 1) as f64))
        .collect();
    let mut w = vec![0f32; n_mels * N_BINS];
    for m in 0..n_mels {
        let enorm = 2.0 / (pts[m + 2] - pts[m]);
        for (k, &f) in fft_freqs.iter().enumerate() {
            let lower = -(pts[m] - f) / (pts[m + 1] - pts[m]);
            let upper = (pts[m + 2] - f) / (pts[m + 2] - pts[m + 1]);
            w[m * N_BINS + k] = (0f64.max(lower.min(upper)) * enorm) as f32;
        }
    }
    w
}

pub struct MelFrontEnd {
    pub n_mels: usize,
    fb: Vec<f32>,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f64>>,
}

impl MelFrontEnd {
    pub fn new(n_mels: usize) -> Self {
        // torch.hann_window(400, periodic=False) == np.hanning(400), centred in n_fft.
        let mut window = vec![0f32; N_FFT];
        let pad = (N_FFT - WIN_LENGTH) / 2;
        for n in 0..WIN_LENGTH {
            let v = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (WIN_LENGTH - 1) as f64).cos();
            window[pad + n] = v as f32;
        }
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(N_FFT);
        Self { n_mels, fb: mel_filterbank(n_mels), window, fft }
    }

    /// Returns features row-major (n_mels, n_frames) and n_frames.
    pub fn compute(&self, audio: &[f32]) -> (Vec<f32>, usize) {
        let n_frames = (audio.len() / HOP_LENGTH).max(1);
        let half = N_FFT / 2;
        let mut x = vec![0f32; audio.len() + N_FFT];
        if !audio.is_empty() {
            x[half] = audio[0];
            for i in 1..audio.len() {
                x[half + i] = audio[i] - PREEMPH * audio[i - 1];
            }
        }
        let mut mel = vec![0f32; self.n_mels * n_frames];
        let mut inbuf = self.fft.make_input_vec();
        let mut spec = self.fft.make_output_vec();
        let mut power = [0f32; N_BINS];
        for t in 0..n_frames {
            let start = t * HOP_LENGTH;
            for k in 0..N_FFT {
                inbuf[k] = (x[start + k] * self.window[k]) as f64;
            }
            self.fft.process(&mut inbuf, &mut spec).expect("fft");
            for (p, c) in power.iter_mut().zip(spec.iter()) {
                *p = c.norm_sqr() as f32;
            }
            for m in 0..self.n_mels {
                let row = &self.fb[m * N_BINS..(m + 1) * N_BINS];
                let s: f32 = row.iter().zip(power.iter()).map(|(a, b)| a * b).sum();
                mel[m * n_frames + t] = (s + LOG_GUARD).ln();
            }
        }
        for m in 0..self.n_mels {
            let row = &mut mel[m * n_frames..(m + 1) * n_frames];
            let mean = row.iter().map(|&v| v as f64).sum::<f64>() / n_frames as f64;
            let std = if n_frames > 1 {
                (row.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / (n_frames - 1) as f64).sqrt()
            } else {
                0.0
            };
            for v in row.iter_mut() {
                *v = ((*v as f64 - mean) / (std + 1e-5)) as f32;
            }
        }
        (mel, n_frames)
    }
}
