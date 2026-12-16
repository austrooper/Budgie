//! Finds ONNX Runtime and the CUDA/cuDNN DLLs. Phase 1-2 borrow them from the Python app's venv;
//! shipping them beside the exe is a Phase 5 task.

use anyhow::Result;
use ort::environment::Environment;
use std::path::{Path, PathBuf};

pub fn init(python_root: &Path) -> Result<Environment> {
    let site = python_root.join(".venv").join("Lib").join("site-packages");
    let nv = site.join("nvidia");
    let capi = site.join("onnxruntime").join("capi");
    let mut paths = vec![nv.join("cu13").join("bin").join("x86_64"), nv.join("cudnn").join("bin"), capi.clone()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    // SAFETY: called once at start-up, before any thread that reads the environment.
    unsafe { std::env::set_var("PATH", std::env::join_paths(paths)?) };
    Ok(ort::init_from(capi.join("onnxruntime.dll"))?.build()?)
}

/// Directory for the Rust app's own logs and recovery files (never the Python app's).
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("wisperclone-rs")
}

pub fn log_path() -> PathBuf {
    data_dir().join("wisperclone-rs.log")
}

pub fn log_line(msg: &str) {
    println!("{msg}");
    let p = log_path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        use std::io::Write;
        let _ = writeln!(f, "{} {msg}", now_iso());
    }
}

/// Local time as YYYY-MM-DDTHH:MM:SS (as Python's datetime.now().isoformat(timespec="seconds")).
pub fn now_iso() -> String {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
