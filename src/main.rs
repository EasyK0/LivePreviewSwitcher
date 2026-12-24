#![windows_subsystem = "windows"]
//! EVE-X-Preview: live previews of all EVE Online clients and fast switching between them.
//! Based on EVE-X-Preview for AutoHotkey by g0nzo83.
mod alerts;
mod app;
mod canvas;
mod diag;
mod extra;
mod fleet;
mod gui;
mod hook;
mod hotkeys;
mod logs;
mod net;
mod overlay;
mod pages;
mod place;
mod settings;
mod shared;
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
            app::TIMER_USAGE => _ = app::with(|a| a.usage_tick()),
            tray::TIMER_TIP => tray::hide_tip(),
            _ => {}
        },
        APP_TICK => _ = app::with(|a| a.tick()),
        APP_MINIMIZE => _ = app::with(|a| a.minimize(w as HWND)),
        WM_HOTKEY => _ = app::with(|a| a.own_key()),
        APP_HOTKEY => {
            if let Some(command) = app::with(|a| a.hotkey(w, l)).flatten() {
                tray::command(command);
            }
        }
        APP_ALERT => _ = app::with(|a| a.new_alerts()),
        APP_TEXT => _ = app::with(|a| a.texts_changed()),
        APP_SAVED => _ = app::with(|a| a.saved()),
        APP_WARN => show_warnings(),
        APP_FLEET => {
            // after a shortcut
            if w == 1
                && let Some(e) = fleet::state().log.first()
            {
                tray::tip(&e.text);
            }
            gui::fleet_changed();
        }
        APP_TRAY => match l as u32 {
            WM_RBUTTONUP => tray::menu(),
            WM_LBUTTONDBLCLK => gui::open(),
            _ => {}
        },
        WM_ENDSESSION if w != 0 => {
            app::with(|a| a.save_now());
            fleet::finish();
        }
        // the settings window can have changes that are not applied yet
        WM_CLOSE if !gui::close() => {}
        WM_CLOSE => _ = unsafe { DestroyWindow(h) },
        WM_DESTROY => {
            app::with(|a| a.save_now());
            tray::remove();
            show_warnings();
            app::with(|a| a.save_now()); // the program goes on while they are shown
            fleet::finish();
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
        // it does not get the focus while somebody plays, so it has to be in front of the game to be seen
        win::message(null_mut(), &w.join("\n\n"), MB_ICONWARNING | MB_TOPMOST);
    }
    OPEN.set(false);
}
/// Message boxes have their own loop, the settings window can be open next to them.
unsafe extern "system" fn on_box_message(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows passes a message here
    if code == MSGF_DIALOGBOX as i32 && gui::is_dialog_message(unsafe { &*(l as *const MSG) }) {
        return 1;
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if app::with(|a| a.tick()).is_none() {
        post(APP_TICK, 0, 0);
    }
}

/// Reads the game logs for all shown characters: systems, DPS and alerts.
fn read_logs() {
    use std::time::{Duration, Instant};
    let folder = |own: &str, other: &str, sub: &str| {
        let beside = || std::path::Path::new(other).ancestors().take(2).map(|p| p.join(sub)).find(|p| !other.is_empty() && p.is_dir());
        if own.is_empty() { beside().or_else(|| win::logs_dir(sub)) } else { Some(win::entered_dir(own, sub)) }
    };
    let mut cfg = alerts::LogCfg::default();
    let (mut chats, mut fights) = (None, None);
    let mut systems = logs::Systems::new(None);
    let mut games = alerts::Watch::new(None);
    let (mut scanned, mut read): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        let new = lock(&LOG_CFG).clone();
        if (new.systems, new.games, &new.chat_dir, &new.game_dir) != (cfg.systems, cfg.games, &cfg.chat_dir, &cfg.game_dir) {
            (scanned, read) = (None, None);
        }
        cfg = new;
        // the figures begin again with a login
        let login = NEW_LOGIN.swap(false, Relaxed) && cfg.figures.any();
        if login || scanned.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            // EVE makes the folders when it writes the first log. One that is gone for a moment stays in use until the settings change.
            let dir = if cfg.systems { folder(&cfg.chat_dir, &cfg.game_dir, "Chatlogs") } else { None };
            if dir != chats && (dir.is_some() || scanned.is_none()) {
                systems = logs::Systems::new(dir.clone());
                chats = dir;
            }
            let dir = if cfg.games { folder(&cfg.game_dir, &cfg.chat_dir, "Gamelogs") } else { None };
            if dir != fights && (dir.is_some() || scanned.is_none()) {
                games = alerts::Watch::new(dir.clone());
                fights = dir;
            }
            systems.scan(logs::now_utc());
            games.scan();
            scanned = Some(Instant::now());
        }
        if read.is_none_or(|t| t.elapsed() >= Duration::from_millis(cfg.interval)) {
            // a busy PC can stop the program for a while; after a longer time it was asleep, and the lines are old
            let now = Instant::now();
            let late = read.map_or(Duration::ZERO, |t| (now - t).saturating_sub(Duration::from_millis(cfg.interval)));
            (games.1, games.2) = (now, late.min(Duration::from_secs(30)));
            read = Some(now);
            let names: Vec<String> = lock(&CLIENTS).iter().map(|c| c.1.clone()).filter(|n| !n.is_empty()).collect();
            let (mut texts, mut found) = (std::collections::HashMap::new(), vec![]);
            for name in names {
                let alerts::Said { dps, types, figures, events } = games.get(&name, &cfg);
                found.extend(events.into_iter().map(|(e, time)| (name.clone(), e, time)));
                texts.insert(name.clone(), Info { system: systems.get(&name), dps, types, figures });
            }
            if *lock(&TEXTS) != texts {
                *lock(&TEXTS) = texts;
                post(APP_TEXT, 0, 0);
            }
            if !found.is_empty() {
                found.sort_by_key(|f| f.2);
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
        Then choose the file EVE-X-Preview.json in the folder of the old program. It is copied together with the groups and logins of the fleet; the old files stay as they are.\n\n\
        No = start with default settings.";
    while !to.exists() && win::message(null_mut(), text, MB_YESNO | MB_ICONQUESTION) == IDYES {
        let Some(from) = win::pick_file(null_mut(), "EVE-X-Preview settings (*.json)\0*.json;*.json.original\0", "Choose EVE-X-Preview.json from the folder of the old version") else { continue };
        let read = std::fs::read(&from).map(|b| (settings::parse(&b), b));
        let error = match read {
            Ok((None, _)) => "This is not an EVE-X-Preview settings file, or it is damaged.".into(),
            Ok((Some(v), b)) => match settings::replace_file(&to, &ask_about_network(v).unwrap_or(b), false) {
                Ok(()) => {
                    // the groups, layouts and logins of the fleet are in a file of their own next to it
                    let to = dir.join(fleet::FILE);
                    if !to.exists()
                        && let Err(e) = std::fs::read(from.with_file_name(fleet::FILE)).and_then(|b| settings::replace_file(&to, &b, false))
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        win::message(null_mut(), &format!("The settings are copied, but not {}: {e}", fleet::FILE), MB_ICONWARNING);
                    }
                    return;
                }
                Err(e) => format!("The settings could not be copied: {e}"),
            },
            Err(e) => format!("The file could not be read: {e}"),
        };
        win::message(null_mut(), &error, MB_ICONERROR);
    }
}
/// Folders and sounds on other computers can come from somebody else's settings. Returns the file without them when they are not wanted.
fn ask_about_network(mut settings: serde_json::Value) -> Option<Vec<u8>> {
    let mut found = settings::take_network_paths(&mut settings, false);
    found.sort();
    found.dedup();
    if found.is_empty() {
        return None;
    }
    let lines: Vec<String> = found.iter().take(5).map(|p| p.chars().filter(|c| !c.is_control()).take(80).collect()).collect();
    let more = if found.len() > 5 { format!("\nand {} more", found.len() - 5) } else { String::new() };
    let text = format!(
        "These settings use folders or sounds on another computer:\n\n{}{more}\n\nWindows connects to that computer and signs in there with your Windows account. \
        Do you want to use them? Choose \"Yes\" only if you know this computer.\n\nNo = the settings are used without them.",
        lines.join("\n")
    );
    let use_them = win::message(null_mut(), &text, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES;
    if use_them { None } else { serde_json::to_vec_pretty(&settings).ok() }
}
fn load_settings(dir: &std::path::Path) -> Option<Settings> {
    import_settings(dir);
    let error = match Settings::load(dir) {
        Ok(s) => return Some(s),
        Err(LoadError::Corrupt) => {
            let bak = "\n\nThe settings from before the last change are in EVE-X-Preview.json.bak. To go back to them, choose Cancel, delete EVE-X-Preview.json and give the .bak file its name.";
            let text = format!(
                "The settings file EVE-X-Preview.json is corrupted. Do you want to create a new one? The corrupted file is kept in the same folder with the ending .broken.{}",
                if dir.join("EVE-X-Preview.json.bak").exists() { bak } else { "" }
            );
            if win::message(null_mut(), &text, MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2) != IDOK {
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
    let text = format!("The settings file {} cannot be used: {error}\n\nClose the program that has the file open, take the mark \"Read-only\" off the file, or move this program to a folder you can write to.", settings::FILE);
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
            let id = win::process_of(old);
            AllowSetForegroundWindow(id);
            PostMessageW(old, WM_CLOSE, 0, 0);
            // it can ask about changes that are not applied yet
            let (mut left, mut asked) = (60, false);
            while IsWindow(old) != 0 && left > 0 {
                let mut question = FindWindowExW(null_mut(), null_mut(), windows_sys::w!("#32770"), null());
                while !question.is_null() && win::process_of(question) != id {
                    question = FindWindowExW(null_mut(), question, windows_sys::w!("#32770"), null());
                }
                asked |= !question.is_null();
                left = if question.is_null() { left - 1 } else { 60 };
                Sleep(50);
            }
            if asked && IsWindow(old) != 0 {
                return; // the answer was Cancel
            }
        }
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        let alone = |ok: bool| {
            if !ok {
                win::message(null_mut(), "Another version of EVE-X-Preview is running. Close it first (right-click its tray icon, Exit).", MB_ICONWARNING);
            }
            ok
        };
        // before the settings: the next start is still the first one then
        if !alone(app::own_key_is_free()) {
            return;
        }
        let first = !dir.join(settings::FILE).exists();
        let Some(settings) = load_settings(&dir) else { return };
        win::register_class("LivePreviewSwitcher", main_proc, null_mut());
        TASKBAR_CREATED.store(RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")), Relaxed);
        let main = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, windows_sys::w!("EVE-X-Preview"), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null());
        MAIN.store(main as isize, Relaxed);
        // also when the program runs as administrator
        ChangeWindowMessageFilterEx(main, TASKBAR_CREATED.load(Relaxed), MSGFLT_ALLOW, null_mut());
        if !alone(app::register_own_key(main)) {
            return;
        }
        tray::add();
        hook::start();
        fleet::start(&dir);
        app::init(main, settings);
        // after the settings, which have the application ID
        fleet::run(true, |d| d.refresh());
        std::thread::spawn(read_logs);
        SetWindowsHookExW(WH_MSGFILTER, Some(on_box_message), null_mut(), GetCurrentThreadId());
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        // without a client there is nothing to see but the tray icon, which Windows can hide
        if first {
            gui::open();
        }
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if !gui::is_dialog_message(&msg) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
