//! Settings window: a friendly editor for config.toml, profile.md and vocabulary.txt. Port of
//! settings_ui.py: same tabs, fields, hints, validation and save rules.
//!
//! Runs as its own process (`wisperclone-rs --settings`), so the dictation app never waits on it.
//! Edits go through toml_edit, so the comments in config.toml survive. "Save and restart" exits with
//! code 3, which the running app takes as "restart me".

use crate::config::Config;
use crate::hotkey::{check_pair, parse_combo};
use anyhow::{Context, Result};
use eframe::egui;
use std::path::{Path, PathBuf};
use toml_edit::{Array, DocumentMut, Item, Table, value};

pub const EXIT_RESTART: i32 = 3;
const TOGGLE_CHOICES: [&str; 7] = ["", "ctrl+alt+space", "ctrl+shift+space", "f9", "f10", "pause", "scroll lock"];
const HOTKEY_CHOICES: [&str; 7] = ["ctrl+win", "ctrl+alt", "ctrl+shift+space", "right alt", "right ctrl", "f9", "f10"];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    General,
    Cleanup,
    Output,
    Apps,
    Tones,
    Personal,
}

#[derive(Clone, PartialEq)]
pub struct Rule {
    pub matcher: String,
    pub kind: String, // "process" or "title"
    pub tone: String,
}

/// Everything the window edits, as plain values.
#[derive(Clone)]
pub struct Form {
    pub combo: String,
    pub toggle: String,
    pub tap_seconds: String,
    pub device: String,
    pub keep_mic_open: bool,
    pub sounds: bool,
    pub live_text: bool,
    pub follow: String,
    pub opacity_pct: String,
    pub cleanup_enabled: bool,
    pub model: String,
    pub polish: String,
    pub timeout: String,
    pub skip_below: String,
    pub ollama_url: String,
    pub paste: bool,
    pub append_space: bool,
    pub keep_history: bool,
    pub rich: Vec<(String, bool)>,
    pub rules: Vec<Rule>,
    pub tones: Vec<(String, String)>,
    pub glossaries: String,
    pub profile: String,
    pub vocabulary: String,
}

fn s(t: &Table, k: &str, d: &str) -> String {
    t.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_string()
}
fn b(t: &Table, k: &str, d: bool) -> bool {
    t.get(k).and_then(|v| v.as_bool()).unwrap_or(d)
}
/// Python str() of a TOML number.
fn n(t: &Table, k: &str, d: &str) -> String {
    match t.get(k).and_then(|v| v.as_value()) {
        Some(toml_edit::Value::Float(f)) => py_float(*f.value()),
        Some(toml_edit::Value::Integer(i)) => i.value().to_string(),
        _ => d.to_string(),
    }
}
fn py_float(f: f64) -> String {
    if f.fract() == 0.0 { format!("{f:.1}") } else { format!("{f}") }
}
fn table<'a>(d: &'a DocumentMut, k: &str) -> &'a Table {
    static EMPTY: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    d.get(k).and_then(|i| i.as_table()).unwrap_or_else(|| EMPTY.get_or_init(Table::new))
}
fn read_text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default().replace("\r\n", "\n")
}

/// Text-mode write as Python's Path.write_text on Windows: \n becomes \r\n.
fn write_text(p: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(p, text.replace("\r\n", "\n").replace('\n', "\r\n"))
}

