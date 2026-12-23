#![windows_subsystem = "windows"]
//! EVE-X-Preview: live previews of all EVE Online clients and fast switching between them.
//! Based on EVE-X-Preview for AutoHotkey by g0nzo83.
#[cfg_attr(not(feature = "new"), allow(dead_code))]
mod alerts;
mod app;
#[cfg(feature = "new")]
mod canvas;
mod diag;
#[cfg_attr(not(feature = "new"), allow(dead_code))]
mod extra;
#[cfg_attr(feature = "new", path = "gui_new.rs")]
mod gui;
mod hook;
mod hotkeys;
#[cfg_attr(any(feature = "new", not(feature = "dps")), allow(dead_code))]
mod logs;
mod overlay;
#[cfg(feature = "new")]
mod pages;
#[cfg_attr(not(feature = "new"), allow(dead_code))]
mod place;
mod settings;
mod shared;
#[cfg_attr(not(feature = "new"), allow(dead_code))]
mod sound;
mod tray;
mod win;

use settings::{LoadError, Settings};
use shared::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: *const u16 = windows_sys::w!("LivePreviewSwitcher");
/// Sent by Windows when the taskbar was restarted and has lost all tray icons.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_TIMER => match w {
            app::TIMER_TICK => _ = app::with(|a| a.tick()),
            app::TIMER_HIDE => _ = app::with(|a| a.hide_all()),
            app::TIMER_ENSURE => _ = app::with(|a| a.ensure()),
            app::TIMER_MINIMIZE => _ = app::with(|a| a.minimize_others()),
            app::TIMER_SAVE => _ = app::with(|a| a.save()),
            app::TIMER_ALERT => _ = app::with(|a| a.alert_tick()),
            tray::TIMER_TIP => tray::hide_tip(),
            _ => {}
        },
        APP_TICK => _ = app::with(|a| a.tick()),
        WM_HOTKEY => _ = app::with(|a| a.own_key()),
        APP_HOTKEY => {
            if let Some(command) = app::with(|a| a.hotkey(w, l)).flatten() {
                tray::command(command);
            }
        }
        APP_ALERT => _ = app::with(|a| a.new_alerts()),
        APP_TEXT => _ = app::with(|a| a.texts_changed()),
        APP_WARN => show_warnings(),
        APP_TRAY => match l as u32 {
            WM_RBUTTONUP => tray::menu(),
            WM_LBUTTONDBLCLK => gui::open(),
            _ => {}
        },
        WM_ENDSESSION if w != 0 => _ = app::with(|a| a.save_now()),
        // the settings window of New can have changes that are not applied yet
        #[cfg(feature = "new")]
        WM_CLOSE if !gui::close() => {}
        WM_CLOSE => _ = unsafe { DestroyWindow(h) },
        WM_DESTROY => {
            app::with(|a| a.save_now());
            tray::remove();
            unsafe { PostQuitMessage(0) };
        }
        _ if m == TASKBAR_CREATED.load(Relaxed) && m != 0 => tray::add(),
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}
fn show_warnings() {
    thread_local!(static OPEN: Cell<bool> = const { Cell::new(false) });
    if OPEN.replace(true) {
        return;
    }
    while let Some(w) = app::with(|a| std::mem::take(&mut a.warnings)).filter(|w| !w.is_empty()) {
        win::message(null_mut(), &w.join("\n\n"), MB_ICONWARNING);
    }
    OPEN.set(false);
}
unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if app::with(|a| a.tick()).is_none() {
        post(APP_TICK, 0, 0);
    }
}

/// Reads the game logs for all shown characters, each about once a second.
#[cfg(all(feature = "systems", not(feature = "new")))]
fn read_logs() {
    let mut systems = logs::Systems::new(win::logs_dir("Chatlogs"));
    let mut damage = logs::Damage::new(if cfg!(feature = "dps") { win::logs_dir("Gamelogs") } else { None });
    let mut round = 0usize;
    loop {
        let now = logs::now_utc();
        if round.is_multiple_of(20) {
            systems.scan(now);
            damage.scan(now);
        }
        let names: Vec<String> = lock(&CLIENTS).iter().map(|c| c.1.clone()).collect();
        let mut changed = false;
        for name in names.iter().skip(round % 4).step_by(4).filter(|n| !n.is_empty()) {
            let new = Info { system: systems.get(name), dps: damage.get(name, now), ..Info::default() };
            let mut texts = lock(&TEXTS);
            if texts.get(name) != Some(&new) {
                texts.insert(name.clone(), new);
                changed = true;
            }
        }
        if changed {
            post(APP_TEXT, 0, 0);
        }
        round += 1;
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// The same with alerts and the settings of the variant New.
#[cfg(feature = "new")]
fn read_logs() {
    use std::time::{Duration, Instant};
    let folder = |own: &str, other: &str, sub: &str| {
        let beside = || std::path::Path::new(other).parent().map(|p| p.join(sub)).filter(|p| !other.is_empty() && p.is_dir());
        if own.is_empty() { beside().or_else(|| win::logs_dir(sub)) } else { Some(own.into()) }
    };
    let mut cfg = alerts::LogCfg::default();
    let mut systems = logs::Systems::new(None);
    let mut games = alerts::Watch::new(None);
    let (mut scanned, mut read): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        let new = lock(&LOG_CFG).clone();
        if (new.systems, new.games, &new.chat_dir, &new.game_dir) != (cfg.systems, cfg.games, &cfg.chat_dir, &cfg.game_dir) {
            systems = logs::Systems::new(if new.systems { folder(&new.chat_dir, &new.game_dir, "Chatlogs") } else { None });
            games = alerts::Watch::new(if new.games { folder(&new.game_dir, &new.chat_dir, "Gamelogs") } else { None });
            (scanned, read) = (None, None);
        }
        cfg = new;
        if scanned.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            systems.scan(logs::now_utc());
            games.scan();
            scanned = Some(Instant::now());
        }
        if read.is_none_or(|t| t.elapsed() >= Duration::from_millis(cfg.interval)) {
            read = Some(Instant::now());
            let names: Vec<String> = lock(&CLIENTS).iter().map(|c| c.1.clone()).filter(|n| !n.is_empty()).collect();
            let (mut texts, mut found) = (std::collections::HashMap::new(), vec![]);
            for name in names {
                let (dps, types, events) = games.get(&name, &cfg);
                found.extend(events.into_iter().map(|e| (name.clone(), e)));
                texts.insert(name.clone(), Info { system: systems.get(&name), dps, types });
            }
            if *lock(&TEXTS) != texts {
                *lock(&TEXTS) = texts;
                post(APP_TEXT, 0, 0);
            }
            if !found.is_empty() {
                lock(&ALERTS).append(&mut found);
                post(APP_ALERT, 0, 0);
            }
        }
        std::thread::sleep(Duration::from_millis(cfg.interval.clamp(50, 250)));
    }
}

