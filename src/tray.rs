//! Tray icon, its menu and the short "Hotkeys disabled" note.
use crate::settings::on;
use crate::shared::{ALL_SUSPENDED, APP_TRAY, MAIN, SUSPENDED};
use crate::win::{cursor, wide};
use crate::{app, gui, place};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_TIP: usize = 10;
const NAME: &str = "EVE-X-Preview";

const OPEN: usize = 1;
const SUSPEND: usize = 2;
pub const CLOSE_ALL: usize = 3;
const TRACK: usize = 4;
const SAVE_CLIENTS: usize = 5;
const SAVE_THUMBS: usize = 6;
pub const RELOAD: usize = 7;
pub const EXIT: usize = 8;
pub const SUSPEND_ALL: usize = 9;
pub const HIDE: usize = 10;
pub const PAUSE: usize = 11;
pub const CLICK_THROUGH: usize = 12;
const RECOVER: usize = 13;
/// Switches for a setting: command, section, setting.
const SWITCHES: [(usize, &str, &str); 8] = [
    (HIDE, "Thumbnails Behavior", "HideThumbnails"),
    (CLICK_THROUGH, "Thumbnails Behavior", "ClickThroughActive"),
    (20, "Thumbnails Behavior", "LockThumbnailPositions"),
    (21, "Thumbnails Behavior", "AutoSaveThumbnailPositions"),
    (22, "Thumbnails Visuals", "AnonymizeThumbnails"),
    (23, "Client Settings", "MinimizeInactiveClients"),
    (24, "Client Settings", "dontCloseActiveClient"),
    (25, "Thumbnail Settings", "ShowThumbnailsAlwaysOnTop"),
];
/// The commands that can be left out of the menu, by their name in the settings. "" = a line.
pub const OPTIONAL: [(&str, usize); 19] = [
    ("Suspend Hotkeys", SUSPEND),
    ("Suspend All Hotkeys", SUSPEND_ALL),
    ("Hide Thumbnails", HIDE),
    ("Show Thumbnails Always on Top", 25),
    ("Click Through Thumbnails", CLICK_THROUGH),
    ("Minimize Inactive Clients", 23),
    ("", 0),
    ("Don't Close Active Client", 24),
    ("Close all EVE Clients", CLOSE_ALL),
    ("", 0),
    ("Restore Client Positions", TRACK),
    ("Save Client Positions", SAVE_CLIENTS),
    ("", 0),
    ("Auto Save Thumbnail Positions", 21),
    ("Save Thumbnail Positions", SAVE_THUMBS),
    ("Lock Thumbnail Positions", 20),
    ("", 0),
    ("Anonymize Thumbnails", 22),
    ("Pause Live Previews", PAUSE),
];
pub const PROFILE: usize = 100;

thread_local!(static TIP: Cell<HWND> = const { Cell::new(null_mut()) });

