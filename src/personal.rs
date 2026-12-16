//! Personal context for the cleanup model: who you are, the words you use. Port of personal.py.
//!
//! profile.md is always sent; vocabulary.txt terms are always sent; glossary and term-file terms are
//! sent only when something in the transcript sounds like them (fuzzy match, as rapidfuzz fuzz.ratio).
//! "heard => Correct" lines in term files are fixed corrections applied after the model.

use fancy_regex::{NoExpand, Regex};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static GLOSSARY_TERM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*]\s+\*\*(.+?)\*\*").unwrap());
static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(.*?\)").unwrap());
static TERM_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+/\s+|\s+vs\.?\s+|,\s*").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9/&']+").unwrap());
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9][A-Za-z0-9/&'\-]*").unwrap());
static GAP_PUNCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\sA-Za-z0-9/&'\-]").unwrap());

pub fn expand_user(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        if let Some(home) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(p)
}

/// Text-mode read as Python does it: \r\n and lone \r become \n.
fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n")
}

/// Lower-case ASCII letters and digits only (Python re.sub(r"[^a-z0-9]", "", s.lower())).
fn key(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

fn strip_chars<'a>(s: &'a str, chars: &[char]) -> &'a str {
    s.trim_matches(|c| chars.contains(&c))
}

fn glossary_terms(text: &str) -> Vec<String> {
    let mut terms = vec![];
    for line in text.lines() {
        let Ok(Some(m)) = GLOSSARY_TERM.captures(line) else { continue };
        let raw = PARENS.replace_all(&m[1], "").into_owned();
        let mut last = 0;
        let mut parts = vec![];
        for s in TERM_SPLIT.find_iter(&raw).flatten() {
            parts.push(&raw[last..s.start()]);
            last = s.end();
        }
        parts.push(&raw[last..]);
        for part in parts {
            let part = strip_chars(part, &[' ', '`', '\'', '"']);
            let n = part.chars().count();
            if n > 2 && n <= 40 {
                terms.push(part.to_string());
            }
        }
    }
    terms
}

/// A candidate term prepared for bit-parallel LCS (up to 64 characters).
struct Candidate {
    term: String,
    lower: Vec<char>,
    masks: HashMap<char, u64>,
    words: usize,
}

pub struct Personal {
    pub profile: String,
    pub always: Vec<String>,
    candidates: Vec<Candidate>,
    mishearings: Vec<(Regex, String)>,
    proper: HashSet<String>,
    max_matched: usize,
}

impl Personal {
    pub fn new(profile: &Path, vocabulary: &Path, glossaries: &[PathBuf], max_matched: usize, term_files: &[PathBuf]) -> Self {
        let always: Vec<String> = read(vocabulary)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect();
        let mut seen: HashSet<String> = always.iter().map(|t| t.to_lowercase()).collect();
        let mut terms: Vec<String> = vec![];
        let mut add = |t: &str, terms: &mut Vec<String>| {
            if seen.insert(t.to_lowercase()) {
                terms.push(t.to_string());
            }
        };
        for g in glossaries {
            for t in glossary_terms(&read(g)) {
                add(&t, &mut terms);
            }
        }
        let glossary_count = terms.len();
        let mut mishearings = vec![];
        for f in term_files {
            for ln in read(f).lines() {
                let ln = ln.trim();
                if ln.is_empty() || ln.starts_with('#') {
                    continue;
                }
                if let Some((heard, correct)) = ln.split_once("=>") {
                    let (heard, correct) = (heard.trim(), correct.trim());
                    if !heard.is_empty() && !correct.is_empty() {
                        let pat = format!(r"(?i)\b{}\b", fancy_regex::escape(heard));
                        if let Ok(r) = Regex::new(&pat) {
                            mishearings.push((r, correct.to_string()));
                        }
                        add(correct, &mut terms);
                    }
                } else if ln.chars().count() > 2 && ln.chars().count() <= 60 {
                    add(ln, &mut terms);
                }
            }
        }
        // Names and products get their spelling enforced; glossary concepts are written like headings
        // ("Fail closed") and must not be capitalised mid-sentence.
        let proper = always.iter().chain(&terms[glossary_count..]).map(|t| t.to_lowercase()).collect();
        let candidates = terms
            .into_iter()
            .map(|term| {
                let lower: Vec<char> = term.to_lowercase().chars().collect();
                let mut masks: HashMap<char, u64> = HashMap::new();
                for (i, &c) in lower.iter().enumerate().take(64) {
                    *masks.entry(c).or_default() |= 1u64 << i;
                }
                let words = term.split_whitespace().count();
                Candidate { term, lower, masks, words }
            })
            .collect();
        Self { profile: read(profile).trim().to_string(), always, candidates, mishearings, proper, max_matched }
    }

    pub fn summary(&self) -> String {
        format!(
            "profile {} chars, {} fixed terms, {} matchable terms, {} known mishearings",
            self.profile.chars().count(),
            self.always.len(),
            self.candidates.len(),
            self.mishearings.len()
        )
    }