impl Form {
    pub fn load(doc: &DocumentMut, root: &Path) -> Self {
        let (h, a, fb, c, o, p) = (table(doc, "hotkey"), table(doc, "audio"), table(doc, "feedback"), table(doc, "cleanup"), table(doc, "output"), table(doc, "personal"));
        let styles = table(doc, "styles");
        let tones: Vec<(String, String)> = styles.iter().map(|(k, v)| (k.to_string(), v.as_str().unwrap_or("").to_string())).collect();
        let rich_list: Vec<String> = o.get("rich_paste_styles").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let mut rules = vec![];
        for (k, v) in table(doc, "apps").iter() {
            rules.push(Rule { matcher: k.into(), kind: "process".into(), tone: v.as_str().unwrap_or("").into() });
        }
        for (k, v) in table(doc, "titles").iter() {
            rules.push(Rule { matcher: k.into(), kind: "title".into(), tone: v.as_str().unwrap_or("").into() });
        }
        let opacity = fb.get("pill_opacity").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(0.85);
        let glossaries: Vec<String> = p.get("glossaries").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        Form {
            combo: s(h, "combo", "ctrl+win"),
            toggle: s(h, "toggle", ""),
            tap_seconds: n(h, "tap_seconds", "0.3"),
            device: s(a, "device", "default"),
            keep_mic_open: b(a, "keep_mic_open", false),
            sounds: b(fb, "sounds", true),
            live_text: b(fb, "live_text", true),
            follow: s(fb, "follow", "mouse"),
            opacity_pct: format!("{}", (opacity * 100.0).round() as i64),
            cleanup_enabled: b(c, "enabled", true),
            model: s(c, "model", ""),
            polish: s(c, "polish", "proper"),
            timeout: n(c, "timeout_seconds", "4.0"),
            skip_below: n(c, "skip_below_words", "3"),
            ollama_url: s(c, "ollama_url", ""),
            paste: b(o, "paste", true),
            append_space: b(o, "append_space", true),
            keep_history: !s(o, "history_file", "").is_empty(),
            rich: tones.iter().map(|(k, _)| (k.clone(), rich_list.contains(k))).collect(),
            rules,
            tones,
            glossaries: glossaries.join("; "),
            profile: read_text(&Config::resolve(root, &s(p, "profile", "profile.md"))),
            vocabulary: read_text(&Config::resolve(root, &s(p, "vocabulary", "vocabulary.txt"))),
        }
    }

    pub fn validate(&self) -> Option<String> {
        if let Err(e) = parse_combo(&self.combo) {
            return Some(format!("Hotkey: {e}"));
        }
        if !self.toggle.trim().is_empty() {
            if let Err(e) = check_pair(&self.combo, self.toggle.trim()) {
                return Some(format!("Hands-free key: {e}"));
            }
        }
        for (name, v) in [("tap seconds", &self.tap_seconds), ("timeout seconds", &self.timeout), ("skip below words", &self.skip_below), ("pill opacity pct", &self.opacity_pct)] {
            if v.trim().parse::<f64>().is_err() {
                return Some(format!("{name} must be a number."));
            }
        }
        None
    }

