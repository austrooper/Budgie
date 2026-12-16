//! System tray icon and menu in plain Win32. Port of tray.py.
//!
//! Runs its own window and message loop on a background thread. The icon is the parrot (embedded
//! from assets/), coloured by state: loading (grey), ready (white, dark on a light taskbar),
//! recording (red), working (blue), paused (amber).

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, RRF_RT_REG_DWORD,
};
use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_READD: u32 = WM_APP + 2;
const WM_REFRESH: u32 = WM_APP + 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Loading,
    Ready,
    Recording,
    Working,
    Paused,
}

const STATES: [(State, &[u8]); 5] = [
    (State::Loading, include_bytes!("../assets/tray-loading.ico")),
    (State::Ready, include_bytes!("../assets/tray-ready.ico")),
    (State::Recording, include_bytes!("../assets/tray-recording.ico")),
    (State::Working, include_bytes!("../assets/tray-working.ico")),
    (State::Paused, include_bytes!("../assets/tray-paused.ico")),
];
const READY_LIGHT: &[u8] = include_bytes!("../assets/tray-ready-light.ico");

/// A menu entry: a label (computed when the menu opens, with Win32 flags such as MF_CHECKED or
/// MF_GRAYED) and an action run on its own thread. None is a separator.
pub type Label = Box<dyn Fn() -> (String, u32) + Send + Sync>;
pub type Action = Arc<dyn Fn() + Send + Sync>;
pub type MenuItem = Option<(Label, Option<Action>)>;

struct Shared {
    title: String,
    state: State,
    tip: String,
    menu: Vec<MenuItem>,
    icons: Vec<(State, isize)>,
}

static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
static HWND_: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub struct Tray;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Picks the image closest to `size` from an .ico file and makes an HICON from it.
pub fn icon_from_ico(ico: &[u8], size: i32) -> isize {
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(i32, usize, usize)> = None; // (distance, offset, length)
    for i in 0..count {
        let e = &ico[6 + i * 16..6 + (i + 1) * 16];
        let w = if e[0] == 0 { 256 } else { e[0] as i32 };
        let len = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let off = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let d = if w >= size { w - size } else { (size - w) * 4 }; // prefer scaling down
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, off, len));
        }
    }
    let Some((_, off, len)) = best else { return 0 };
    unsafe { CreateIconFromResourceEx(ico[off..off + len].as_ptr(), len as u32, 1, 0x0003_0000, size, size, 0) as isize }
}

fn light_taskbar() -> bool {
    let mut v: u32 = 0;
    let mut n = 4u32;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("SystemUsesLightTheme");
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v as *mut u32 as *mut _, &mut n)
    };
    r == 0 && v == 1
}

