//! Transcript clean-up through a local Ollama model, plus the deterministic passes that follow it.
//! Port of cleanup.py and of `Dictation.clean` in app.py. The prompt texts are the Python ones,
//! extracted verbatim by tools/python-cleanup-reference.py into src/prompts/.

use crate::context::Target;
use crate::personal::Personal;
use anyhow::{Context, Result, anyhow};
use fancy_regex::{Captures, Regex};
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const SYSTEM: &str = include_str!("prompts/system.txt");
const POLISH_LIGHT: &str = include_str!("prompts/polish-light.txt");
const POLISH_PROPER: &str = include_str!("prompts/polish-proper.txt");
const PEOPLE_STYLES: [&str; 2] = ["email", "chat"];

fn app_hint(style: &str) -> &'static str {
    match style {
        "ai-prompt" => "AI assistant app (requests are prompts)",
        "technical" => "editor or terminal (requests are likely prompts for an AI coding tool)",
        "email" => "email app (messages to people)",
        "chat" => "chat app (messages to people)",
        "document" => "document editor",
        _ => "general app",
    }
}

fn re(p: &str) -> Regex {
    Regex::new(p).expect("regex")
}

static THIRD_PERSON: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bthe (speaker|user)('s)?\b"));
static AI_WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(prompt|claude|chat ?gpt|copilot|gemini|llm|ai)\b"));
static TRANSCRIPT_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"</?transcript>"));
static BLANKS: LazyLock<Regex> = LazyLock::new(|| re(r"\n{3,}"));
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| re(r#"(?<=[.!?])\s+(?=[A-Z"'(])"#));
static SPACE_PUNCT: LazyLock<Regex> = LazyLock::new(|| re(r"\s+([,.?!])"));
static RECAP: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[.?!]\s+)([a-z])"));
static SLANG: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"^(?:(?:yeah|yep|so|like|okay|ok|right|um|uh)\b[,.]?\s+)+", ""),
        (r",?\s*\b(?:innit|in it|y'know|you know)\b(?=\s*[.?!]|\s*$)", ""),
        (r"\bgonna\b", "going to"),
        (r"\bwanna\b", "want to"),
        (r"\bgotta\b", "have to"),
        (r"\bkinda\b", "kind of"),
        (r"\bsorta\b", "sort of"),
        (r"\blemme\b", "let me"),
        (r"\bgimme\b", "give me"),
        (r"\bdunno\b", "don't know"),
        (r"\b(?:cos|'cause|cuz)\b", "because"),
        (r"\b(I) ain't\b", "${1}'m not"),
        (r"\b(he|she|it|that|this|there) ain't\b", "${1} isn't"),
        (r"\b(we|you|they) ain't\b", "${1} aren't"),
        (r"\bain't\b", "isn't"),
        (r"\bwell (annoyed|happy|keen|good|chuffed|busy|tired|late)\b", "very ${1}"),
        (r"\b(the|a) (clients?|team|business) gonna\b", "${1} ${2} is going to"),
    ]
    .into_iter()
    .map(|(p, r)| (re(&format!("(?im){p}")), r))
    .collect()
});

fn schema(allow_prompt: bool) -> Value {
    let kinds = if allow_prompt { json!(["prompt", "text"]) } else { json!(["text"]) };
    json!({
        "type": "object",
        "properties": {"kind": {"type": "string", "enum": kinds}, "text": {"type": "string"}},
        "required": ["kind", "text"],
    })
}

/// One chat round trip. The real one is Ollama; the checker records requests instead.
pub trait Chat: Send + Sync {
    fn chat(&self, messages: &[Value], num_predict: usize, timeout: f64, schema: Option<&Value>) -> Result<String>;
}

pub struct Ollama {
    url: String,
    model: String,
    keep_alive: String,
}

impl Ollama {
    pub fn new(url: &str, model: &str) -> Self {
        Self { url: format!("{}/api/chat", url.trim_end_matches('/')), model: model.into(), keep_alive: "30m".into() }
    }

    pub fn payload(&self, messages: &[Value], num_predict: usize, schema: Option<&Value>) -> Value {
        let mut p = json!({
            "model": self.model,
            "messages": messages,
            "stream": false,
            "think": false,
            "keep_alive": self.keep_alive,
            // A small context keeps the model's VRAM low enough to share the GPU with Parakeet.
            "options": {"temperature": 0.1, "num_predict": num_predict, "num_ctx": 4096},
        });
        if let Some(s) = schema {
            p["format"] = s.clone();
        }
        p
    }
}