    /// Applies the form to the document as Python's _save does, and writes profile and vocabulary.
    pub fn save(&self, doc: &mut DocumentMut, path: &Path, root: &Path) -> Result<()> {
        let num = |v: &str| v.trim().parse::<f64>().unwrap_or(0.0);
        // Python round(): exact decimal value, ties to even (round(5.25, 1) == 5.2). Rust's float
        // formatting rounds the same way.
        let round = |x: f64, d: i32| format!("{x:.*}", d as usize).parse::<f64>().unwrap_or(x);
        let ensure = |doc: &mut DocumentMut, k: &str| {
            if doc.get(k).and_then(|i| i.as_table()).is_none() {
                doc[k] = Item::Table(Table::new());
            }
        };
        for t in ["hotkey", "audio", "feedback", "cleanup", "output", "personal"] {
            ensure(doc, t);
        }
        set(doc, "hotkey", "combo", value(self.combo.trim().to_lowercase()));
        set(doc, "hotkey", "tap_seconds", value(round(num(&self.tap_seconds), 2)));
        set(doc, "hotkey", "toggle", value(self.toggle.trim().to_lowercase()));
        set(doc, "audio", "device", value(if self.device.trim().is_empty() { "default".to_string() } else { self.device.trim().to_string() }));
        set(doc, "audio", "keep_mic_open", value(self.keep_mic_open));
        set(doc, "feedback", "sounds", value(self.sounds));
        set(doc, "feedback", "live_text", value(self.live_text));
        set(doc, "feedback", "follow", value(self.follow.clone()));
        set(doc, "feedback", "pill_opacity", value(round(num(&self.opacity_pct).clamp(30.0, 100.0) / 100.0, 2)));
        set(doc, "cleanup", "enabled", value(self.cleanup_enabled));
        set(doc, "cleanup", "model", value(self.model.trim()));
        set(doc, "cleanup", "polish", value(self.polish.clone()));
        set(doc, "cleanup", "timeout_seconds", value(round(num(&self.timeout), 1)));
        set(doc, "cleanup", "skip_below_words", value(num(&self.skip_below) as i64));
        set(doc, "cleanup", "ollama_url", value(self.ollama_url.trim()));
        set(doc, "output", "paste", value(self.paste));
        set(doc, "output", "append_space", value(self.append_space));
        set(doc, "output", "history_file", value(if self.keep_history { "logs/history.jsonl" } else { "" }));
        let rich: Array = self.rich.iter().filter(|(n, on)| *on && self.tones.iter().any(|(t, _)| t == n)).map(|(n, _)| n.as_str()).collect();
        set_array(doc, "output", "rich_paste_styles", rich);
        let apps: Vec<(String, String)> = self.rules.iter().filter(|r| r.kind == "process").map(|r| (r.matcher.clone(), r.tone.clone())).collect();
        let titles: Vec<(String, String)> = self.rules.iter().filter(|r| r.kind != "process").map(|r| (r.matcher.clone(), r.tone.clone())).collect();
        // Update tables in place (replacing them would drop the comments attached to them).
        for (name, wanted) in [("apps", apps), ("titles", titles), ("styles", self.tones.clone())] {
            ensure(doc, name);
            let t = doc[name].as_table_mut().unwrap();
            let stale: Vec<String> = t.iter().map(|(k, _)| k.to_string()).filter(|k| !wanted.iter().any(|(w, _)| w == k)).collect();
            for k in stale {
                t.remove(&k);
            }
            for (k, v) in wanted {
                if t.get(&k).and_then(|i| i.as_str()) != Some(v.as_str()) {
                    t[k.as_str()] = value(v);
                }
            }
        }
        let gl: Array = self.glossaries.split(';').map(str::trim).filter(|g| !g.is_empty()).collect();
        set_array(doc, "personal", "glossaries", gl);
        write_text(path, &doc.to_string()).with_context(|| format!("writing {path:?}"))?;
        let p = table(doc, "personal");
        write_text(&Config::resolve(root, &s(p, "profile", "profile.md")), &format!("{}\n", self.profile.trim_end()))?;
        write_text(&Config::resolve(root, &s(p, "vocabulary", "vocabulary.txt")), &format!("{}\n", self.vocabulary.trim_end()))?;
        Ok(())
    }
}

/// Sets a value, keeping the comment that follows it on the same line (tomlkit does the same).
fn set(doc: &mut DocumentMut, t: &str, k: &str, mut v: Item) {
    let table = doc[t].as_table_mut().unwrap();
    if let Some(old) = table.get(k).and_then(|i| i.as_value()) {
        if let Some(nv) = v.as_value_mut() {
            *nv.decor_mut() = old.decor().clone();
        }
        // An unchanged value keeps its exact original text (e.g. 0.30 stays 0.30).
        if let (Some(a), Some(nv)) = (Some(old), v.as_value()) {
            if same(a, nv) {
                return;
            }
        }
    }
    table[k] = v;
}

fn same(a: &toml_edit::Value, b: &toml_edit::Value) -> bool {
    use toml_edit::Value::*;
    match (a, b) {
        (String(x), String(y)) => x.value() == y.value(),
        (Integer(x), Integer(y)) => x.value() == y.value(),
        (Float(x), Float(y)) => x.value() == y.value(),
        (Boolean(x), Boolean(y)) => x.value() == y.value(),
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| same(p, q)),
        _ => false,
    }
}

fn set_array(doc: &mut DocumentMut, t: &str, k: &str, a: Array) {
    set(doc, t, k, value(a));
}

// ---------------------------------------------------------------- window

