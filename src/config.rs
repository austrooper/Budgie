//! Reads the Python app's config.toml (same file, same meaning). Unknown sections are ignored.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Clone)]
pub struct Config {
    pub hotkey: Hotkey,
    #[serde(default)]
    pub audio: Audio,
    pub asr: Asr,
    #[serde(default)]
    pub output: Output,
    #[serde(default)]
    pub cleanup: Cleanup,
    #[serde(default)]
    pub feedback: Feedback,
    #[serde(default)]
    pub personal: PersonalCfg,
    #[serde(default)]
    pub apps: HashMap<String, String>,
    /// Window-title overrides, checked in file order.
    #[serde(default)]
    pub titles: toml::map::Map<String, toml::Value>,
    #[serde(default)]
    pub styles: HashMap<String, String>,
}

#[derive(Deserialize, Clone)]
pub struct Hotkey {
    pub combo: String,
    #[serde(default = "tap_default")]
    pub tap_seconds: f64,
    #[serde(default)]
    pub toggle: String,
}
fn tap_default() -> f64 {
    0.3
}

#[derive(Deserialize, Clone, Default)]
pub struct Audio {
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub keep_mic_open: bool,
}

#[derive(Deserialize, Clone)]
pub struct Asr {
    pub model_dir: String,
    #[serde(default = "cuda_default")]
    pub device: String,
}
fn cuda_default() -> String {
    "cuda".into()
}

#[derive(Deserialize, Clone)]
pub struct Output {
    #[serde(default = "yes")]
    pub paste: bool,
    #[serde(default = "yes")]
    pub append_space: bool,
    #[serde(default)]
    pub rich_paste_styles: Vec<String>,
    /// Python's history file path; Rust keeps its own history (see runtime::data_dir), on when this is non-empty.
    #[serde(default = "history_default")]
    pub history_file: String,
}
fn history_default() -> String {
    "logs/history.jsonl".into()
}
impl Default for Output {
    fn default() -> Self {
        Self { paste: true, append_space: true, rich_paste_styles: vec![], history_file: history_default() }
    }
}
fn yes() -> bool {
    true
}

#[derive(Deserialize, Clone)]
pub struct Feedback {
    #[serde(default = "yes")]
    pub sounds: bool,
    #[serde(default = "opacity_default")]
    pub pill_opacity: f32,
    #[serde(default = "follow_default")]
    pub follow: String,
    /// Voice ticker: show the words in the pill while you speak.
    #[serde(default = "yes")]
    pub live_text: bool,
}
impl Default for Feedback {
    fn default() -> Self {
        Self { sounds: true, pill_opacity: opacity_default(), follow: follow_default(), live_text: true }
    }
}
fn opacity_default() -> f32 {
    0.85
}
fn follow_default() -> String {
    "mouse".into()
}

#[derive(Deserialize, Clone)]
pub struct Cleanup {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "ollama_default")]
    pub ollama_url: String,
    #[serde(default = "model_default")]
    pub model: String,
    #[serde(default = "polish_default")]
    pub polish: String,
    #[serde(default = "timeout_default")]
    pub timeout_seconds: f64,
    #[serde(default = "skip_default")]
    pub skip_below_words: usize,
}
impl Default for Cleanup {
    fn default() -> Self {
        Self { enabled: false, ollama_url: ollama_default(), model: model_default(), polish: polish_default(), timeout_seconds: timeout_default(), skip_below_words: skip_default() }
    }
}
fn ollama_default() -> String {
    "http://localhost:11434".into()
}
fn model_default() -> String {
    "qwen3:8b".into()
}
fn polish_default() -> String {
    "proper".into()
}
fn timeout_default() -> f64 {
    4.0
}
fn skip_default() -> usize {
    3
}

#[derive(Deserialize, Clone)]
pub struct PersonalCfg {
    #[serde(default = "profile_default")]
    pub profile: String,
    #[serde(default = "vocab_default")]
    pub vocabulary: String,
    #[serde(default)]
    pub glossaries: Vec<String>,
    #[serde(default)]
    pub term_files: Vec<String>,
    #[serde(default = "max_terms_default")]
    pub max_glossary_terms: usize,
}
impl Default for PersonalCfg {
    fn default() -> Self {
        Self { profile: profile_default(), vocabulary: vocab_default(), glossaries: vec![], term_files: vec![], max_glossary_terms: max_terms_default() }
    }
}
fn profile_default() -> String {
    "profile.md".into()
}
fn vocab_default() -> String {
    "vocabulary.txt".into()
}
fn max_terms_default() -> usize {
    25
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {path:?}"))?;
        Ok(toml::from_str(&text).with_context(|| format!("parsing {path:?}"))?)
    }

    /// Paths in the config are relative to the folder that holds it (the Python app's root).
    pub fn resolve(root: &Path, p: &str) -> PathBuf {
        let q = crate::personal::expand_user(p);
        if q.is_absolute() { q } else { root.join(q) }
    }

    /// The personal context, with paths resolved as the Python app does.
    pub fn personal(&self, root: &Path) -> crate::personal::Personal {
        let p = &self.personal;
        crate::personal::Personal::new(
            &Self::resolve(root, &p.profile),
            &Self::resolve(root, &p.vocabulary),
            &p.glossaries.iter().map(|g| crate::personal::expand_user(g)).collect::<Vec<_>>(),
            p.max_glossary_terms,
            &p.term_files.iter().map(|f| Self::resolve(root, f)).collect::<Vec<_>>(),
        )
    }

    pub fn cleaner(&self) -> Option<crate::cleanup::Cleaner> {
        let c = &self.cleanup;
        c.enabled.then(|| {
            crate::cleanup::Cleaner::new(Box::new(crate::cleanup::Ollama::new(&c.ollama_url, &c.model)), c.timeout_seconds, &c.polish)
        })
    }
}