impl Chat for Ollama {
    fn chat(&self, messages: &[Value], num_predict: usize, timeout: f64, schema: Option<&Value>) -> Result<String> {
        let resp: Value = ureq::post(&self.url)
            .timeout(Duration::from_secs_f64(timeout))
            .send_json(self.payload(messages, num_predict, schema))
            .map_err(|e| anyhow!("ollama: {e}"))?
            .into_json()?;
        resp["message"]["content"].as_str().map(String::from).context("ollama reply has no message content")
    }
}

pub struct Cleaner {
    system: String,
    polish: String,
    pub timeout: f64,
    chat: Box<dyn Chat>,
}

impl Cleaner {
    pub fn new(chat: Box<dyn Chat>, timeout: f64, polish: &str) -> Self {
        let polish = if polish == "light" { "light" } else { "proper" };
        let text = if polish == "light" { POLISH_LIGHT } else { POLISH_PROPER };
        // Line endings normalised: a CRLF checkout must not change what the model is sent.
        let system = SYSTEM.replace("\r\n", "\n").replace("{polish}", &text.replace("\r\n", "\n"));
        Self { system, polish: polish.into(), timeout, chat }
    }

    /// Load the model into GPU memory so the first dictation is not slow.
    pub fn warm_up(&self) -> Result<()> {
        self.chat.chat(&[json!({"role": "user", "content": "ok"})], 1, 120.0, None).map(|_| ())
    }

    /// Returns (kind, formatted text). force_text: one piece of a long dictation, cleaned as prose.
    pub fn clean(&self, transcript: &str, target: &Target, profile: &str, terms: &[String], force_text: bool) -> Result<(String, String)> {
        let allow_prompt =
            !force_text && (!PEOPLE_STYLES.contains(&target.style_name.as_str()) || AI_WORDS.is_match(transcript)?);
        let schema = schema(allow_prompt);
        let mut parts: Vec<String> = vec![];
        if !profile.is_empty() {
            parts.push(format!("About the speaker:\n{profile}"));
        }
        if !terms.is_empty() {
            parts.push(format!("Vocabulary: {}", terms.join("; ")));
        }
        let app = if target.exe.is_empty() { "unknown" } else { &target.exe };
        parts.push(format!(
            "Target app: {app}\nApp hint: {}\nTone for kind=text: {}",
            app_hint(&target.style_name),
            target.style
        ));
        if self.polish == "proper" {
            parts.push(
                "Language: proper standard English in every tone, chat included. Rewrite slang and casual grammar \
                 (gonna, ain't, kinda, cos, gotta, innit, well annoyed) into standard English. Chat stays short and \
                 friendly, but grammatical."
                    .into(),
            );
        }
        if !allow_prompt {
            parts.push("This is a message to people: kind must be \"text\". Do not reformat it as a prompt.".into());
        }
        parts.push(format!("<transcript>\n{transcript}\n</transcript>"));
        let mut messages = vec![
            json!({"role": "system", "content": self.system}),
            json!({"role": "user", "content": parts.join("\n\n")}),
        ];
        let n = transcript.chars().count();
        let budget = 96.max(n / 2 + 96);
        // Longer text needs longer to write: the base limit plus 1 s per 250 characters.
        let timeout = self.timeout + n as f64 / 250.0;
        let out = self.chat.chat(&messages, budget, timeout, Some(&schema))?;
        let data: Value = serde_json::from_str(&out).context("model reply is not JSON")?;
        let kind = match data["kind"].as_str() {
            Some(k @ ("prompt" | "text")) => k.to_string(),
            _ => "text".into(),
        };
        let mut text = tidy(&value_str(&data["text"]));
        // Code check, not a prompt plea: a prompt must stay in the speaker's own voice.
        if kind == "prompt" && THIRD_PERSON.is_match(&text)? {
            messages.push(json!({"role": "assistant", "content": out}));
            messages.push(json!({"role": "user", "content": "Your text refers to 'the speaker' or 'the user'. Rewrite it in the speaker's own first-person voice (I, me, my) and keep everything else the same."}));
            let again: Value = serde_json::from_str(&self.chat.chat(&messages, budget, timeout, Some(&schema))?)?;
            let t = tidy(&value_str(&again["text"]));
            if !t.is_empty() {
                text = t;
            }
        }
        Ok((kind, text))
    }
}

