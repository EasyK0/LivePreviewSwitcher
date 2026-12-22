//! Tray icon, its menu and the short "Hotkeys disabled" note.
use crate::shared::{APP_TRAY, MAIN, SUSPENDED};
use crate::win::{cursor, wide};
use crate::{app, gui};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_TIP: usize = 10;
const NAME: &str = if cfg!(feature = "dps") {
    "EVE-X-Preview-Ultimate"
} else if cfg!(feature = "systems") {
    "EVE-X-Preview-Systems"
} else {
    "EVE-X-Preview-High"
};

const OPEN: usize = 1;
const SUSPEND: usize = 2;
const CLOSE_ALL: usize = 3;
const TRACK: usize = 4;
const SAVE_CLIENTS: usize = 5;
const SAVE_THUMBS: usize = 6;
const RELOAD: usize = 7;
const EXIT: usize = 8;
const PROFILE: usize = 100;

thread_local!(static TIP: Cell<HWND> = const { Cell::new(null_mut()) });

fn main_window() -> HWND {
    MAIN.load(Relaxed) as HWND
}
fn notify(action: NOTIFY_ICON_MESSAGE) {
    // SAFETY: the structure is initialized and only read during the call
    unsafe {
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = main_window();
        d.uID = 1;
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = APP_TRAY;
        let icon = if SUSPENDED.load(Relaxed) { 2 } else { 1 };
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        d.hIcon = LoadImageW(GetModuleHandleW(null()), icon as _, IMAGE_ICON, w, h, LR_SHARED) as _;
        for (to, from) in d.szTip.iter_mut().zip(NAME.encode_utf16()) {
            *to = from;
        }
        Shell_NotifyIconW(action, &d);
    }
}
pub fn add() {
    notify(NIM_ADD);
}
pub fn remove() {
    notify(NIM_DELETE);
}
pub fn suspended(on: bool) {
    notify(NIM_MODIFY);
    tip(if on { "Hotkeys disabled" } else { "Hotkeys enabled" });
}

/// Shows a note next to the mouse for 1.5 s.
fn tip(text: &str) {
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
        SendMessageW(h, TTM_TRACKPOSITION, 0, ((y + 16) << 16 | (x + 16) & 0xFFFF) as isize);
        SendMessageW(h, TTM_TRACKACTIVATE, 1, p);
        TIP.set(h);
        SetTimer(main_window(), TIMER_TIP, 1500, None);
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
    let Some((profiles, current, tracks)) = app::with(|a| (a.settings.profiles(), a.settings.profile(), a.tracks_positions())) else { return };
    let main = main_window();
    // SAFETY: menus are destroyed at the end, texts live until the calls return
    let chosen = unsafe {
        let sub = CreatePopupMenu();
        for (i, p) in profiles.iter().enumerate() {
            AppendMenuW(sub, if *p == current { MF_CHECKED } else { 0 }, PROFILE + i, wide(&p.replace('&', "&&")).as_ptr());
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
        add(SUSPEND, "Suspend Hotkeys", SUSPENDED.load(Relaxed));
        line();
        add(CLOSE_ALL, "Close all EVE Clients", false);
        line();
        add(TRACK, "Restore Client Positions", tracks);
        add(SAVE_CLIENTS, "Save Client Positions", false);
        line();
        add(SAVE_THUMBS, "Save Thumbnail Positions", false);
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
    match chosen {
        OPEN => gui::open(),
        SUSPEND => app::toggle_suspend(),
        CLOSE_ALL => _ = app::with(|a| a.close_all()),
        TRACK => _ = app::with(|a| a.toggle_tracking()),
        SAVE_CLIENTS => _ = app::with(|a| a.save_client_positions()),
        SAVE_THUMBS => _ = app::with(|a| a.save_thumb_positions()),
        RELOAD => {
            gui::close();
            app::with(|a| a.reload());
        }
        // SAFETY: our own window
        EXIT => _ = unsafe { DestroyWindow(main) },
        id if id >= PROFILE => {
            if let Some(name) = profiles.get(id - PROFILE) {
                gui::close();
                app::with(|a| {
                    a.settings.set(&["g", "LastUsedProfile"], name.as_str().into());
                    a.changed();
                    a.rebuild();
                });
            }
        }
        _ => {}
    }
}
