//! Parakeet TDT on ONNX Runtime: encoder on CUDA, decoder/joint on CPU, greedy TDT decoding.
//! Port of the Python `Parakeet` class in wisperclone/asr.py.

use crate::mel::{MelFrontEnd, SAMPLE_RATE};
use anyhow::{Context, Result};
use ort::ep::{cuda::ConvAlgorithmSearch, ArenaExtendStrategy, CUDA};
use ort::environment::Environment;
use ort::session::{RunOptions, Session};
use ort::value::Tensor;
use std::path::Path;

const MAX_TOKENS_PER_STEP: usize = 10;
const BUCKET_FRAMES: usize = 200;
const WARM_SECONDS: usize = 30;
/// 30 s: longer clips hand their GPU working memory back afterwards (see `shrink_opts`).
const SHRINK_AFTER_FRAMES: usize = 3000;
const STATE_LAYERS: usize = 2;
const STATE_DIM: usize = 640;

pub struct Parakeet {
    encoder: Session,
    decoder: Session,
    vocab: Vec<String>,
    blank: usize,
    pub front: MelFrontEnd,
    /// Plain runs, for short clips: they keep their GPU working memory (shrinking after every run
    /// costs 0.05-0.2 s each time).
    encoder_opts: RunOptions,
    /// After a clip over 30 s, give the working memory back. Without it the arena keeps its
    /// high-water mark (the longest clip so far) for the life of the process, and on a shared 12 GB
    /// card that pushed the encoder's memory out to system RAM (3-4 s per clip).
    shrink_opts: RunOptions,
}

impl Parakeet {
    pub fn new(env: &Environment, model_dir: &Path, cuda: bool) -> Result<Self> {
        let mut eb = Session::builder(env)?;
        if cuda {
            eb = eb.with_execution_providers([CUDA::default()
                .with_conv1d_pad_to_nc1d(true)
                .with_conv_algorithm_search(ConvAlgorithmSearch::Exhaustive)
                .with_conv_max_workspace(false)
                .with_arena_extend_strategy(ArenaExtendStrategy::SameAsRequested)
                .build()
                .error_on_failure()])
                .map_err(|e| anyhow::anyhow!("cuda provider: {e}"))?;
        }
        let encoder = eb.commit_from_file(model_dir.join("encoder-model.onnx"))?;
        let decoder = Session::builder(env)?.commit_from_file(model_dir.join("decoder_joint-model.onnx"))?;
        let text = std::fs::read_to_string(model_dir.join("vocab.txt"))?;
        let mut pairs: Vec<(usize, String)> = Vec::new();
        for line in text.lines() {
            let (tok, i) = line.rsplit_once(' ').context("bad vocab line")?;
            pairs.push((i.parse()?, tok.to_string()));
        }
        let blank = pairs.iter().map(|p| p.0).max().context("empty vocab")?;
        let mut vocab = vec![String::new(); blank + 1];
        for (i, t) in pairs {
            vocab[i] = t;
        }
        let encoder_opts = RunOptions::new()?;
        let mut shrink_opts = RunOptions::new()?;
        if cuda && std::env::var_os("WC_NO_SHRINK").is_none() {
            shrink_opts.set("memory.enable_memory_arena_shrinkage", "gpu:0")?;
        }
        Ok(Self { encoder, decoder, vocab, blank, front: MelFrontEnd::new(128), encoder_opts, shrink_opts })
    }