/// Python str(data.get("text", "")).
fn value_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn tidy(text: &str) -> String {
    let t = TRANSCRIPT_TAG.replace_all(text, "");
    let t = BLANKS.replace_all(&t, "\n\n");
    t.trim().trim_matches('"').trim().to_string()
}

/// Fallback when the model returns one long block: paragraphs of about three sentences.
/// Text that already has line breaks, lists or headings is left exactly as it is.
pub fn ensure_paragraphs(text: &str) -> String {
    let (min_chars, per_para) = (450, 3);
    if text.chars().count() < min_chars || text.trim().contains('\n') {
        return text.to_string();
    }
    let t = text.trim();
    let mut sentences = vec![];
    let mut last = 0;
    for m in SENTENCE_END.find_iter(t).flatten() {
        sentences.push(&t[last..m.start()]);
        last = m.end();
    }
    sentences.push(&t[last..]);
    if sentences.len() <= per_para + 1 {
        return text.to_string();
    }
    let mut paras: Vec<String> = sentences.chunks(per_para).map(|c| c.join(" ")).collect();
    if paras.len() > 1 && paras.last().unwrap().split_whitespace().count() < 8 {
        let stub = paras.pop().unwrap();
        let n = paras.len();
        paras[n - 1] = format!("{} {stub}", paras[n - 1]);
    }
    paras.join("\n\n")
}

/// Deterministic pass for "proper English": common slang the small model leaves behind.
pub fn standardise_slang(text: &str) -> String {
    let mut out = text.to_string();
    for (pattern, repl) in SLANG.iter() {
        out = pattern.replace_all(&out, *repl).into_owned();
    }
    out = SPACE_PUNCT.replace_all(&out, "$1").into_owned();
    out = RECAP.replace_all(&out, |c: &Captures| format!("{}{}", &c[1], c[2].to_uppercase())).into_owned();
    out.trim().to_string()
}

/// Reject outputs that look like an answer or a rewrite rather than a clean-up.
pub fn plausible(raw: &str, cleaned: &str, kind: &str) -> bool {
    if cleaned.is_empty() {
        return false;
    }
    let (r, c) = (raw.chars().count(), cleaned.chars().count());
    let ratio = c as f64 / r.max(1) as f64;
    let upper = if kind == "prompt" { 1.9 } else { 1.5 };
    let lower = if r < 400 { 0.35 } else { 0.65 };
    (lower..=upper).contains(&ratio) || r < 20
}

/// What the cleanup did, for the record and the pill.
#[derive(Clone, Debug, Default)]
pub struct CleanInfo {
    pub ran: bool,
    pub kind: Option<String>,
    pub terms_matched: Vec<String>,
    pub rejected: Option<String>,
    pub error: Option<String>,
    pub ms: u64,
}

/// Model cleanup plus the deterministic passes (Python `Dictation.clean`). `gpu` is held around the
/// model call so speech recognition and cleanup take turns on the graphics card.
#[allow(clippy::too_many_arguments)]
pub fn clean_text(
    cleaner: Option<&Cleaner>,
    personal: &Personal,
    skip_below_words: usize,
    polish: &str,
    raw: &str,
    target: &Target,
    force_text: bool,
    gpu: &std::sync::Mutex<()>,
    progress: &dyn Fn(&str),
) -> (String, CleanInfo) {
    let mut text = raw.to_string();
    let mut info = CleanInfo::default();
    if let Some(cl) = cleaner {
        if !raw.is_empty() && raw.split_whitespace().count() >= skip_below_words {
            progress("Cleaning up");
            let t = Instant::now();
            info.ran = true;
            let matched = personal.matched_terms(raw);
            let terms: Vec<String> = personal.always.iter().cloned().chain(matched.iter().cloned()).collect();
            info.terms_matched = matched;
            let r = {
                let _g = gpu.lock().unwrap();
                cl.clean(raw, target, &personal.profile, &terms, force_text)
            };
            match r {
                Ok((kind, cleaned)) => {
                    if plausible(raw, &cleaned, &kind) {
                        text = cleaned;
                    } else {
                        info.rejected = Some(cleaned);
                    }
                    info.kind = Some(kind);
                }
                Err(e) => info.error = Some(format!("{e:#}")),
            }
            info.ms = t.elapsed().as_millis() as u64;
        }
    }
    if polish == "proper" {
        text = standardise_slang(&text);
    }
    text = ensure_paragraphs(&text);
    (personal.enforce_spelling(&text, &info.terms_matched), info)
}
