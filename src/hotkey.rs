//! Hold-to-talk hotkey with tap-to-lock, plus an optional hands-free toggle key.
//!
//! Hold the combo: records until you let go. Tap it (under `tap_seconds`): stays on until the next press.
//! Toggle key: press once to start hands-free, press again to stop. Port of hotkey.py.

use anyhow::{Result, bail};
use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Start,
    Stop,
    Lock,
}

type Combo = Vec<Vec<u32>>;
const MENU_KEYS: [u32; 5] = [0x5B, 0x5C, 0x12, 0xA4, 0xA5]; // Win and Alt

fn key_names(name: &str) -> Option<Vec<u32>> {
    Some(match name {
        "ctrl" => vec![0x11, 0xA2, 0xA3],
        "left ctrl" => vec![0xA2],
        "right ctrl" => vec![0xA3],
        "alt" => vec![0x12, 0xA4, 0xA5],
        "left alt" => vec![0xA4],
        "right alt" => vec![0xA5],
        "shift" => vec![0x10, 0xA0, 0xA1],
        "left shift" => vec![0xA0],
        "right shift" => vec![0xA1],
        "win" => vec![0x5B, 0x5C],
        "space" => vec![0x20],
        "caps lock" => vec![0x14],
        "scroll lock" => vec![0x91],
        "pause" => vec![0x13],
        "insert" => vec![0x2D],
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
                if (1..=24).contains(&n) {
                    return Some(vec![0x6F + n]);
                }
            }
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some(ch), None) if ch.is_ascii_lowercase() => vec![ch.to_ascii_uppercase() as u32],
                (Some(ch), None) if ch.is_ascii_digit() => vec![ch as u32],
                _ => return None,
            }
        }
    })
}

pub fn parse_combo(spec: &str) -> Result<Combo> {
    spec.split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .map(|p| key_names(&p).ok_or_else(|| anyhow::anyhow!("unknown key {p:?} in hotkey {spec:?}")))
        .collect()
}

/// True if pressing combo `a` can also complete combo `b` (every key of b is part of a).
fn covers(a: &Combo, b: &Combo) -> bool {
    b.iter().all(|pb| a.iter().any(|pa| pb.iter().any(|k| pa.contains(k))))
}

/// The hands-free key must not contain, or be contained in, the hold-to-talk key.
pub fn check_pair(combo: &str, toggle: &str) -> Result<()> {
    let (a, b) = (parse_combo(combo)?, parse_combo(toggle)?);
    if covers(&a, &b) || covers(&b, &a) {
        bail!("the hands-free key {toggle:?} overlaps the hold-to-talk key {combo:?}; pick one that shares fewer keys");
    }
    Ok(())
}

pub struct PushToTalk {
    parts: Combo,
    toggle_parts: Combo,
    all_keys: HashSet<u32>,
    toggle_has_menu: bool,
    all_has_menu: bool,
    tap: Duration,
    down: HashSet<u32>,
    /// false = paused; key state is still tracked.
    pub enabled: bool,
    pub recording: bool,
    locked: bool,
    pressed_at: Instant,
    tap_unassigned: Box<dyn Fn() + Send>,
    tx: Sender<Event>,
}

impl PushToTalk {
    pub fn new(spec: &str, toggle: &str, tap_seconds: f64, tap_unassigned: Box<dyn Fn() + Send>, tx: Sender<Event>) -> Result<Self> {
        let parts = parse_combo(spec)?;
        let toggle_parts = if toggle.trim().is_empty() { vec![] } else { parse_combo(toggle)? };
        if !toggle.trim().is_empty() {
            check_pair(spec, toggle)?;
        }
        let all_keys: HashSet<u32> = parts.iter().chain(&toggle_parts).flatten().copied().collect();
        let toggle_has_menu = toggle_parts.iter().flatten().any(|k| MENU_KEYS.contains(k));
        let all_has_menu = all_keys.iter().any(|k| MENU_KEYS.contains(k));
        Ok(Self {
            parts, toggle_parts, all_keys, toggle_has_menu, all_has_menu,
            tap: Duration::from_secs_f64(tap_seconds), down: HashSet::new(), enabled: true,
            recording: false, locked: false, pressed_at: Instant::now(), tap_unassigned, tx,
        })
    }

    fn active(&self, parts: &Combo) -> bool {
        !parts.is_empty() && parts.iter().all(|p| p.iter().any(|k| self.down.contains(k)))
    }

    fn fire(&self, e: Event) {
        let _ = self.tx.send(e);
    }

    /// Called for every physical key event. Never swallows keys (returns false).
    /// Runs on the hook thread: must only update state and enqueue events.
    pub fn on_key(&mut self, vk: u32, is_down: bool) -> bool {
        if !self.all_keys.contains(&vk) {
            return false;
        }
        let (was, t_was) = (self.active(&self.parts), self.active(&self.toggle_parts));
        if is_down {
            self.down.insert(vk);
        } else {
            self.down.remove(&vk);
        }
        let (now, t_now) = (self.active(&self.parts), self.active(&self.toggle_parts));

        if t_now && !t_was {
            if self.toggle_has_menu {
                (self.tap_unassigned)();
            }
            if self.recording {
                self.recording = false;
                self.locked = false;
                self.fire(Event::Stop);
            } else if self.enabled {
                self.recording = true;
                self.locked = true;
                self.fire(Event::Start);
                self.fire(Event::Lock);
            }
            return false;
        }
        if now && !was && !self.enabled && !self.recording {
            return false;
        }
        if now && !was {
            if self.all_has_menu {
                // A key event while Win/Alt is down stops their release opening Start / the menu bar.
                (self.tap_unassigned)();
            }
            if self.recording && self.locked {
                self.recording = false;
                self.locked = false;
                self.fire(Event::Stop);
            } else if !self.recording {
                self.recording = true;
                self.pressed_at = Instant::now();
                self.fire(Event::Start);
            }
        } else if was && !now && self.recording && !self.locked {
            if self.pressed_at.elapsed() < self.tap {
                self.locked = true;
                self.fire(Event::Lock);
            } else {
                self.recording = false;
                self.fire(Event::Stop);
            }
        }
        false
    }
}