/// First start in this folder: offers to take over the settings of an older version.
fn import_settings(dir: &std::path::Path) {
    let to = dir.join(settings::FILE);
    let text = "There are no settings in this folder yet.\n\nDo you want to use the settings of an older version? \
        Then choose the file EVE-X-Preview.json in the folder of the old program. It is copied, the old file stays as it is.\n\n\
        No = start with default settings.";
    while !to.exists() && win::message(null_mut(), text, MB_YESNO | MB_ICONQUESTION) == IDYES {
        let Some(from) = win::pick_file(null_mut(), "EVE-X-Preview settings (*.json)\0*.json;*.json.original\0", "Choose EVE-X-Preview.json from the folder of the old version") else { continue };
        let error = match std::fs::read(from) {
            Ok(b) if settings::parse(&b).is_none() => "This is not an EVE-X-Preview settings file, or it is damaged.".into(),
            Ok(b) => match std::fs::write(&to, b) {
                Ok(()) => return,
                Err(e) => format!("The settings could not be copied: {e}"),
            },
            Err(e) => format!("The file could not be read: {e}"),
        };
        win::message(null_mut(), &error, MB_ICONERROR);
    }
}
fn load_settings(dir: &std::path::Path) -> Option<Settings> {
    import_settings(dir);
    let error = match Settings::load(dir) {
        Ok(s) => return Some(s),
        Err(LoadError::Corrupt) => {
            let text = "The settings file EVE-X-Preview.json is corrupted. Do you want to create a new one?\n\n\
                The corrupted file is kept in the same folder with the ending .broken.";
            if win::message(null_mut(), text, MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2) != IDOK {
                return None;
            }
            let now = logs::now_utc();
            match Settings::replace_broken(dir, &format!("{}-{}", logs::date(now.div_euclid(86_400)), now.rem_euclid(86_400))) {
                Ok(s) => return Some(s),
                Err(e) => e,
            }
        }
        Err(LoadError::Io(e)) => e,
    };
    let text = format!("The settings file {} cannot be used: {error}\n\nMove the program to a folder you can write to.", settings::FILE);
    win::message(null_mut(), &text, MB_ICONERROR);
    None
}

fn main() {
    std::panic::set_hook(Box::new(|p| {
        diag::log(&p.to_string());
        win::message(null_mut(), &format!("The program has to close because of an error.\n\n{p}"), MB_ICONERROR);
    }));
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    if std::env::args().any(|a| a == "--diag") {
        diag::start(&dir);
    }
    // SAFETY: standard program start; all pointers live until the calls return
    unsafe {
        // a new start replaces the running program
        let old = FindWindowW(CLASS, null());
        if !old.is_null() {
            PostMessageW(old, WM_CLOSE, 0, 0);
            for _ in 0..60 {
                if IsWindow(old) == 0 {
                    break;
                }
                Sleep(50);
            }
        }
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        let Some(settings) = load_settings(&dir) else { return };
        win::register_class("LivePreviewSwitcher", main_proc, null_mut());
        TASKBAR_CREATED.store(RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")), Relaxed);
        let main = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, windows_sys::w!("EVE-X-Preview"), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null());
        MAIN.store(main as isize, Relaxed);
        // also when the program runs as administrator
        ChangeWindowMessageFilterEx(main, TASKBAR_CREATED.load(Relaxed), MSGFLT_ALLOW, null_mut());
        if !app::register_own_key(main) {
            win::message(null_mut(), "Another version of EVE-X-Preview is running. Close it first (right-click its tray icon, Exit).", MB_ICONWARNING);
            return;
        }
        tray::add();
        hook::start();
        app::init(main, settings);
        #[cfg(feature = "systems")]
        std::thread::spawn(read_logs);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if !gui::is_dialog_message(&msg) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
