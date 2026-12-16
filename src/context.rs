//! Which app the user is dictating into, and the tone it calls for.

use crate::config::Config;

#[derive(Clone, Debug)]
pub struct Target {
    pub exe: String,
    pub title: String,
    pub style_name: String,
    pub style: String,
}

impl Target {
    pub fn for_app(cfg: &Config, exe: &str, title: &str) -> Self {
        let mut name = cfg.apps.get(exe).cloned().unwrap_or_else(|| "default".into());
        let lowered = title.to_lowercase();
        for (needle, style) in &cfg.titles {
            if lowered.contains(&needle.to_lowercase()) {
                if let Some(s) = style.as_str() {
                    name = s.to_string();
                }
                break;
            }
        }
        let style = cfg.styles.get(&name).or_else(|| cfg.styles.get("default")).cloned().unwrap_or_default();
        Self { exe: exe.into(), title: title.into(), style_name: name, style }
    }

    pub fn foreground(cfg: &Config) -> Self {
        let (exe, title) = crate::win32::foreground_app();
        Self::for_app(cfg, &exe, &title)
    }

    pub fn label(&self) -> String {
        let name = self.exe.strip_suffix(".exe").unwrap_or(&self.exe);
        format!("{} · {}", if name.is_empty() { "unknown app" } else { name }, self.style_name)
    }
}
