//! On-screen status pill. Never takes focus and ignores the mouse, so the cursor stays where the
//! text will be pasted. Port of overlay.py: same layout, colours, waveform, timings and safety nets.
//!
//! A per-pixel-alpha layered window drawn with tiny-skia (shapes) and ab_glyph (Segoe UI text),
//! on its own thread with a 16 ms timer. Other threads call the public methods, which only queue.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use std::f32::consts::PI;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const W: f32 = 380.0;
const H: f32 = 58.0;
/// Wider pill while the voice ticker shows words.
const W_LIVE: f32 = 600.0;
const WAVE_BARS: usize = 19;
const WAVE_BAR_W: f32 = 4.4;
const WAVE_GAP: f32 = 3.2;
const WAVE_GAIN: f32 = 5.5;
const WAVE_SPEED: f32 = 1.5;
const ATTACK: f32 = 0.16;
const RELEASE: f32 = 0.03;

type Rgb = (u8, u8, u8);
const BG: Rgb = (0x1d, 0x1d, 0x20);
const FG: Rgb = (0xf2, 0xf2, 0xf2);
const DIM: Rgb = (0x9a, 0x9a, 0xa2);
const RED: Rgb = (0xff, 0x45, 0x3a);
const AMBER: Rgb = (0xff, 0xb3, 0x40);
const GREEN: Rgb = (0x32, 0xd7, 0x4b);
const BLUE: Rgb = (0x64, 0xa8, 0xff);
const BLUE_DIM: Rgb = (0x2b, 0x4a, 0x75);
const WAVE_COLD: Rgb = (0x4b, 0x55, 0x63);
const WAVE_HOT: Rgb = (0x67, 0xe8, 0xf9);

enum Msg {
    Recording(String),
    Locked,
    Working(String),
    Done(String, String),
    Notice(String, f32),
    Live(String),
    Quit,
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Hidden,
    Recording,
    Working,
    Done,
}

pub struct Overlay {
    tx: Mutex<Sender<Msg>>,
}

type LevelFn = Box<dyn Fn() -> f32 + Send>;
type RecFn = Box<dyn Fn() -> bool + Send>;

struct Pill {
    hwnd: HWND,
    rx: Receiver<Msg>,
    level: LevelFn,
    is_recording: RecFn,
    follow_window: bool,
    opacity: f32,
    phase: Phase,
    last_phase: Phase,
    phase_since: Instant,
    label: String,
    detail: String,
    /// Voice ticker: words heard so far while recording (empty = normal-width pill).
    live: String,
    color: Rgb,
    smooth: f32,
    alpha: f32,
    hide_at: Option<Instant>,
    started: Instant,
    scale: f32,
    pos: (i32, i32),
    t0: Instant,
    title_font: FontVec,
    detail_font: FontVec,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn load_font(names: &[&str]) -> FontVec {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for n in names {
        if let Ok(b) = std::fs::read(format!("{dir}\\Fonts\\{n}")) {
            if let Ok(f) = FontVec::try_from_vec(b) {
                return f;
            }
        }
    }
    panic!("no Segoe UI font found in {dir}\\Fonts");
}

fn color(c: Rgb, a: f32) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn clip(text: &str, n: usize) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= n { t } else { t.chars().take(n - 1).collect::<String>() + "…" }
}

impl Overlay {
    /// Starts the pill thread. `level` is the microphone loudness; `is_recording` the recorder's truth.
    pub fn start(level: LevelFn, is_recording: RecFn, follow: &str, opacity: f32) -> Overlay {
        let (tx, rx) = channel();
        let follow_window = follow == "window";
        std::thread::Builder::new()
            .name("pill".into())
            .spawn(move || run(rx, level, is_recording, follow_window, opacity.clamp(0.3, 1.0)))
            .expect("pill thread");
        Overlay { tx: Mutex::new(tx) }
    }