    pub fn warm_up(&mut self) -> Result<()> {
        let mut seed: u32 = 1;
        for secs in (1..=WARM_SECONDS).step_by(2) {
            let audio: Vec<f32> = (0..SAMPLE_RATE * secs)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.02
                })
                .collect();
            self.transcribe(&audio)?;
        }
        Ok(())
    }

    pub fn transcribe(&mut self, audio: &[f32]) -> Result<String> {
        if audio.len() < SAMPLE_RATE / 10 {
            return Ok(String::new());
        }
        let prof = std::env::var_os("WC_PROFILE").is_some();
        let t0 = std::time::Instant::now();
        let (feats, n) = self.front.compute(audio);
        let t_front = t0.elapsed();
        let n_mels = self.front.n_mels;
        let padded = n.div_ceil(BUCKET_FRAMES) * BUCKET_FRAMES;
        let mut buf = vec![0f32; n_mels * padded];
        for m in 0..n_mels {
            buf[m * padded..m * padded + n].copy_from_slice(&feats[m * n..(m + 1) * n]);
        }
        let out = self.encoder.run_with_options(
            ort::inputs![
                "audio_signal" => Tensor::from_array(([1usize, n_mels, padded], buf))?,
                "length" => Tensor::from_array(([1usize], vec![n as i64]))?,
            ],
            if n > SHRINK_AFTER_FRAMES { &self.shrink_opts } else { &self.encoder_opts },
        )?;
        let (shape, enc) = out["outputs"].try_extract_tensor::<f32>()?;
        let (d, t_all) = (shape[1] as usize, shape[2] as usize);
        let (_, lens) = out["encoded_lengths"].try_extract_tensor::<i64>()?;
        let t_len = lens[0] as usize;
        // (1, D, T) -> frames of D
        let frames: Vec<Vec<f32>> = (0..t_len).map(|t| (0..d).map(|k| enc[k * t_all + t]).collect()).collect();
        drop(out);
        let t_enc = t0.elapsed();
        let text = self.decode(&frames)?;
        if prof {
            eprintln!("  front {:.3}s enc {:.3}s dec {:.3}s ({} frames)", t_front.as_secs_f64(), (t_enc - t_front).as_secs_f64(), (t0.elapsed() - t_enc).as_secs_f64(), t_len);
        }
        Ok(text)
    }

    fn decode(&mut self, enc: &[Vec<f32>]) -> Result<String> {
        let vs = self.blank + 1;
        let sshape = [STATE_LAYERS, 1, STATE_DIM];
        let mut s1 = vec![0f32; STATE_LAYERS * STATE_DIM];
        let mut s2 = s1.clone();
        let mut tokens: Vec<usize> = Vec::new();
        let (mut t, mut emitted) = (0usize, 0usize);
        while t < enc.len() {
            let target = *tokens.last().unwrap_or(&self.blank) as i32;
            let out = self.decoder.run(ort::inputs![
                "encoder_outputs" => Tensor::from_array(([1usize, enc[t].len(), 1], enc[t].clone()))?,
                "targets" => Tensor::from_array(([1usize, 1], vec![target]))?,
                "target_length" => Tensor::from_array(([1usize], vec![1i32]))?,
                "input_states_1" => Tensor::from_array((sshape, s1.clone()))?,
                "input_states_2" => Tensor::from_array((sshape, s2.clone()))?,
            ])?;
            let (_, logits) = out["outputs"].try_extract_tensor::<f32>()?;
            let token = argmax(&logits[..vs]);
            let step = argmax(&logits[vs..]);
            if token != self.blank {
                s1 = out["output_states_1"].try_extract_tensor::<f32>()?.1.to_vec();
                s2 = out["output_states_2"].try_extract_tensor::<f32>()?.1.to_vec();
                tokens.push(token);
                emitted += 1;
            }
            if step > 0 {
                t += step;
                emitted = 0;
            } else if token == self.blank || emitted == MAX_TOKENS_PER_STEP {
                t += 1;
                emitted = 0;
            }
        }
        let s: String = tokens.iter().map(|&i| self.vocab[i].as_str()).collect();
        Ok(s.replace('\u{2581}', " ").trim().to_string())
    }
}

fn argmax(v: &[f32]) -> usize {
    // First maximum, as numpy argmax.
    let mut best = 0;
    for (i, &x) in v.iter().enumerate() {
        if x > v[best] {
            best = i;
        }
    }
    best
}
