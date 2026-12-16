//! wisperclone-rs: hold a hotkey, speak, release; the text lands at the cursor and on the clipboard.
//! Rust port of the Python wisperclone (the specification, at ../wisperclone).

pub mod asr;
pub mod audio;
pub mod cleanup;
pub mod config;
pub mod context;
pub mod hotkey;
pub mod longform;
pub mod mel;
pub mod overlay;
pub mod personal;
pub mod richtext;
pub mod runtime;
pub mod session;
pub mod settings;
pub mod sounds;
pub mod tray;
pub mod win32;

/// Prints a line and appends it to the log file (%LOCALAPPDATA%\wisperclone-rs\wisperclone-rs.log).
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::runtime::log_line(&format!($($t)*)) };
}