    fn send(&self, m: Msg) {
        let _ = self.tx.lock().unwrap().send(m);
    }
    pub fn recording(&self, app_label: &str) {
        self.send(Msg::Recording(app_label.into()));
    }
    pub fn locked(&self) {
        self.send(Msg::Locked);
    }
    pub fn working(&self, text: &str) {
        self.send(Msg::Working(text.into()));
    }
    pub fn done(&self, text: &str, kind: &str) {
        self.send(Msg::Done(text.into(), kind.into()));
    }
    pub fn notice(&self, text: &str, seconds: f32) {
        self.send(Msg::Notice(text.into(), seconds));
    }
    /// Voice ticker text; ignored unless the pill is showing "Listening".
    pub fn live(&self, text: &str) {
        self.send(Msg::Live(text.into()));
    }
    pub fn quit(&self) {
        self.send(Msg::Quit);
    }
}

thread_local! {
    static PILL: std::cell::RefCell<Option<Pill>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_TIMER {
        let quit = PILL.with(|p| p.borrow_mut().as_mut().map(|p| p.tick()).unwrap_or(false));
        if quit {
            unsafe { DestroyWindow(hwnd) };
        }
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run(rx: Receiver<Msg>, level: LevelFn, is_recording: RecFn, follow_window: bool, opacity: f32) {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide("wisperclone-rs-pill");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let ex = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, class.as_ptr(), wide("wisperclone pill").as_ptr(), WS_POPUP, 0, 0, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        let now = Instant::now();
        PILL.with(|p| {
            *p.borrow_mut() = Some(Pill {
                hwnd, rx, level, is_recording, follow_window, opacity,
                phase: Phase::Hidden, last_phase: Phase::Hidden, phase_since: now,
                label: String::new(), detail: String::new(), live: String::new(), color: FG, smooth: 0.0, alpha: 0.0,
                hide_at: None, started: now, scale: 1.0, pos: (0, 0), t0: now,
                title_font: load_font(&["seguisb.ttf", "segoeui.ttf"]),
                detail_font: load_font(&["segoeui.ttf"]),
            })
        });
        SetTimer(hwnd, 1, 16, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

impl Pill {
    fn width(&self) -> f32 {
        if self.phase == Phase::Recording && !self.live.is_empty() { W_LIVE } else { W }
    }

    /// The end of `s` that fits in `max_w` pixels, with "…" in front when cut: a ticker shows the newest words.
    fn tail_fit(&self, font: &FontVec, px: f32, s: &str, max_w: f32) -> String {
        let sf = font.as_scaled(PxScale::from(px));
        let width = |t: &str| t.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum::<f32>();
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if width(&s) <= max_w {
            return s;
        }
        let ell = width("… ");
        let mut out: Vec<char> = Vec::new();
        let mut w = 0.0;
        for c in s.chars().rev() {
            let cw = sf.h_advance(sf.glyph_id(c));
            if w + cw + ell > max_w {
                break;
            }
            w += cw;
            out.push(c);
        }
        let tail: String = out.into_iter().rev().collect();
        // Start on a whole word when there is one.
        let tail = match tail.split_once(' ') { Some((_, rest)) if !rest.is_empty() => rest.to_string(), _ => tail };
        format!("… {tail}")
    }

    fn place(&mut self) {
        unsafe {
            let mon = if self.follow_window {
                MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST)
            } else {
                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
            };
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) != 0 || dx == 0 {
                dx = 96;
            }
            self.scale = dx as f32 / 96.0;
            let (ww, hh) = ((self.width() * self.scale) as i32, (H * self.scale) as i32);
            let w: RECT = mi.rcWork;
            self.pos = ((w.left + w.right - ww) / 2, w.bottom - hh - (28.0 * self.scale) as i32);
        }
    }

    fn handle(&mut self, m: Msg) -> bool {
        let now = Instant::now();
        match m {
            Msg::Recording(app) => {
                self.live.clear();
                self.phase = Phase::Recording;
                self.place();
                (self.phase, self.label, self.detail, self.color) = (Phase::Recording, "Listening".into(), app, RED);
                self.started = now;
                self.hide_at = None;
            }
            Msg::Locked => {
                self.label = "Hands-free".into();
                self.detail = "press again to stop".into();
            }
            Msg::Live(text) => {
                if self.phase == Phase::Recording {
                    let was_empty = self.live.is_empty();
                    self.live = text;
                    if was_empty {
                        self.place(); // the pill just got wider: centre it again
                    }
                }
            }
            Msg::Working(text) => {
                let was_live = !self.live.is_empty();
                self.live.clear();
                if self.phase == Phase::Hidden || was_live {
                    self.place();
                }
                (self.phase, self.label, self.detail, self.color) = (Phase::Working, text, String::new(), BLUE);
                self.hide_at = None;
            }
            Msg::Done(text, kind) => {
                self.phase = Phase::Done;
                let (c, l) = match kind.as_str() {
                    "warn" => (AMBER, "Pasted raw"),
                    "empty" => (DIM, "Nothing heard"),
                    "prompt" => (GREEN, "Pasted as prompt"),
                    _ => (GREEN, "Pasted"),
                };
                (self.color, self.label) = (c, l.to_string());
                self.detail = text;
                let secs = if kind == "ok" || kind == "prompt" { 1.6 } else { 2.8 };
                self.hide_at = Some(now + std::time::Duration::from_secs_f32(secs));
            }
            Msg::Notice(text, secs) => {
                self.live.clear();
                self.place();
                (self.phase, self.label, self.detail, self.color) = (Phase::Done, text, String::new(), BLUE);
                self.hide_at = Some(now + std::time::Duration::from_secs_f32(secs));
            }
            Msg::Quit => return true,
        }
        false
    }

    /// One frame. Returns true to quit.
    fn tick(&mut self) -> bool {
        while let Ok(m) = self.rx.try_recv() {
            if self.handle(m) {
                return true;
            }
        }
        let now = Instant::now();
        if self.phase == Phase::Done && self.hide_at.is_some_and(|t| now >= t) {
            self.phase = Phase::Hidden;
        }
        // Safety net: never leave the pill stuck.
        if self.phase != self.last_phase {
            self.last_phase = self.phase;
            self.phase_since = now;
        }
        let in_phase = now.duration_since(self.phase_since).as_secs_f32();
        if self.phase == Phase::Recording && !(self.is_recording)() && in_phase > 1.5 {
            self.phase = Phase::Hidden;
        }
        if self.phase == Phase::Working && self.label != "Loading models" && in_phase > 30.0 {
            self.phase = Phase::Hidden;
        }
        if self.phase == Phase::Recording {
            let lvl = ((self.level)().sqrt() * WAVE_GAIN).min(1.0);
            let k = if lvl > self.smooth { ATTACK } else { RELEASE };
            self.smooth += (lvl - self.smooth) * k;
        } else {
            self.smooth *= 0.9;
        }
        let target = if self.phase == Phase::Hidden { 0.0 } else { self.opacity };
        self.alpha += (target - self.alpha) * 0.35;
        if (self.alpha - target).abs() < 0.02 {
            self.alpha = target;
        }
        if self.alpha > 0.0 {
            self.present(now);
        } else {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
        false
    }

    fn text(&self, pm: &mut Pixmap, font: &FontVec, px: f32, x: f32, cy: f32, s: &str, c: Rgb) {
        let sf = font.as_scaled(PxScale::from(px));
        let baseline = cy + (sf.ascent() + sf.descent()) / 2.0;
        let mut pen = x;
        let mut prev = None;
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let data = pm.pixels_mut();
        for ch in s.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            let g = id.with_scale_and_position(sf.scale(), point(pen, baseline));
            pen += sf.h_advance(id);
            prev = Some(id);
            let Some(og) = font.outline_glyph(g) else { continue };
            let b = og.px_bounds();
            og.draw(|gx, gy, cov| {
                let (xx, yy) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if xx < 0 || yy < 0 || xx >= w || yy >= h || cov <= 0.0 {
                    return;
                }
                let i = (yy * w + xx) as usize;
                let d = data[i];
                let a = cov.min(1.0);
                // source-over in premultiplied space
                let blend = |src: u8, dst: u8| (src as f32 * a + dst as f32 * (1.0 - a)).round() as u8;
                let na = (255.0 * a + d.alpha() as f32 * (1.0 - a)).round() as u8;
                if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(blend(c.0, d.red()), blend(c.1, d.green()), blend(c.2, d.blue()), na) {
                    data[i] = p;
                }
            });
        }
    }

    fn render(&self, now: Instant) -> Pixmap {
        let s = self.scale;
        let (ww, hh) = ((self.width() * s) as u32, (H * s) as u32);
        let mut pm = Pixmap::new(ww, hh).unwrap();
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        let r = hh as f32 / 2.0;
        paint.set_color(color(BG, 1.0));
        let mut pb = PathBuilder::new();
        pb.push_circle(r, r, r);
        pb.push_circle(ww as f32 - r, r, r);
        pb.push_rect(tiny_skia::Rect::from_xywh(r, 0.0, ww as f32 - 2.0 * r, hh as f32).unwrap());
        pm.fill_path(&pb.finish().unwrap(), &paint, FillRule::Winding, Transform::identity(), None);

        let (cx, cy) = (24.0 * s, hh as f32 / 2.0);
        let t = now.duration_since(self.t0).as_secs_f32();
        let dot = |pm: &mut Pixmap, d: f32, c: Rgb| {
            let mut p = Paint { anti_alias: true, ..Default::default() };
            p.set_color(color(c, 1.0));
            if let Some(path) = PathBuilder::from_circle(cx, cy, d) {
                pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            }
        };
        match self.phase {
            Phase::Recording => dot(&mut pm, 6.0 * s * (0.75 + 0.25 * (now.duration_since(self.started).as_secs_f32() * 6.0).sin()), RED),
            Phase::Working => dot(&mut pm, 6.0 * s * (0.8 + 0.2 * (t * 3.0).sin()), BLUE),
            _ => {
                dot(&mut pm, 6.0 * s, self.color);
                if self.color == GREEN {
                    let mut pb = PathBuilder::new();
                    pb.move_to(cx - 3.0 * s, cy);
                    pb.line_to(cx - 0.5 * s, cy + 2.5 * s);
                    pb.line_to(cx + 3.5 * s, cy - 2.5 * s);
                    let mut p = Paint { anti_alias: true, ..Default::default() };
                    p.set_color(color(BG, 1.0));
                    let st = Stroke { width: (1.8 * s).max(1.0), line_cap: LineCap::Round, ..Default::default() };
                    pm.stroke_path(&pb.finish().unwrap(), &p, &st, Transform::identity(), None);
                }
            }
        }
        let tx = 44.0 * s;
        let (title_px, detail_px) = (14.0 * s * 1.0, 12.0 * s);
        match self.phase {
            Phase::Recording if !self.live.is_empty() => {
                // Voice ticker: status and app on top, the newest words heard below, left of the waveform.
                let top = if self.detail.is_empty() { self.label.clone() } else { format!("{} · {}", self.label, clip(&self.detail, 40)) };
                self.text(&mut pm, &self.detail_font, detail_px, tx, cy - 9.0 * s, &top, DIM);
                let span = WAVE_BARS as f32 * WAVE_BAR_W * s + (WAVE_BARS - 1) as f32 * WAVE_GAP * s;
                let max_w = pm.width() as f32 - (26.0 * s).floor() - span - 14.0 * s - tx;
                let line = self.tail_fit(&self.title_font, title_px, &self.live, max_w);
                self.text(&mut pm, &self.title_font, title_px, tx, cy + 8.0 * s, &line, FG);
                self.wave(&mut pm, t, self.smooth, WAVE_COLD, WAVE_HOT);
            }
            Phase::Recording => {
                self.text(&mut pm, &self.title_font, title_px, tx, cy - 8.0 * s, &self.label, FG);
                if !self.detail.is_empty() {
                    self.text(&mut pm, &self.detail_font, detail_px, tx, cy + 9.0 * s, &clip(&self.detail, 26), DIM);
                }
                self.wave(&mut pm, t, self.smooth, WAVE_COLD, WAVE_HOT);
            }
            Phase::Working => {
                self.text(&mut pm, &self.title_font, title_px, tx, cy, &self.label, FG);
                self.wave(&mut pm, t, 0.22, BLUE_DIM, BLUE);
            }
            _ => {
                if self.detail.is_empty() {
                    self.text(&mut pm, &self.title_font, title_px, tx, cy, &self.label, FG);
                } else {
                    self.text(&mut pm, &self.title_font, title_px, tx, cy - 8.0 * s, &self.label, FG);
                    self.text(&mut pm, &self.detail_font, detail_px, tx, cy + 9.0 * s, &clip(&self.detail, 44), DIM);
                }
            }
        }
        pm
    }

    /// Mirrored waveform: rounded bars, tallest in the middle, with a slow travelling ripple.
    fn wave(&self, pm: &mut Pixmap, t: f32, amp: f32, cold: Rgb, hot: Rgb) {
        let s = self.scale;
        let (ww, hh) = (pm.width() as f32, pm.height() as f32);
        let (bw, gap) = (WAVE_BAR_W * s, WAVE_GAP * s);
        let span = WAVE_BARS as f32 * bw + (WAVE_BARS - 1) as f32 * gap;
        let x0 = ww - (26.0 * s).floor() - span;
        let cy = hh / 2.0;
        let max_h = hh - 14.0 * s;
        let mid = (WAVE_BARS - 1) as f32 / 2.0;
        for i in 0..WAVE_BARS {
            let d = (i as f32 - mid).abs();
            let pos = d / mid;
            let envelope = 0.25 + 0.75 * (pos * PI / 2.0).cos().powi(2);
            let ripple = 0.6 + 0.4 * (t * WAVE_SPEED - d * 0.55).sin();
            let h = bw.max((0.08 + 0.92 * amp * envelope * ripple) * max_h);
            let c = mix(cold, hot, (amp * 1.4).min(1.0) * (1.0 - 0.5 * pos));
            let x = x0 + i as f32 * (bw + gap) + bw / 2.0;
            let mut pb = PathBuilder::new();
            pb.move_to(x, cy - h / 2.0 + bw / 2.0);
            pb.line_to(x, cy + h / 2.0 - bw / 2.0 + 0.01);
            let mut p = Paint { anti_alias: true, ..Default::default() };
            p.set_color(color(c, 1.0));
            let st = Stroke { width: bw, line_cap: LineCap::Round, ..Default::default() };
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &p, &st, Transform::identity(), None);
            }
        }
    }

    /// Draws the frame into the layered window with per-pixel alpha.
    fn present(&self, now: Instant) {
        let pm = self.render(now);
        // WC_PILL_PNG_DIR: save one frame per pill text, for checking the drawing without a screen grab.
        if let Some(dir) = std::env::var_os("WC_PILL_PNG_DIR") {
            let name: String = format!("{}-{}-{}", self.label, self.detail, self.live.len()).chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(50).collect();
            let p = std::path::Path::new(&dir).join(format!("{name}.png"));
            if !p.exists() && self.alpha >= self.opacity {
                let _ = pm.save_png(&p);
            }
        }
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if !dib.is_null() && !bits.is_null() {
                // tiny-skia is premultiplied RGBA; the layered window wants premultiplied BGRA.
                let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
                for (d, p) in dst.chunks_exact_mut(4).zip(pm.pixels()) {
                    d[0] = p.blue();
                    d[1] = p.green();
                    d[2] = p.red();
                    d[3] = p.alpha();
                }
                let old = SelectObject(mem, dib);
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: (self.alpha * 255.0) as u8, AlphaFormat: 1 };
                let pos = POINT { x: self.pos.0, y: self.pos.1 };
                let size = SIZE { cx: w, cy: h };
                let src = POINT { x: 0, y: 0 };
                UpdateLayeredWindow(self.hwnd, screen, &pos, &size, mem, &src, 0, &blend, ULW_ALPHA);
                SelectObject(mem, old);
                DeleteObject(dib);
                SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }
}