pub fn main_window() -> HWND {
    MAIN.load(Relaxed) as HWND
}
fn notify(action: NOTIFY_ICON_MESSAGE) -> bool {
    // SAFETY: the structure is initialized and only read during the call
    unsafe {
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = main_window();
        d.uID = 1;
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = APP_TRAY;
        let icon = if SUSPENDED.load(Relaxed) || ALL_SUSPENDED.load(Relaxed) { 2 } else { 1 };
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        d.hIcon = LoadImageW(GetModuleHandleW(null()), icon as _, IMAGE_ICON, w, h, LR_SHARED) as _;
        for (to, from) in d.szTip.iter_mut().zip(NAME.encode_utf16()) {
            *to = from;
        }
        Shell_NotifyIconW(action, &d) != 0
    }
}
/// Right after the logon Windows can be too busy to answer; then the icon may be there or not. Nothing else waits for it.
pub fn add() {
    std::thread::spawn(|| {
        while !notify(NIM_ADD) && !notify(NIM_MODIFY) {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
    });
}
pub fn remove() {
    notify(NIM_DELETE);
}
pub fn suspended(on: bool) {
    notify(NIM_MODIFY);
    let still = if ALL_SUSPENDED.load(Relaxed) { "Suspend All Hotkeys" } else { "Suspend Hotkeys" };
    tip(&match on {
        true => "Hotkeys disabled".to_string(),
        false if ALL_SUSPENDED.load(Relaxed) || SUSPENDED.load(Relaxed) => format!("Still disabled by \"{still}\""),
        false => "Hotkeys enabled".to_string(),
    });
}

/// Shows a note next to the mouse, a long one longer than 1.5 s.
pub fn tip(text: &str) {
    let ms = (text.chars().count() as u32 * 50).clamp(1500, 10_000);
    let text = wide(text);
    let (x, y) = cursor();
    // SAFETY: the text lives until the calls are done, the tooltip copies it
    unsafe {
        hide_tip();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, TOOLTIPS_CLASSW, null(), WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP, 0, 0, 0, 0, main_window(), null_mut(), null_mut(), null());
        let mut i: TTTOOLINFOW = std::mem::zeroed();
        i.cbSize = size_of::<TTTOOLINFOW>() as u32;
        i.uFlags = TTF_TRACK | TTF_ABSOLUTE;
        i.hwnd = main_window();
        i.lpszText = text.as_ptr() as _;
        let p = &i as *const _ as isize;
        SendMessageW(h, TTM_ADDTOOLW, 0, p);
        // with a width for the text it gets several lines
        SendMessageW(h, TTM_SETMAXTIPWIDTH, 0, 600);
        // it has a size only when it is shown
        SendMessageW(h, TTM_TRACKACTIVATE, 1, p);
        let size = SendMessageW(h, TTM_GETBUBBLESIZE, 0, p) as i32;
        let (left, _, right, bottom) = place::monitor_at(x, y);
        let x = (x + 16).min(right - (size & 0xFFFF)).max(left);
        let y = if y + 16 + (size >> 16) > bottom { y - 4 - (size >> 16) } else { y + 16 };
        SendMessageW(h, TTM_TRACKPOSITION, 0, (y << 16 | x & 0xFFFF) as isize);
        TIP.set(h);
        SetTimer(main_window(), TIMER_TIP, ms, None);
    }
}
pub fn hide_tip() {
    // SAFETY: our own window and timer
    unsafe {
        KillTimer(main_window(), TIMER_TIP);
        let h = TIP.replace(null_mut());
        if !h.is_null() {
            DestroyWindow(h);
        }
    }
}