    /// Rewrite exact sound-alikes of known terms to the canonical spelling ("git hub" -> "GitHub").
    pub fn enforce_spelling(&self, text: &str, extra_terms: &[String]) -> String {
        let mut text = text.to_string();
        for (pattern, correct) in &self.mishearings {
            text = pattern.replace_all(&text, NoExpand(correct)).into_owned();
        }
        let mut canon: HashMap<String, String> = HashMap::new();
        let extra = extra_terms.iter().filter(|e| self.proper.contains(&e.to_lowercase()));
        for t in self.always.iter().chain(extra) {
            let k = key(t);
            if k.len() >= 4 {
                canon.insert(k, t.clone());
            }
        }
        if canon.is_empty() {
            return text;
        }
        let tokens: Vec<(usize, usize)> = TOKEN.find_iter(&text).flatten().map(|m| (m.start(), m.end())).collect();
        let mut out = String::new();
        let (mut last, mut i) = (0usize, 0usize);
        while i < tokens.len() {
            let mut advanced = false;
            for n in [3usize, 2, 1] {
                if i + n > tokens.len() {
                    continue;
                }
                let (start, end) = (tokens[i].0, tokens[i + n - 1].1);
                let gap = &text[start..end];
                if n > 1 && GAP_PUNCT.is_match(gap).unwrap_or(false) {
                    continue; // never merge across punctuation
                }
                let k = key(gap);
                if let Some(c) = canon.get(&k) {
                    // "roll out" (verb) must not become "rollout"
                    if n > 1 && is_alpha(c) && is_lower(c) {
                        continue;
                    }
                    if gap != c {
                        out.push_str(&text[last..start]);
                        out.push_str(c);
                        last = end;
                        i += n;
                        advanced = true;
                        break;
                    }
                }
            }
            if !advanced {
                i += 1;
            }
        }
        out.push_str(&text[last..]);
        out
    }

    /// Glossary terms that plausibly appear (maybe misheard) in the transcript.
    pub fn matched_terms(&self, transcript: &str) -> Vec<String> {
        let lower = transcript.to_lowercase();
        let words: Vec<&str> = WORD.find_iter(&lower).flatten().map(|m| m.as_str()).collect();
        if words.is_empty() {
            return vec![];
        }
        let windows: Vec<Vec<Vec<char>>> = (1..=4)
            .map(|n| if words.len() < n { vec![] } else { (0..=words.len() - n).map(|i| words[i..i + n].join(" ").chars().collect()).collect() })
            .collect();
        let mut scored: Vec<(f64, &str)> = vec![];
        for c in &self.candidates {
            let n = c.words.clamp(1, 4);
            let cutoff = if c.term.chars().count() <= 5 { 92.0 } else { 82.0 };
            let best = windows[n - 1].iter().map(|w| ratio(c, w, cutoff)).fold(None, |b: Option<f64>, s| match (b, s) {
                (Some(b), Some(s)) if s > b => Some(s),
                (None, s) => s,
                (b, _) => b,
            });
            if let Some(s) = best {
                scored.push((s, &c.term));
            }
        }
        // Python sorts (score, term) tuples in reverse.
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then_with(|| b.1.cmp(a.1)));
        scored.into_iter().take(self.max_matched).map(|(_, t)| t.to_string()).collect()
    }
}

fn is_alpha(s: &str) -> bool {
    !s.is_empty() && s.chars().all(char::is_alphabetic)
}

/// Python str.islower(): has a cased character and no upper-case ones.
fn is_lower(s: &str) -> bool {
    s.chars().any(|c| c.is_lowercase()) && !s.chars().any(|c| c.is_uppercase())
}

/// rapidfuzz fuzz.ratio: 100 * (1 - indel_distance / (len1 + len2)), None under the cutoff.
fn ratio(c: &Candidate, w: &[char], cutoff: f64) -> Option<f64> {
    let (l1, l2) = (c.lower.len(), w.len());
    let lensum = l1 + l2;
    if lensum == 0 {
        return Some(100.0);
    }
    // Upper bound from lengths alone: skip pairs that cannot reach the cutoff.
    if 200.0 * l1.min(l2) as f64 / lensum as f64 + 1e-9 < cutoff {
        return None;
    }
    let lcs = if l1 <= 64 {
        let mut s: u64 = !0;
        for ch in w {
            let m = c.masks.get(ch).copied().unwrap_or(0);
            let u = s & m;
            s = s.wrapping_add(u) | (s & !m);
        }
        let mask = if l1 == 64 { !0 } else { (1u64 << l1) - 1 };
        (!s & mask).count_ones() as usize
    } else {
        lcs_dp(&c.lower, w)
    };
    let dist = lensum - 2 * lcs;
    let score = (1.0 - dist as f64 / lensum as f64) * 100.0;
    (score >= cutoff).then_some(score)
}

fn lcs_dp(a: &[char], b: &[char]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    for &x in a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, &y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { prev[j + 1].max(cur[j]) };
        }
        prev = cur;
    }
    prev[b.len()]
}
