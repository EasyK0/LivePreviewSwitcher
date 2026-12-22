//! What the keyboard hook thread and the log reader thread share with the main thread.
use crate::hotkeys::{Hotkey, Scope};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use windows_sys::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetForegroundWindow, GetWindow, PostMessageW, WM_APP};

pub const APP_HOTKEY: u32 = WM_APP + 1;
pub const APP_TEXT: u32 = WM_APP + 2;
pub const APP_TRAY: u32 = WM_APP + 3;
pub const APP_WARN: u32 = WM_APP + 4;
pub const APP_TICK: u32 = WM_APP + 5;

/// Handles are kept as numbers here because raw pointers cannot be shared between threads.
pub static MAIN: AtomicIsize = AtomicIsize::new(0);
pub static SETTINGS_WINDOW: AtomicIsize = AtomicIsize::new(0);
pub static SUSPENDED: AtomicBool = AtomicBool::new(false);
pub static GLOBAL_HOTKEYS: AtomicBool = AtomicBool::new(true);
/// Running clients: (window, character name).
pub static CLIENTS: Mutex<Vec<(isize, String)>> = Mutex::new(vec![]);
pub static HOTKEYS: LazyLock<Mutex<Arc<Vec<Hotkey>>>> = LazyLock::new(Default::default);
/// Solar system and DPS by character name.
pub static TEXTS: LazyLock<Mutex<HashMap<String, (String, String)>>> = LazyLock::new(Default::default);

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn post(msg: u32, w: usize, l: isize) {
    // SAFETY: posting to a window that is gone only fails
    unsafe { PostMessageW(MAIN.load(Relaxed) as _, msg, w, l) };
}
/// Does the hotkey count right now? Otherwise the key goes to the active program as usual.
pub fn live(h: &Hotkey) -> bool {
    let clients = lock(&CLIENTS);
    let Scope::Names(names) = &h.scope else { return !clients.is_empty() };
    if SUSPENDED.load(Relaxed) || !clients.iter().any(|(_, n)| !n.is_empty() && names.contains(n)) {
        return false;
    }
    // SAFETY: no arguments
    let active = unsafe { GetForegroundWindow() } as isize;
    if GLOBAL_HOTKEYS.load(Relaxed) {
        // not while typing in the settings window or in a box that belongs to it
        let own = SETTINGS_WINDOW.load(Relaxed);
        // SAFETY: state query
        own == 0 || (active != own && unsafe { GetWindow(active as _, GW_OWNER) } as isize != own)
    } else {
        clients.iter().any(|(w, _)| *w == active)
    }
}