struct App {
    path: PathBuf,
    root: PathBuf,
    doc: DocumentMut,
    form: Form,
    tab: Tab,
    mics: Vec<String>,
    models: Vec<String>,
    rule_edit: Rule,
    rule_selected: Option<usize>,
    tone_pick: String,
    new_tone: String,
    message: Option<(String, bool)>,
    exit_code: std::sync::Arc<std::sync::atomic::AtomicI32>,
    frames: u32,
    /// WC_SETTINGS_SHOT: save a picture of this window's own contents there, then close.
    shot: Option<PathBuf>,
}

fn ollama_models(url: &str) -> Vec<String> {
    let url = format!("{}/api/tags", url.trim_end_matches('/'));
    let r = ureq::get(&url).timeout(std::time::Duration::from_millis(1500)).call();
    let Ok(resp) = r else { return vec![] };
    let Ok(v) = resp.into_json::<serde_json::Value>() else { return vec![] };
    let mut m: Vec<String> = v["models"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    m.sort();
    m
}

/// The first non-empty hands-free choice that does not overlap `combo`.
fn free_toggle(combo: &str) -> Option<String> {
    TOGGLE_CHOICES.iter().filter(|t| !t.is_empty()).find(|t| check_pair(combo, t).is_ok()).map(|t| t.to_string())
}

fn row(ui: &mut egui::Ui, label: &str, hint: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.label(label);
    ui.vertical(|ui| {
        add(ui);
        if !hint.is_empty() {
            ui.label(egui::RichText::new(hint).color(egui::Color32::from_gray(110)).small());
        }
    });
    ui.end_row();
}

fn combo_text(ui: &mut egui::Ui, id: &str, text: &mut String, choices: &[String]) {
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(text).desired_width(260.0));
        egui::ComboBox::from_id_salt(id).selected_text("").width(24.0).show_ui(ui, |ui| {
            for c in choices {
                let shown = if c.is_empty() { "(off)" } else { c.as_str() };
                if ui.selectable_label(text == c, shown).clicked() {
                    *text = c.clone();
                }
            }
        });
    });
}

impl App {
    fn save(&mut self) -> bool {
        if let Some(p) = self.form.validate() {
            self.message = Some((p, true));
            return false;
        }
        match self.form.save(&mut self.doc, &self.path, &self.root) {
            Ok(()) => {
                self.message = Some(("Saved. Changes apply after a restart.".into(), false));
                true
            }
            Err(e) => {
                self.message = Some((format!("{e:#}"), true));
                false
            }
        }
    }

    fn tone_names(&self) -> Vec<String> {
        self.form.tones.iter().map(|(k, _)| k.clone()).collect()
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        if self.frames == 2 && self.shot.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus); // come to the front when opened from the tray
        }
        if let Some(path) = self.shot.clone() {
            if self.frames == 4 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            let shots: Vec<std::sync::Arc<egui::ColorImage>> = ctx.input(|i| {
                i.raw.events.iter().filter_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }).collect()
            });
            if let Some(img) = shots.first() {
                let [w, h] = img.size;
                if let Some(mut pm) = tiny_skia::Pixmap::new(w as u32, h as u32) {
                    for (d, c) in pm.pixels_mut().iter_mut().zip(&img.pixels) {
                        if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(c.r(), c.g(), c.b(), c.a()) {
                            *d = p;
                        }
                    }
                    let _ = pm.save_png(&path);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        egui::TopBottomPanel::bottom("bar").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Edit file directly…").clicked() {
                    let _ = std::process::Command::new("notepad.exe").arg(&self.path).spawn();
                }
                if let Some((m, err)) = &self.message {
                    ui.label(egui::RichText::new(m).color(if *err { egui::Color32::from_rgb(200, 40, 40) } else { egui::Color32::from_rgb(30, 130, 60) }));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button("Save and restart").clicked() && self.save() {
                        self.exit_code.store(EXIT_RESTART, std::sync::atomic::Ordering::SeqCst);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button("Save").clicked() {
                        self.save();
                    }
                });
            });
            ui.add_space(6.0);
        });
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (t, name) in [(Tab::General, "General"), (Tab::Cleanup, "Cleanup"), (Tab::Output, "Output"), (Tab::Apps, "Apps"), (Tab::Tones, "Tones"), (Tab::Personal, "Personal")] {
                    ui.selectable_value(&mut self.tab, t, name);
                }
            });
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                // These two keep their editing rows in view and scroll only the long lists.
                Tab::Apps => self.apps(ui),
                Tab::Personal => self.personal(ui),
                _ => {
                    egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                        Tab::General => self.general(ui),
                        Tab::Cleanup => self.cleanup(ui),
                        Tab::Output => self.output(ui),
                        _ => self.tones(ui),
                    });
                }
            }
        });
    }
}

