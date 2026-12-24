//! What the keyboard hook thread and the log reader thread share with the main thread.
use crate::alerts::LogCfg;
use crate::extra::Program;
use crate::hotkeys::{Action, Hotkey, Scope};
use crate::{tray, win};
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use windows_sys::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GW_OWNER, GetGUIThreadInfo, GetWindow, GetWindowThreadProcessId, PostMessageW, WM_APP};

pub const APP_HOTKEY: u32 = WM_APP + 1;
pub const APP_TEXT: u32 = WM_APP + 2;
pub const APP_TRAY: u32 = WM_APP + 3;
pub const APP_WARN: u32 = WM_APP + 4;
pub const APP_TICK: u32 = WM_APP + 5;
pub const APP_ALERT: u32 = WM_APP + 6;
pub const APP_FLEET: u32 = WM_APP + 7;
pub const APP_MINIMIZE: u32 = WM_APP + 8;
pub const APP_SAVED: u32 = WM_APP + 9;

/// Handles are kept as numbers here because raw pointers cannot be shared between threads.
pub static MAIN: AtomicIsize = AtomicIsize::new(0);
pub static SETTINGS_WINDOW: AtomicIsize = AtomicIsize::new(0);
pub static SUSPENDED: AtomicBool = AtomicBool::new(false);
/// Every hotkey except the one that turns them on again.
pub static ALL_SUSPENDED: AtomicBool = AtomicBool::new(false);
/// The settings window waits for a new shortcut, which must not do anything else.
pub static RECORDING: AtomicBool = AtomicBool::new(false);
pub static GLOBAL_HOTKEYS: AtomicBool = AtomicBool::new(true);
/// The client of the switch that is on its way. No window is in front until a client that is loading takes it.
pub static COMING: AtomicIsize = AtomicIsize::new(0);
/// Running clients: window, character name, is the character logged in. At the login screen it can be the name from before.
pub static CLIENTS: Mutex<Vec<(isize, String, bool)>> = Mutex::new(vec![]);
/// The Quick Group has members.
pub static QUICK: AtomicBool = AtomicBool::new(false);
/// Open windows of the other programs in the settings.
pub static PROGRAMS: Mutex<Vec<(Program, isize)>> = Mutex::new(vec![]);
pub static HOTKEYS: LazyLock<Mutex<Arc<Vec<Hotkey>>>> = LazyLock::new(Default::default);

#[derive(Clone, Default, PartialEq)]
pub struct Info {
    pub system: String,
    pub dps: String,
    pub types: String, // damage types
    /// Large figures and the small ones next to them.
    pub figures: Vec<(String, String)>,
}
/// What the logs say, by character name.
pub static TEXTS: LazyLock<Mutex<HashMap<String, Info>>> = LazyLock::new(Default::default);
/// New alerts: character name, place in `alerts::EVENTS` and the EVE time.
pub static ALERTS: Mutex<Vec<(String, usize, i64)>> = Mutex::new(vec![]);
/// A character has logged in and has a new log.
pub static NEW_LOGIN: AtomicBool = AtomicBool::new(false);
pub static LOG_CFG: LazyLock<Mutex<LogCfg>> = LazyLock::new(Default::default);

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn post(msg: u32, w: usize, l: isize) {
    // SAFETY: posting to a window that is gone only fails
    unsafe { PostMessageW(MAIN.load(Relaxed) as _, msg, w, l) };
}
/// Names can be typed by hand; in EVE no two characters differ only in upper and lower case.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}
/// Does the hotkey count right now? Otherwise the key goes to the active program as usual.
pub fn live(h: &Hotkey) -> bool {
    if RECORDING.load(Relaxed) || ALL_SUSPENDED.load(Relaxed) && h.action != Action::Command(tray::SUSPEND_ALL) {
        return false;
    }
    let clients = lock(&CLIENTS);
    let (possible, game) = match &h.scope {
        Scope::Suspend => (!clients.is_empty(), false),
        Scope::Names(names) => (clients.iter().any(|(_, n, _)| !n.is_empty() && names.iter().any(|m| same_name(m, n))), true),
        Scope::Login => (clients.iter().any(|(_, n, _)| n.is_empty()), true),
        Scope::Clients => (!clients.is_empty(), true),
        Scope::Quick => (QUICK.load(Relaxed), true),
        Scope::Programs(list) => (lock(&PROGRAMS).iter().any(|(p, _)| list.contains(p)), false),
        Scope::Always => (true, false),
    };
    // suspending is about switching, closing clients stays possible
    let closes = matches!(h.action, Action::CloseActive | Action::Command(_));
    if !possible || game && !closes && SUSPENDED.load(Relaxed) {
        return false;
    }
    let active = Some(win::front() as isize).filter(|h| *h != 0).unwrap_or(COMING.load(Relaxed));
    if !game || GLOBAL_HOTKEYS.load(Relaxed) {
        // not while typing in the settings window or in a box that belongs to it
        let own = SETTINGS_WINDOW.load(Relaxed);
        // SAFETY: state queries
        unsafe {
            if active == own && matches!(h.action, Action::Fleet(_)) {
                // its page shows these shortcuts, so they work there while no text is typed
                let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..std::mem::zeroed() };
                return GetGUIThreadInfo(GetWindowThreadProcessId(own as _, null_mut()), &mut info) != 0 && info.hwndFocus as isize == own;
            }
            own == 0 || (active != own && GetWindow(active as _, GW_OWNER) as isize != own)
        }
    } else {
        clients.iter().any(|c| c.0 == active)
    }
}