pub fn menu() {
    let Some((profiles, current)) = app::with(|a| (a.settings.profiles(), a.settings.profile())) else { return };
    let optional = app::with(|a| optional(a)).unwrap_or_default();
    let main = main_window();
    // SAFETY: menus are destroyed at the end, texts live until the calls return
    let chosen = unsafe {
        let sub = CreatePopupMenu();
        for (i, p) in profiles.iter().enumerate() {
            AppendMenuW(sub, if *p == current { MF_CHECKED } else { 0 }, PROFILE + i, wide(&crate::pages::shown(p).replace('&', "&&")).as_ptr());
        }
        let m = CreatePopupMenu();
        let add = |id: usize, text: &str, checked: bool| {
            AppendMenuW(m, if checked { MF_CHECKED } else { 0 }, id, wide(text).as_ptr());
        };
        let line = || _ = AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(OPEN, "Open", false);
        SetMenuDefaultItem(m, OPEN as u32, 0);
        line();
        AppendMenuW(m, MF_POPUP, sub as usize, windows_sys::w!("Profiles"));
        line();
        let mut pending = false;
        for (name, id, checked) in &optional {
            if name.is_empty() {
                line();
                continue;
            }
            pending |= *id == PAUSE;
            add(*id, name, *checked);
        }
        if !pending && app::with(|a| a.paused) == Some(true) {
            add(PAUSE, "Pause Live Previews", true); // paused with a hotkey or by itself
        }
        add(RECOVER, "Recover Off-Screen Thumbnails", false);
        line();
        add(RELOAD, "Reload", false);
        line();
        add(EXIT, "Exit", false);
        let (x, y) = cursor();
        SetForegroundWindow(main); // or the menu would not close on a click elsewhere
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, main, null());
        PostMessageW(main, WM_NULL, 0, 0);
        DestroyMenu(m);
        id as usize
    };
    command(chosen);
}
/// The commands that are switched on: name, command, checked. One line at the end, never two in a row.
fn optional(a: &app::App) -> Vec<(&'static str, usize, bool)> {
    let mut list: Vec<(&'static str, usize, bool)> = vec![];
    for (name, id) in OPTIONAL {
        let checked = match id {
            SUSPEND => SUSPENDED.load(Relaxed),
            SUSPEND_ALL => ALL_SUSPENDED.load(Relaxed),
            TRACK => a.tracks_positions(),
            PAUSE => a.paused,
            _ => SWITCHES.iter().find(|s| s.0 == id).is_some_and(|s| on(a.settings.get(&["p", s.1, s.2]))),
        };
        // a command that was switched on by hotkey must be here to switch it off
        let stuck = checked && matches!(id, SUSPEND | SUSPEND_ALL | HIDE | CLICK_THROUGH);
        // a separator only after a command
        let wanted = if name.is_empty() { list.last().is_some_and(|l| !l.0.is_empty()) } else { stuck || a.extra().tray.contains(name) };
        if wanted {
            list.push((name, id, checked));
        }
    }
    if list.last().is_some_and(|l| !l.0.is_empty()) {
        list.push(("", 0, false));
    }
    list
}
/// Runs a command of the menu.
pub fn command(id: usize) {
    let profiles = app::with(|a| a.settings.profiles()).unwrap_or_default();
    match id {
        OPEN => gui::open(),
        SUSPEND => app::toggle_suspend(),
        CLOSE_ALL => _ = app::with(|a| a.close_all()),
        TRACK => _ = app::with(|a| a.toggle_tracking()),
        SAVE_CLIENTS => _ = app::with(|a| a.save_client_positions()),
        SAVE_THUMBS => _ = app::with(|a| a.save_thumb_positions()),
        SUSPEND_ALL => {
            let off = !ALL_SUSPENDED.fetch_xor(true, Relaxed);
            suspended(off);
        }
        PAUSE => {
            let paused = || app::with(|a| a.paused);
            let before = paused();
            app::with(|a| a.pause());
            // otherwise Windows still cannot show them, and that has just been said
            if paused() != before {
                tip(if before == Some(true) { "Live previews on" } else { "Live previews paused" });
            }
        }
        RECOVER => {
            let n = app::with(|a| a.recover()).unwrap_or(0);
            tip(&if n == 0 { "No thumbnail is outside the screens".to_string() } else { format!("Thumbnails brought back: {n}") });
        }
        id if SWITCHES.iter().any(|s| s.0 == id) => {
            let s = SWITCHES.iter().find(|s| s.0 == id).unwrap();
            app::with(|a| a.toggle(s.1, s.2));
        }
        RELOAD => {
            app::with(|a| a.reload());
        }
        // the settings window can have changes that are not applied yet
        EXIT if !gui::close() => {}
        // SAFETY: our own window
        EXIT => _ = unsafe { DestroyWindow(main_window()) },
        id if id >= PROFILE => {
            if let Some(name) = profiles.get(id - PROFILE) {
                app::with(|a| {
                    if a.settings.profile() == *name {
                        return;
                    }
                    a.settings.set(&["g", "LastUsedProfile"], name.as_str().into());
                    a.changed();
                    a.rebuild();
                });
            }
        }
        _ => {}
    }
    gui::refresh();
}