impl App {
    fn general(&mut self, ui: &mut egui::Ui) {
        let f = &mut self.form;
        egui::Grid::new("general").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            let hk: Vec<String> = HOTKEY_CHOICES.iter().map(|s| s.to_string()).collect();
            let tg: Vec<String> = TOGGLE_CHOICES.iter().map(|s| s.to_string()).collect();
            row(ui, "Hotkey", "Hold to talk. Tap quickly to go hands-free, press again to stop.", |ui| combo_text(ui, "hk", &mut f.combo, &hk));
            row(ui, "Hands-free key", "Press once to start, again to stop. Good for long dictations. Blank turns it off.", |ui| {
                combo_text(ui, "tg", &mut f.toggle, &tg);
                // Say right here when the two keys clash: Save refuses them, and a note by the
                // buttons alone is easy to miss. Offer the first hands-free key that does not clash.
                if parse_combo(&f.combo).is_ok() && !f.toggle.trim().is_empty() && check_pair(&f.combo, f.toggle.trim()).is_err() {
                    ui.label(egui::RichText::new(format!("This overlaps the hotkey \"{}\", so Save will refuse it.", f.combo.trim())).color(egui::Color32::from_rgb(200, 40, 40)));
                    if let Some(free) = free_toggle(&f.combo) {
                        if ui.button(format!("Use \"{free}\" instead")).clicked() {
                            f.toggle = free;
                        }
                    }
                }
            });
            row(ui, "Tap length (s)", "A press shorter than this locks hands-free.", |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.tap_seconds).desired_width(80.0));
            });
            let mics = self.mics.clone();
            row(ui, "Microphone", "", |ui| combo_text(ui, "mic", &mut f.device, &mics));
            row(ui, "", "Never clips your first word, but the Windows mic icon stays on.", |ui| {
                ui.checkbox(&mut f.keep_mic_open, "Keep the microphone open");
            });
            row(ui, "", "", |ui| {
                ui.checkbox(&mut f.sounds, "Beep on start and stop");
            });
            row(ui, "", "Shows the words in the pill as you speak. The pasted text is still cleaned up.", |ui| {
                ui.checkbox(&mut f.live_text, "Voice ticker (live words while you talk)");
            });
            row(ui, "Show the pill on", "", |ui| {
                ui.radio_value(&mut f.follow, "mouse".into(), "Screen under the mouse pointer");
                ui.radio_value(&mut f.follow, "window".into(), "Screen of the window you are typing in");
            });
            row(ui, "Pill opacity (%)", "100 is solid; lower lets the screen show through.", |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.opacity_pct).desired_width(80.0));
            });
        });
    }

    fn cleanup(&mut self, ui: &mut egui::Ui) {
        let f = &mut self.form;
        let mut models = self.models.clone();
        if !models.contains(&f.model) {
            models.insert(0, f.model.clone());
        }
        egui::Grid::new("cleanup").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            row(ui, "", "", |ui| {
                ui.checkbox(&mut f.cleanup_enabled, "Clean up with the local model (fillers, punctuation, lists, tone)");
            });
            row(ui, "Model", "Installed Ollama models. Smaller is faster.", |ui| combo_text(ui, "model", &mut f.model, &models));
            row(ui, "Time limit (s)", "Past this, the raw transcript is pasted.", |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.timeout).desired_width(80.0));
            });
            row(ui, "Skip below (words)", "Very short phrases skip the model.", |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.skip_below).desired_width(80.0));
            });
            row(ui, "Ollama address", "", |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.ollama_url).desired_width(300.0));
            });
            row(ui, "Polish", "", |ui| {
                ui.radio_value(&mut f.polish, "proper".into(), "Proper English: slang and casual grammar become standard English");
                ui.radio_value(&mut f.polish, "light".into(), "Light: keep my wording, just remove fillers and fix punctuation");
            });
        });
    }

    fn output(&mut self, ui: &mut egui::Ui) {
        let f = &mut self.form;
        egui::Grid::new("output").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            row(ui, "", "", |ui| {
                ui.checkbox(&mut f.paste, "Paste at the cursor (the text always goes to the clipboard too)");
            });
            row(ui, "", "", |ui| {
                ui.checkbox(&mut f.append_space, "Add a space after single-line results");
            });
            row(ui, "", "", |ui| {
                ui.checkbox(&mut f.keep_history, "Keep a history of dictations (on this computer only)");
            });
            row(ui, "Real bullets in", "Tones whose apps get rich lists; others get \"- \" lines.", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (name, on) in f.rich.iter_mut() {
                        ui.checkbox(on, name.as_str());
                    }
                });
            });
        });
    }

    fn apps(&mut self, ui: &mut egui::Ui) {
        ui.label("Which tone each app gets");
        let tones = self.tone_names();
        let list_h = (ui.available_height() - 90.0).max(120.0);
        egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("rules").num_columns(3).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
            ui.strong("App or window title");
            ui.strong("Match on");
            ui.strong("Tone");
            ui.end_row();
            for (i, r) in self.form.rules.iter().enumerate() {
                if ui.selectable_label(self.rule_selected == Some(i), &r.matcher).clicked() {
                    self.rule_selected = Some(i);
                    self.rule_edit = r.clone();
                }
                ui.label(&r.kind);
                ui.label(&r.tone);
                ui.end_row();
            }
        });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.rule_edit.matcher).desired_width(220.0));
            egui::ComboBox::from_id_salt("kind").selected_text(self.rule_edit.kind.clone()).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.rule_edit.kind, "process".into(), "process");
                ui.selectable_value(&mut self.rule_edit.kind, "title".into(), "title");
            });
            egui::ComboBox::from_id_salt("tone").selected_text(self.rule_edit.tone.clone()).show_ui(ui, |ui| {
                for t in &tones {
                    ui.selectable_value(&mut self.rule_edit.tone, t.clone(), t);
                }
            });
            if ui.button("Add / update").clicked() {
                let mut r = self.rule_edit.clone();
                r.matcher = r.matcher.trim().to_string();
                if r.matcher.is_empty() || r.tone.is_empty() {
                    self.message = Some(("Enter an app or title and pick a tone.".into(), true));
                } else {
                    if r.kind == "process" {
                        r.matcher = r.matcher.to_lowercase();
                    }
                    match self.form.rules.iter_mut().find(|x| x.matcher == r.matcher && x.kind == r.kind) {
                        Some(x) => x.tone = r.tone,
                        None => self.form.rules.push(r),
                    }
                }
            }
            if ui.button("Remove").clicked() {
                if let Some(i) = self.rule_selected.take() {
                    if i < self.form.rules.len() {
                        self.form.rules.remove(i);
                    }
                }
            }
        });
        ui.label(egui::RichText::new("Pick a row to edit it. Process names look like \"outlook.exe\"; title rules match words in the window title (handy for browser tabs).").color(egui::Color32::from_gray(110)).small());
    }

    fn tones(&mut self, ui: &mut egui::Ui) {
        ui.label("What each tone means (instructions to the cleanup model)");
        let names = self.tone_names();
        egui::ComboBox::from_id_salt("tonepick").selected_text(self.tone_pick.clone()).show_ui(ui, |ui| {
            for t in &names {
                ui.selectable_value(&mut self.tone_pick, t.clone(), t);
            }
        });
        if let Some((_, text)) = self.form.tones.iter_mut().find(|(k, _)| *k == self.tone_pick) {
            ui.add(egui::TextEdit::multiline(text).desired_width(f32::INFINITY).desired_rows(8));
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_tone).hint_text("new tone name, e.g. formal").desired_width(200.0));
            if ui.button("New tone").clicked() {
                let name = self.new_tone.trim().to_lowercase().replace(' ', "-");
                if !name.is_empty() {
                    if !self.form.tones.iter().any(|(k, _)| *k == name) {
                        self.form.tones.push((name.clone(), "Describe how text should read in this tone.".into()));
                        self.form.rich.push((name.clone(), false));
                    }
                    self.tone_pick = name;
                    self.new_tone.clear();
                }
            }
            if ui.button("Delete tone").clicked() {
                let name = self.tone_pick.clone();
                let used: Vec<String> = self.form.rules.iter().filter(|r| r.tone == name).map(|r| r.matcher.clone()).collect();
                if name == "default" {
                    self.message = Some(("The default tone is needed and cannot be deleted.".into(), true));
                } else if !used.is_empty() {
                    self.message = Some((format!("'{name}' is still used by: {}.", used.join(", ")), true));
                } else {
                    self.form.tones.retain(|(k, _)| *k != name);
                    self.tone_pick = "default".into();
                }
            }
        });
    }

    fn personal(&mut self, ui: &mut egui::Ui) {
        let f = &mut self.form;
        let text_h = (ui.available_height() - 60.0).max(150.0);
        ui.columns(2, |c| {
            c[0].label("About you (sent to the local model)");
            egui::ScrollArea::vertical().id_salt("profile").max_height(text_h).auto_shrink([false, false]).show(&mut c[0], |ui| {
                ui.add_sized([ui.available_width(), text_h], egui::TextEdit::multiline(&mut f.profile));
            });
            c[1].label("Words to always spell your way (one per line)");
            egui::ScrollArea::vertical().id_salt("vocab").max_height(text_h).auto_shrink([false, false]).show(&mut c[1], |ui| {
                ui.add_sized([ui.available_width(), text_h], egui::TextEdit::multiline(&mut f.vocabulary));
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Glossary files (separate with ;)");
            ui.add(egui::TextEdit::singleline(&mut f.glossaries).desired_width(f32::INFINITY));
        });
    }
}

/// Opens the window and blocks until it closes. Returns the process exit code (3 = restart).
pub fn run(path: &Path, root: &Path) -> Result<i32> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path:?}"))?;
    let doc: DocumentMut = text.parse().with_context(|| format!("parsing {path:?}"))?;
    let form = Form::load(&doc, root);
    let mut mics = vec!["default".to_string()];
    let mut found = crate::audio::list_devices().unwrap_or_default();
    found.sort();
    found.dedup();
    mics.extend(found);
    let models = ollama_models(&form.ollama_url);
    let code = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
    let app = App {
        path: path.to_path_buf(),
        root: root.to_path_buf(),
        doc,
        form,
        // WC_SETTINGS_TAB opens on a given tab (used for screenshots).
        tab: match std::env::var("WC_SETTINGS_TAB").unwrap_or_default().as_str() {
            "cleanup" => Tab::Cleanup,
            "output" => Tab::Output,
            "apps" => Tab::Apps,
            "tones" => Tab::Tones,
            "personal" => Tab::Personal,
            _ => Tab::General,
        },
        mics,
        models,
        rule_edit: Rule { matcher: String::new(), kind: "process".into(), tone: String::new() },
        rule_selected: None,
        tone_pick: "default".into(),
        new_tone: String::new(),
        message: None,
        exit_code: code.clone(),
        frames: 0,
        shot: std::env::var_os("WC_SETTINGS_SHOT").map(PathBuf::from),
    };
    let mut viewport = egui::ViewportBuilder::default().with_title("Budgie settings").with_inner_size([760.0, 560.0]).with_min_inner_size([660.0, 500.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/budgie.png")) {
        viewport = viewport.with_icon(icon);
    }
    if app.shot.is_some() {
        viewport = viewport.with_position([-20000.0, -20000.0]).with_taskbar(false); // off screen: never over the user's work
    }
    let opts = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Budgie settings", opts, Box::new(|_| Ok(Box::new(app)))).map_err(|e| anyhow::anyhow!("settings window: {e}"))?;
    Ok(code.load(std::sync::atomic::Ordering::SeqCst))
}