/// Windows 11 hides new tray icons in the overflow. Explorer keeps one entry per icon under
/// HKCU\Control Panel\NotifyIconSettings; IsPromoted=1 shows it on the taskbar. Set it only when
/// absent, so a later "hide" by the user sticks. Explorer creates the entry a moment after the icon
/// is added, so retry briefly.
fn promote_tray_entry(prefix: &str) -> String {
    let root = wide(r"Control Panel\NotifyIconSettings");
    for _ in 0..20 {
        unsafe {
            let mut base: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, root.as_ptr(), 0, KEY_READ, &mut base) == 0 {
                let mut i = 0;
                loop {
                    let mut name = [0u16; 256];
                    let mut n = name.len() as u32;
                    let r = RegEnumKeyExW(base, i, name.as_mut_ptr(), &mut n, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                    if r != 0 {
                        break;
                    }
                    i += 1;
                    let mut k: HKEY = std::ptr::null_mut();
                    if RegOpenKeyExW(base, name.as_ptr(), 0, KEY_READ | KEY_SET_VALUE, &mut k) != 0 {
                        continue;
                    }
                    let mut buf = [0u16; 512];
                    let mut len = (buf.len() * 2) as u32;
                    let tip_ok = RegQueryValueExW(k, wide("InitialTooltip").as_ptr(), std::ptr::null(), std::ptr::null_mut(), buf.as_mut_ptr() as *mut u8, &mut len) == 0;
                    let tip = String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').to_string();
                    let key_name = String::from_utf16_lossy(&name[..n as usize]);
                    if tip_ok && tip.starts_with(&format!("{prefix}:")) {
                        let mut d = 0u32;
                        let mut dl = 4u32;
                        let has = RegQueryValueExW(k, wide("IsPromoted").as_ptr(), std::ptr::null(), std::ptr::null_mut(), &mut d as *mut u32 as *mut u8, &mut dl) == 0;
                        let result = if has {
                            format!("left as the user set it ({key_name})")
                        } else {
                            let one = 1u32;
                            RegSetValueExW(k, wide("IsPromoted").as_ptr(), 0, REG_DWORD, &one as *const u32 as *const u8, 4);
                            format!("promoted ({key_name})")
                        };
                        RegCloseKey(k);
                        RegCloseKey(base);
                        return result;
                    }
                    RegCloseKey(k);
                }
                RegCloseKey(base);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    "entry not found".into()
}

fn notify(action: u32) -> bool {
    let hwnd = HWND_.load(Ordering::SeqCst) as HWND;
    let s = SHARED.get().unwrap().lock().unwrap();
    let icon = s.icons.iter().find(|(st, _)| *st == s.state).or_else(|| s.icons.iter().find(|(st, _)| *st == State::Ready)).map(|x| x.1).unwrap_or(0);
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon as HICON;
    for (d, c) in nid.szTip.iter_mut().zip(s.tip.encode_utf16().take(127)) {
        *d = c;
    }
    drop(s);
    let ok = unsafe { Shell_NotifyIconW(action, &nid) } != 0;
    if !ok && action == NIM_ADD {
        crate::log!("tray icon: Windows refused to add it");
    }
    ok
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let hmenu = CreatePopupMenu();
        let mut actions: Vec<(usize, Action)> = vec![];
        {
            let s = SHARED.get().unwrap().lock().unwrap();
            for (i, item) in s.menu.iter().enumerate() {
                match item {
                    None => {
                        AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
                    }
                    Some((label, action)) => {
                        let (text, flags) = label();
                        AppendMenuW(hmenu, MF_STRING | flags, i + 1, wide(&text).as_ptr());
                        if let Some(a) = action {
                            actions.push((i + 1, a.clone()));
                        }
                    }
                }
            }
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd); // or the menu will not close on click-away
        let cmd = TrackPopupMenu(hmenu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(hmenu);
        if let Some((_, a)) = actions.into_iter().find(|(i, _)| *i as i32 == cmd) {
            std::thread::spawn(move || a());
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let low = (lparam & 0xFFFF) as u32;
    if msg == WM_TRAY && (low == WM_RBUTTONUP || low == WM_LBUTTONUP) {
        show_menu(hwnd);
        return 0;
    }
    if msg == WM_READD {
        notify(NIM_DELETE);
        notify(NIM_ADD);
        return 0;
    }
    if msg == WM_REFRESH {
        notify(NIM_MODIFY);
        return 0;
    }
    if Some(&msg) == TASKBAR_CREATED.get() {
        notify(NIM_ADD); // Explorer restarted: put the icon back
        return 0;
    }
    if msg == WM_CLOSE {
        notify(NIM_DELETE);
        unsafe { DestroyWindow(hwnd) };
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl Tray {
    /// Starts the tray thread and waits (up to 5 s) for the icon to be added.
    pub fn start(title: &str, menu: Vec<MenuItem>) -> Tray {
        let _ = SHARED.set(Mutex::new(Shared {
            title: title.into(),
            state: State::Loading,
            tip: format!("{title}: loading"),
            menu,
            icons: vec![],
        }));
        let (tx, rx) = std::sync::mpsc::channel();
        let title = title.to_string();
        std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                let class = wide("wisperclone-rs-tray");
                let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(0, class.as_ptr(), wide(&title).as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
                HWND_.store(hwnd as isize, Ordering::SeqCst);
                let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
                let size = match GetSystemMetrics(SM_CXSMICON) {
                    0 => 16,
                    s => s,
                };
                let light = light_taskbar();
                let icons = STATES
                    .iter()
                    .map(|(st, ico)| (*st, icon_from_ico(if light && *st == State::Ready { READY_LIGHT } else { ico }, size)))
                    .collect();
                SHARED.get().unwrap().lock().unwrap().icons = icons;
                notify(NIM_ADD);
                let _ = tx.send(());
                let t = title.clone();
                std::thread::spawn(move || {
                    let r = promote_tray_entry(&t);
                    crate::log!("tray icon visibility: {r}");
                    if r.starts_with("promoted") {
                        PostMessageW(HWND_.load(Ordering::SeqCst) as HWND, WM_READD, 0, 0);
                    }
                });
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("tray thread");
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        Tray
    }

    pub fn set_state(&self, state: State, tip: Option<&str>) {
        {
            let mut s = SHARED.get().unwrap().lock().unwrap();
            s.state = state;
            if let Some(t) = tip {
                s.tip = format!("{}: {t}", s.title);
            }
        }
        let hwnd = HWND_.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd as HWND, WM_REFRESH, 0, 0) };
        }
    }

    pub fn state(&self) -> State {
        SHARED.get().unwrap().lock().unwrap().state
    }

    /// Removes the icon (call before the process exits, or Windows leaves a ghost icon).
    pub fn stop(&self) {
        let hwnd = HWND_.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe { SendMessageW(hwnd as HWND, WM_CLOSE, 0, 0) };
        }
    }
}
