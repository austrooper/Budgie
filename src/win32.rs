//! Windows APIs: low-level keyboard hook, SendInput, clipboard, foreground app, single instance.
//! Port of win32.py.

use anyhow::{Result, bail};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, GetLastError, HANDLE, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MapVirtualKeyW, SendInput};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const CF_UNICODETEXT: u32 = 13;
const OUR_INJECTION_TAG: usize = 0x5749_5350; // "WISP"
const VK_CONTROL: u16 = 0x11;
const VK_V: u16 = 0x56;
const VK_UNASSIGNED: u16 = 0xE8;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// ---------------------------------------------------------------- keyboard hook

type KeyFn = Box<dyn Fn(u32, bool) -> bool + Send + Sync>;
static ON_KEY: OnceLock<KeyFn> = OnceLock::new();

unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == 0 {
        let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let msg = wparam as u32;
        let injected = kb.flags & LLKHF_INJECTED != 0;
        if !injected && matches!(msg, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
            if let Some(f) = ON_KEY.get() {
                let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(kb.vkCode, down))).unwrap_or(false) {
                    return 1;
                }
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Installs the low-level keyboard hook (once per process) and pumps messages on the calling thread
/// until `stop_hook`. `on_key(vk, is_down) -> swallow` must return fast.
pub fn run_hook(on_key: KeyFn, thread_id: &std::sync::atomic::AtomicU32) -> Result<()> {
    if ON_KEY.set(on_key).is_err() {
        bail!("keyboard hook already installed");
    }
    unsafe {
        thread_id.store(GetCurrentThreadId(), std::sync::atomic::Ordering::SeqCst);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), GetModuleHandleW(std::ptr::null()), 0);
        if hook.is_null() {
            bail!("SetWindowsHookExW failed: {}", GetLastError());
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
    }
    Ok(())
}

pub fn stop_hook(thread_id: u32) {
    if thread_id != 0 {
        unsafe { PostThreadMessageW(thread_id, WM_QUIT, 0, 0) };
    }
}

// ---------------------------------------------------------------- input

fn key(vk: u16, up: bool) -> INPUT {
    // Include the scan code, as a real keyboard does: new Outlook's editor ignores VK-only input.
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: unsafe { MapVirtualKeyW(vk as u32, 0) } as u16,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: OUR_INJECTION_TAG,
            },
        },
    }
}

fn send_keys(events: &[(u16, bool)]) -> Result<()> {
    let inputs: Vec<INPUT> = events.iter().map(|&(vk, up)| key(vk, up)).collect();
    let n = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() {
        bail!("SendInput sent {n} of {} events", inputs.len());
    }
    Ok(())
}

pub fn tap_unassigned_key() {
    let _ = send_keys(&[(VK_UNASSIGNED, false), (VK_UNASSIGNED, true)]);
}

fn is_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}

/// Ctrl+V. Waits up to 1 s for physically held modifiers to come up first.
pub fn send_paste() -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(1);
    while [0x10, 0x11, 0x12, 0x5B, 0x5C].iter().any(|&k| is_down(k)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(60));
    send_keys(&[(VK_CONTROL, false)])?;
    std::thread::sleep(Duration::from_millis(20));
    send_keys(&[(VK_V, false), (VK_V, true)])?;
    std::thread::sleep(Duration::from_millis(20));
    send_keys(&[(VK_CONTROL, true)])
}

// ---------------------------------------------------------------- clipboard

/// Windows "HTML Format" payload: a header of byte offsets, then UTF-8 HTML.
pub fn cf_html(fragment: &str) -> Vec<u8> {
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let (pre, post) = ("<html><body><!--StartFragment-->", "<!--EndFragment--></body></html>");
    let h = head(0, 0, 0, 0).len();
    let start_frag = h + pre.len();
    let end_frag = start_frag + fragment.len();
    let end = end_frag + post.len();
    let mut out = format!("{}{pre}{fragment}{post}", head(h, end, start_frag, end_frag)).into_bytes();
    out.push(0);
    out
}

unsafe fn put(fmt: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len());
        if h.is_null() {
            bail!("GlobalAlloc failed");
        }
        let p = GlobalLock(h) as *mut u8;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        GlobalUnlock(h);
        if SetClipboardData(fmt, h as HANDLE).is_null() {
            GlobalFree(h);
            bail!("SetClipboardData failed: {}", GetLastError());
        }
    }
    Ok(())
}

/// Plain text always; HTML too when given, so rich editors paste real lists.
pub fn set_clipboard_text(text: &str, html: Option<&str>) -> Result<()> {
    unsafe {
        let mut open = false;
        for _ in 0..20 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                open = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if !open {
            bail!("clipboard is busy");
        }
        let r = (|| {
            EmptyClipboard();
            let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
            let bytes: Vec<u8> = crlf.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect();
            put(CF_UNICODETEXT, &bytes)?;
            if let Some(h) = html {
                put(RegisterClipboardFormatW(wide("HTML Format").as_ptr()), &cf_html(h))?;
            }
            Ok(())
        })();
        CloseClipboard();
        r
    }
}

// ---------------------------------------------------------------- single instance

/// True if no other copy holds the named mutex. Windows frees it when the process exits.
/// wait_seconds > 0 keeps trying (used by Restart while the old copy shuts down).
pub fn claim_single_instance(name: &str, wait_seconds: f64) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(wait_seconds);
    loop {
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, wide(&format!("Local\\{name}")).as_ptr());
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true; // handle never closed: held for the life of the process
            }
            CloseHandle(h); // our handle would otherwise keep the mutex alive
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------- foreground app

/// (process exe name in lower case, window title) of the focused window.
pub fn foreground_app() -> (String, String) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return (String::new(), String::new());
        }
        let n = GetWindowTextLengthW(hwnd);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), n + 1);
        let title = String::from_utf16_lossy(&buf[..got.max(0) as usize]);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut exe = String::new();
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut size = 1024u32;
            let mut path = vec![0u16; size as usize];
            if QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut size) != 0 {
                let full = String::from_utf16_lossy(&path[..size as usize]);
                exe = full.rsplit('\\').next().unwrap_or("").to_lowercase();
            }
            CloseHandle(h);
        }
        (exe, title)
    }
}
