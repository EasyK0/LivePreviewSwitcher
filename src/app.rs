//! The program itself: one thumbnail per client, borders, switching and window positions.
//! Runs on the main thread. Window procedures reach it through `with`, which refuses nested calls.
use crate::hook::{self, OWN_INPUT};
use crate::alerts::{EVENTS, SystemColors};
use crate::canvas::{inside, swapped};
use crate::extra::{Extra, Gesture, LEFT, Program, RIGHT};
use crate::hotkeys::{Action, Hotkey, OTHER_LAYOUTS, Scope, next_in_group, with_any_modifiers};
use crate::overlay::{self, Text};
use crate::settings::{Cfg, Rect4, Settings, clean_title};
use crate::shared::*;
use crate::win::*;
use crate::gui::panels::{self, Line, List};
use crate::gui;
use crate::{diag, fleet, place, sound, tray};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_TICK: usize = 1;
pub const TIMER_HIDE: usize = 2;
pub const TIMER_ENSURE: usize = 3;
pub const TIMER_MINIMIZE: usize = 4;
pub const TIMER_SAVE: usize = 5;
pub const TIMER_ALERT: usize = 6;
pub const TIMER_USAGE: usize = 7;

const OWN_KEY: u8 = 0xE8;
const NOT_SAVED: &str = "The settings could not be saved";
/// What is to be saved, locked while it is written.
static TO_SAVE: Mutex<Option<Settings>> = Mutex::new(None);
/// How it ended.
static SAVED: Mutex<Option<std::io::Result<()>>> = Mutex::new(None);
/// Lists of clients in `App::positions`.
const LOGIN: &str = "\0login";
const LOGGED_IN: &str = "\0logged in";
/// A client window must be gone this long before its thumbnail goes too.
const GONE: Duration = Duration::from_millis(500);

/// Colour and width of the outer and the inner border.
type Border = [(COLORREF, i32); 2];

struct Client {
    eve: HWND,
    title: String,
    name: String, // "" on the login screen
    thumb: HWND,
    overlay: HWND,
    border: HWND,
    dwm: isize,
    source: (i32, i32),
    /// Where the client was before it was minimized, and whether it was maximized.
    place: Option<(Rect4, bool)>,
    /// It was told to come back from minimized and has not done it yet: a client that is loading takes seconds.
    restoring: Option<Instant>,
    /// The command to minimize it was sent. A busy client carries it out later.
    minimizing: Option<Instant>,
    /// Where it stood, and whether maximized, when it was told to go to its saved position. A busy client carries that out later too.
    moving: Option<((Rect4, bool), Instant)>,
    /// The border and the window size they were last shaped for.
    frame: Option<(Border, i32, i32)>,
    missing: Option<Instant>,
    /// Name in the settings of another program that has a thumbnail; "" for a client.
    program: String,
    /// The last character that was logged in here.
    was: String,
    linked: bool,
    hidden: bool,
    excluded: bool,
    /// Place in the Quick Group.
    quick: Option<u32>,
    alert: Option<Shown>,
}
/// An alert on a thumbnail.
struct Shown {
    event: usize,
    until: Instant,
    visible: bool,
    on: bool, // the flashing border
    next: Instant,
}
impl Client {
    fn is_program(&self) -> bool {
        !self.program.is_empty()
    }
    /// The name its settings are saved under.
    fn key(&self) -> &str {
        if self.is_program() { &self.program } else { &self.name }
    }
    /// The character here. With `last` also the one from before a logout.
    fn character(&self, last: bool) -> &str {
        if last && self.name.is_empty() { &self.was } else { &self.name }
    }
    fn windows(&self) -> [HWND; 3] {
        [self.thumb, self.overlay, self.border]
    }
    fn is_minimizing(&self) -> bool {
        self.minimizing.is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }
}
/// An alert for the history.
#[derive(Clone)]
struct Past {
    at: Instant,
    time: String,
    name: String,
    event: usize,
}
/// The thumbnail under the mouse and its enlarged copy. There is none after a click, until the mouse comes back.
struct Zoom {
    thumb: HWND,
    large: Option<Large>,
}
struct Large {
    windows: [HWND; 3],
    dwm: isize,
    /// How much larger it is.
    by: f64,
}
impl Drop for Large {
    fn drop(&mut self) {
        // SAFETY: our own windows; the owned ones go too
        unsafe {
            DwmUnregisterThumbnail(self.dwm);
            DestroyWindow(self.windows[0]);
        }
    }
}
struct Drag {
    thumb: HWND,
    all: bool,
    from: (i32, i32),
    rects: Vec<(HWND, Rect4)>, // client windows and their thumbnail rectangles at the start
    resizing: bool,
    moved: bool,
    buttons: u32,
}
struct Switch {
    to: HWND,
    from: HWND,
    /// Clients of the switches just before that are not open yet. A slow one still comes to the front by itself.
    late: Vec<HWND>,
    tries: u32,
    retried: bool,
    /// The own key was sent and its hotkey has not come back yet.
    waiting: bool,
    started: Instant,
    arrived: bool,
}

pub struct App {
    pub settings: Settings,
    cfg: Cfg,
    main: HWND,
    clients: Vec<Client>,
    /// trinityWindow windows seen before: do they belong to the game?
    known: HashMap<HWND, bool>,
    /// Characters seen since the start; their hotkeys are registered.
    names: Vec<String>,
    /// Thumbnails wait for a client to become active.
    show_pending: bool,
    /// Another program is active and the thumbnails are hidden or about to be.
    hiding: bool,
    active: HWND,
    switch: Option<Switch>,
    keep: HWND,
    drag: Option<Drag>,
    warned: HashSet<String>,
    pub warnings: Vec<String>,
    save_errors: u32,
    /// The client with the active border; the border goes some time after the game lost the focus.
    lit: HWND,
    unfocused: Option<Instant>,
    /// Another program is active for longer than a moment, `active` is only the client used last.
    away: bool,
    /// Clients in the order of use, the last one first.
    history: Vec<HWND>,
    pub paused: bool,
    started: Instant,
    next_link: Instant,
    /// Random names of characters.
    aliases: HashMap<String, String>,
    /// Last place in every group, and the window that was there.
    positions: HashMap<String, (usize, HWND)>,
    /// The Quick Group was used: other groups go on from this window, the one in front before it; null = they start over.
    after_quick: Option<HWND>,
    last_cycle: Option<Instant>,
    /// The hotkey is the repeat of a held key.
    held: bool,
    quick_count: u32,
    colors: SystemColors,
    next_spot: Option<(i32, i32)>,
    /// During a restart: window, title and last name of the clients before it, in the order of their places.
    old: Vec<(HWND, String, String)>,
    /// Lists of shortcuts from before, for presses that are still on their way.
    old_hotkeys: Vec<Arc<Vec<Hotkey>>>,
    /// During a restart: the client windows are not moved to their saved positions.
    stay: bool,
    /// Windows of other programs and when they were last looked for.
    programs: (Vec<(HWND, String)>, Option<Instant>),
    /// A character is logged in for the fleet, so its shortcuts count.
    fleet: bool,
    /// Computing time and memory of the clients, by process, and when they were read.
    usage: HashMap<u32, (u64, Instant, String)>,
    /// The latest alerts, the newest one first.
    past: VecDeque<Past>,
    zoom: Option<Zoom>,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Runs `f` on the program state. None while the state is in use further up the call stack.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn init(main: HWND, settings: Settings) {
    register_class("LpsThumb", thumb_proc, null_mut());
    register_class("LpsText", overlay_proc, null_mut());
    register_class("LpsBorder", border_proc, null_mut());
    register_class("LpsPanel", panels::proc, null_mut());
    let app = App {
        cfg: Cfg::default(),
        settings,
        main,
        clients: vec![],
        known: HashMap::new(),
        names: vec![],
        show_pending: false,
        hiding: false,
        active: null_mut(),
        switch: None,
        keep: null_mut(),
        drag: None,
        warned: HashSet::new(),
        warnings: vec![],
        save_errors: 0,
        lit: null_mut(),
        unfocused: None,
        away: false,
        history: vec![],
        paused: false,
        started: Instant::now(),
        next_link: Instant::now(),
        aliases: HashMap::new(),
        positions: HashMap::new(),
        old_hotkeys: vec![],
        after_quick: None,
        last_cycle: None,
        held: false,
        quick_count: 0,
        colors: SystemColors::default(),
        next_spot: None,
        old: vec![],
        stay: false,
        programs: (vec![], None),
        fleet: false,
        usage: HashMap::new(),
        past: VecDeque::new(),
        zoom: None,
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    with(App::rebuild);
}

impl App {
    fn timer(&self, id: usize, ms: u32) {
        // SAFETY: timer on our own window
        unsafe { SetTimer(self.main, id, ms, None) };
    }
    pub fn warn(&mut self, text: String) {
        if self.warned.insert(text.clone()) {
            diag::log(&text);
            self.warnings.push(text);
            post(APP_WARN, 0, 0);
        }
    }

    // --- settings ---

    /// Applies all settings by starting over with new thumbnails, like a program restart.
    pub fn rebuild(&mut self) {
        self.aliases.clear();
        self.restart(false, false);
    }
    /// `keep`: thumbnails hidden with the mouse stay hidden. `stay`: the client windows stay where they are.
    fn restart(&mut self, keep: bool, stay: bool) {
        self.stop_drag();
        self.zoom = None;
        let mut old = std::mem::take(&mut self.clients);
        let grid = self.grid(0, 0);
        old.sort_by_cached_key(|c| grid.order(window_rect(c.thumb)));
        self.old = old.iter().map(|c| (c.eve, c.title.clone(), c.was.clone())).collect();
        self.stay = stay;
        self.next_spot = None;
        for c in &old {
            destroy(c);
        }
        panels::update(&self.settings, vec![], false, false); // they are made again too
        // messages of the settings before that are not shown yet
        let warned = std::mem::take(&mut self.warned);
        self.warnings.retain(|w| !warned.contains(w));
        self.active = null_mut();
        self.lit = null_mut();
        self.hiding = false;
        self.reload_cfg();
        if !stay {
            self.positions.clear();
        }
        self.started = Instant::now();
        self.programs.1 = None;
        self.timer(TIMER_TICK, self.cfg.extra.poll.max(50));
        if self.cfg.extra.cpu || self.cfg.extra.memory {
            self.timer(TIMER_USAGE, 2000);
        } else {
            // SAFETY: timer on our own window
            unsafe { KillTimer(self.main, TIMER_USAGE) };
            self.usage.clear();
        }
        for w in std::mem::take(&mut self.cfg.warnings) {
            self.warn(w);
        }
        self.update_hotkeys();
        self.tick();
        self.old.clear();
        // the Quick Group and the like belong to the windows, not to the settings
        for o in old {
            if let Some(i) = self.clients.iter().position(|c| c.eve == o.eve) {
                let c = &mut self.clients[i];
                (c.excluded, c.quick) = (o.excluded, o.quick);
                c.alert = o.alert.filter(|_| stay);
                c.place = c.place.or(o.place);
                c.moving = c.moving.or(o.moving.filter(|_| stay));
                (c.restoring, c.minimizing) = (o.restoring, o.minimizing);
                c.hidden = keep && o.hidden;
                if c.hidden {
                    self.show(i);
                }
                if self.clients[i].name.is_empty() && !self.clients[i].was.is_empty() {
                    self.set_text(i);
                    if self.cfg.extra.keep_hotkeys {
                        self.add_name(self.clients[i].was.clone());
                    }
                }
                self.group_changed(i);
            }
        }
        if self.cfg.extra.cpu || self.cfg.extra.memory {
            self.usage_tick();
        }
        self.share_clients();
    }
    /// Applies the settings that need no restart.
    pub fn reload_cfg(&mut self) {
        self.cfg = Cfg::new(&self.settings);
        GLOBAL_HOTKEYS.store(self.cfg.global_hotkeys, Relaxed);
        OTHER_LAYOUTS.store(self.cfg.extra.other_layouts, Relaxed);
        lock(&LOG_CFG).clone_from(&self.cfg.extra.logs);
        let of_fleet = |k| crate::settings::text(self.settings.get(&["g", "Fleet", k]));
        let options = fleet::Options::new(&of_fleet("BossPosition"), of_fleet("ClientID"));
        fleet::run(false, move |d| d.set_options(options));
    }
    pub fn changed(&mut self) {
        self.reload_cfg();
        self.timer(TIMER_SAVE, 200);
    }
    /// Saves on a thread of its own: a slow disk can take a second. `saved` comes after it.
    pub fn save(&mut self) {
        // SAFETY: timer on our own window
        if unsafe { KillTimer(self.main, TIMER_SAVE) } == 0 {
            return;
        }
        let Ok(mut next) = TO_SAVE.try_lock() else {
            return self.timer(TIMER_SAVE, 200); // the last one is still being written
        };
        *next = Some(self.settings.clone());
        std::thread::spawn(|| {
            let mut next = lock(&TO_SAVE);
            if let Some(s) = next.take() {
                *lock(&SAVED) = Some(s.save());
                post(APP_SAVED, 0, 0);
            }
        });
    }
    pub fn saved(&mut self) {
        match lock(&SAVED).take() {
            None => {}
            Some(Ok(())) => {
                self.save_errors = 0;
                self.warnings.retain(|w| !w.starts_with(NOT_SAVED));
            }
            Some(Err(e)) => {
                // often another program only has the file open for a moment
                self.save_errors += 1;
                self.timer(TIMER_SAVE, 1000);
                diag::log(&format!("save failed: {e}"));
                if self.save_errors == 3 {
                    self.warnings.push(format!("{NOT_SAVED}: {e}\n\nClose the program that has the file open, take the mark \"Read-only\" off the file, or move this program to a folder you can write to."));
                    post(APP_WARN, 0, 0);
                }
            }
        }
    }
    /// Saves what is still waiting, before the settings in memory go away.
    pub fn save_now(&mut self) {
        for _ in 0..5 {
            // SAFETY: timer on our own window
            let changed = unsafe { KillTimer(self.main, TIMER_SAVE) } != 0;
            let mut next = lock(&TO_SAVE); // waits for what is being written
            if next.take().is_some() || changed {
                *lock(&SAVED) = Some(self.settings.save());
            }
            drop(next);
            self.saved();
            if self.save_errors == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    /// Reads the settings file again, so a file copied or edited by hand counts.
    pub fn reload(&mut self) {
        self.save_now();
        if self.save_errors > 0 {
            // what could not be saved stays in use
            return self.rebuild();
        }
        match self.settings.reload() {
            Ok(s) => {
                self.settings = s;
                self.rebuild();
            }
            Err(_) => {
                self.rebuild();
                self.warn("The settings file could not be read, the current settings stay in use.".into());
            }
        }
    }
    pub fn update_hotkeys(&mut self) {
        let mut list = vec![];
        let mut errors = vec![];
        let mut add = |text: &str, place: &str, scope: Scope, action: Action| {
            if text.trim().is_empty() {
                return;
            }
            match Hotkey::parse(text, scope, action) {
                Ok(h) => list.push(h),
                Err(e) => errors.push(format!("Invalid hotkey \"{text}\" ({place}): {e}.")),
            }
        };
        let s = &self.settings;
        let x = &self.cfg.extra;
        // the first hotkey in the list wins when several ones have the same key
        let any = |text: &str| if x.any_modifiers { with_any_modifiers(text) } else { text.to_string() };
        let keys = s.hotkeys();
        // all rows count, the first one first
        let characters: Vec<_> = keys.iter().filter_map(|(n, text)| Some((any(text), self.names.iter().find(|name| same_name(name, n))?))).collect();
        add(&crate::settings::text(s.get(&["g", "Suspend_Hotkeys_Hotkey"])), "Suspend switching shortcuts", Scope::Suspend, Action::Suspend);
        let key = |k: &str| crate::settings::text(s.get(&["p", "Hotkeys Settings", k]));
        for (k, place, scope, action) in [
            ("Suspend_All_Hotkeys_Hotkey", "Suspend all shortcuts", Scope::Always, Action::Command(tray::SUSPEND_ALL)),
            ("HideThumbnailsHotkey", "Hide thumbnails", Scope::Always, Action::Command(tray::HIDE)),
            ("ToggleLivePreviewsHotkey", "Pause live previews", Scope::Always, Action::Command(tray::PAUSE)),
            ("ClickThroughHotkey", "Click through thumbnails", Scope::Always, Action::Command(tray::CLICK_THROUGH)),
            ("Reload_Program_Hotkey", "Reload", Scope::Always, Action::Command(tray::RELOAD)),
            ("Exit_Program_Hotkey", "Exit", Scope::Always, Action::Command(tray::EXIT)),
            ("Close_All_EVE_Win_Hotkey", "Close all clients", Scope::Clients, Action::Command(tray::CLOSE_ALL)),
            ("Close_Active_EVE_Win_Hotkey", "Close the active client", Scope::Clients, Action::CloseActive),
            ("Minimize_All_Hotkey", "Minimize all clients", Scope::Clients, Action::Minimize(None)),
        ] {
            add(&key(k), place, scope, action);
        }
        // not before a character is logged in, so they cannot be in the way of another program
        if self.fleet {
            for (command, k) in fleet::SHORTCUTS {
                add(&crate::settings::text(s.get(&["g", "Fleet", k])), "Fleet", Scope::Always, Action::Fleet(command));
            }
        }
        for p in s.profiles() {
            add(&s.profile_hotkey(&p), &format!("profile {p}"), Scope::Always, Action::Profile(p.clone()));
        }
        for (k, place, scope, action) in [
            ("QuickGroupHotkey", "Quick Group", Scope::Quick, Action::Quick),
            ("SwitchToPreviousWindow_Hotkey", "Previous client", Scope::Clients, Action::Previous),
            ("Newest_Alert_Hotkey", "To the client with the newest alert", Scope::Clients, Action::Newest),
            ("CycleEveryLoggedIn_Hotkey", "Next logged-in character", Scope::Clients, Action::LoggedIn),
            ("Login_Screen_Cycle_Hotkey", "Next login screen", Scope::Login, Action::Login),
        ] {
            add(&any(&key(k)), place, scope, action);
        }
        for (text, name) in &characters {
            add(text, name, Scope::Names(vec![name.to_string()]), Action::Switch(name.to_string()));
        }
        for g in s.keys(&["p", "Hotkey Groups"]) {
            let names: Vec<String> = s.list(&["p", "Hotkey Groups", &g, "Characters"]).iter().map(|n| clean_title(n).to_string()).collect();
            for (key, step) in [("ForwardsHotkey", 1), ("BackwardsHotkey", -1)] {
                let text = any(&crate::settings::text(s.get(&["p", "Hotkey Groups", &g, key])));
                add(&text, &format!("group {g}"), Scope::Names(names.clone()), Action::Cycle { names: names.clone(), step });
            }
        }
        for g in s.keys(&["p", "Hotkey Groups"]) {
            let names: Vec<String> = s.list(&["p", "Hotkey Groups", &g, "Characters"]).iter().map(|n| clean_title(n).to_string()).collect();
            let text = |key| crate::settings::text(s.get(&["p", "Hotkey Groups", &g, key]));
            add(&any(&text("FirstCharHotkey")), &format!("group {g}"), Scope::Names(names.clone()), Action::First(names.clone()));
            add(&text("MinimizeHotkey"), &format!("group {g}"), Scope::Names(names.clone()), Action::Minimize(Some(names)));
        }
        for (p, key) in &x.programs {
            let list = vec![p.clone()];
            add(&any(key), &p.0, Scope::Programs(list.clone()), Action::Programs { id: String::new(), programs: list, step: 1 });
        }
        for g in &x.program_groups {
            for (key, step) in [(&g.next, 1), (&g.previous, -1)] {
                let action = Action::Programs { id: g.name.clone(), programs: g.programs.clone(), step };
                add(&any(key), &format!("group {}", g.name), Scope::Programs(g.programs.clone()), action);
            }
        }
        let old = std::mem::replace(&mut *lock(&HOTKEYS), Arc::new(list));
        self.old_hotkeys.retain(|l| l.iter().any(|h| h.pending.load(Relaxed)));
        self.old_hotkeys.push(old);
        hook::list_changed();
        for e in errors {
            self.warn(e);
        }
    }

    // --- clients and thumbnails ---

    fn find_clients(&mut self) -> Vec<HWND> {
        let mut found = vec![];
        let mut seen = vec![];
        let mut h: HWND = null_mut();
        loop {
            // SAFETY: a window that disappears in between only ends the search early
            h = unsafe { FindWindowExW(null_mut(), h, windows_sys::w!("trinityWindow"), null()) };
            if h.is_null() {
                break;
            }
            if seen.contains(&h) {
                break; // the stacking order changed during the search
            }
            seen.push(h);
            // SAFETY: state query
            if unsafe { IsWindowVisible(h) } == 0 {
                continue;
            }
            let game = self.known.get(&h).copied().or_else(|| is_game(h));
            if let Some(game) = game {
                self.known.insert(h, game);
            }
            if game == Some(true) {
                found.push(h);
            }
        }
        self.known.retain(|h, _| seen.contains(h));
        found
    }
    /// Runs every 50 ms, or as often as chosen, and whenever another window comes to the front.
    pub fn tick(&mut self) {
        let start = Instant::now();
        self.lost_drag();
        let logins = !fleet::state().data.logins.is_empty();
        if std::mem::replace(&mut self.fleet, logins) != logins {
            self.update_hotkeys();
        }
        let mut found: Vec<(HWND, String)> = self.find_clients().into_iter().map(|h| (h, String::new())).collect();
        let programs = self.find_programs().into_iter().filter(|p| !found.iter().any(|f| f.0 == p.0)).collect::<Vec<_>>();
        found.extend(programs);
        // after a restart in the same order as before; otherwise the one used last is the first
        found.sort_by_key(|f| self.old.iter().position(|o| o.0 == f.0).unwrap_or(usize::MAX));
        // windows of programs whose title fits another line of the list now
        let line = |c: &Client| found.iter().find(|f| f.0 == c.eve && f.1 != c.program).map(|f| f.1.clone());
        let lines: Vec<(usize, String, bool)> = self.clients.iter().enumerate().filter_map(|(i, c)| Some((i, line(c)?, self.never_shown(i)))).collect();
        for (i, program, _) in &lines {
            self.clients[*i].program.clone_from(program);
        }
        for (i, _, hidden) in lines {
            if hidden || self.saved_place(i).is_some() {
                self.go_home(i);
            }
            self.set_text(i);
            self.refresh(i);
        }
        let mut changed = false;
        for (eve, program) in &found {
            let (eve, title) = (*eve, window_text(*eve));
            match self.clients.iter_mut().position(|c| c.eve == eve) {
                None => {
                    self.create(eve, title, program);
                    changed = true;
                }
                Some(i) => {
                    self.clients[i].missing = None;
                    if self.clients[i].title != title {
                        self.rename(i, title);
                        changed = true;
                    }
                    self.fit_source(i);
                    // SAFETY: state query
                    if unsafe { IsIconic(eve) } == 0 {
                        let c = &mut self.clients[i];
                        (c.place, c.restoring) = (Some(client_place(eve)), None);
                    } else if self.switch.as_ref().is_none_or(|s| s.to != eve) {
                        self.clients[i].minimizing = None;
                    }
                }
            }
        }
        let mut gone = false;
        self.clients.retain_mut(|c| {
            if found.iter().any(|f| f.0 == c.eve) || c.missing.get_or_insert(start).elapsed() < GONE {
                return true;
            }
            destroy(c);
            gone = true;
            false
        });
        if changed || gone {
            QUICK.store(self.clients.iter().any(|c| c.quick.is_some()), Relaxed);
            self.share_clients();
            self.history.retain(|h| self.clients.iter().any(|c| c.eve == *h));
            if self.clients.is_empty() {
                self.next_spot = None;
            }
            if self.cfg.extra.system_colors {
                self.texts_changed();
            }
            if self.cfg.extra.only_list {
                (0..self.clients.len()).for_each(|i| self.refresh(i));
            }
        }
        if !self.paused
            && self.links_now()
            && let Some(i) = self.clients.iter().position(|c| !c.linked)
        {
            self.link(i);
        }
        self.follow_foreground();
        self.check_zoom();
        self.update_panels();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if ms > 15.0 {
            diag::log(&format!("SLOW tick {ms:.1} ms"));
        }
    }
    /// The buttons of the fleet and the lists are there while a client is open and hide together with the thumbnails,
    /// but not in front of the settings window, where they are turned on.
    pub fn update_panels(&mut self) {
        let (fg, own) = (front(), SETTINGS_WINDOW.load(Relaxed));
        let hidden = self.cfg.hide_on_lost_focus && (self.away || self.active.is_null()) && (fg.is_null() || fg as isize != own);
        let shown = !hidden && self.clients.iter().any(|c| !c.is_program());
        let lists = if shown { self.lists() } else { vec![] };
        panels::update(&self.settings, lists, self.fleet && shown, self.cfg.extra.no_capture);
        let windows: Vec<HWND> = self.clients.iter().flat_map(Client::windows).collect();
        gui::stay_in_front(&[&windows[..], &panels::lists()].concat(), fg);
        panels::uncover(&windows, own as HWND);
    }
    /// The client list and the alert history, when they are turned on.
    fn lists(&mut self) -> Vec<List> {
        let x = &self.cfg.extra;
        let (clients, systems, rows) = (x.client_list, x.list_systems, x.alert_lines);
        let figures = [x.logs.figures.bounty, x.logs.figures.mining, x.logs.figures.session, x.cpu, x.memory].iter().filter(|on| **on).count() as i32;
        let mut lists = vec![];
        if clients {
            let mut lines: Vec<(bool, Line)> = (0..self.clients.len()).map(|i| (self.clients[i].name.is_empty(), self.line(i, systems))).collect();
            lines.sort_by_cached_key(|l| (l.0, l.1.name.to_lowercase()));
            lists.push(List { name: panels::CLIENTS_LIST, rows: lines.len(), width: 450 + 80 * (figures - 2).max(0), lines: lines.into_iter().map(|l| l.1).collect() });
        }
        if let Some(rows) = rows {
            // of two windows with one character the one used last counts, or else the newest one
            let place = |c: &&Client| self.history.iter().position(|h| *h == c.eve).unwrap_or(usize::MAX);
            let client = |name: &str| self.clients.iter().rev().filter(|c| c.name == name && !c.is_program()).min_by_key(place);
            let past: Vec<_> = self.past.iter().take(rows).map(|p| (client(&p.name).map_or(null_mut(), |c| c.eve), p.clone())).collect();
            let lines = past.into_iter().map(|(eve, p)| Line {
                eve,
                time: p.time,
                name: self.shown_as(&p.name, &p.name),
                system: String::new(),
                system_color: None,
                note: EVENTS[p.event].1.into(),
                alert: Some(swapped(self.cfg.extra.alerts[p.event].color)),
                active: None,
            });
            lists.push(List { name: panels::HISTORY, rows, width: 500, lines: lines.collect() });
        }
        lists
    }
    /// A client in the list: an alert, or else what else is known about it.
    fn line(&mut self, i: usize, systems: bool) -> Line {
        let name = self.label(i);
        let c = &self.clients[i];
        let info = if c.is_program() { Info::default() } else { lock(&TEXTS).get(&c.name).cloned().unwrap_or_default() };
        let alert = self.alert_on(c);
        let figures = || info.figures.iter().map(|f| f.0.as_str()).chain(self.load(c)).collect::<Vec<_>>().join("   ");
        let note = match alert {
            Some(e) => EVENTS[e].1.into(),
            None if c.name.is_empty() => "login screen".into(),
            None => Some(figures()).filter(|f| !f.is_empty()).unwrap_or_else(|| info.dps.clone()),
        };
        Line {
            eve: c.eve,
            time: String::new(),
            name: if name.is_empty() { "EVE".into() } else { name },
            system_color: if self.cfg.extra.system_colors { self.colors.get(&info.system) } else { None },
            system: if systems { info.system } else { String::new() },
            note,
            alert: alert.map(|e| swapped(self.cfg.extra.alerts[e].color)),
            active: (c.eve == self.active && !self.away).then(|| swapped(self.cfg.custom(&c.name).border.unwrap_or(self.cfg.highlight_color))),
        }
    }
    fn follow_foreground(&mut self) {
        let fg = front();
        if fg.is_null() {
            return;
        }
        // SAFETY: state query
        let in_game = self.clients.iter().any(|c| c.eve == fg) && unsafe { IsIconic(fg) } == 0;
        if in_game {
            if let Some(s) = self.switch.as_mut().filter(|s| s.to == fg && !s.arrived) {
                s.arrived = true;
                diag::log(&format!("switch {:.1} ms", s.started.elapsed().as_secs_f64() * 1000.0));
            }
            // the client of a switch counts as used at once; here the switch did not come and the old client is used on
            if self.switch.is_none() && self.history.first() != Some(&fg) {
                self.used(fg);
            }
            let back = self.unfocused.take().is_some();
            self.away = false;
            let changed = fg != self.active;
            if changed || self.lit != fg {
                (self.active, self.lit) = (fg, fg);
                if changed {
                    self.activated(fg);
                }
                if let Some(c) = self.clients.iter().find(|c| c.eve == fg).filter(|_| self.cfg.topmost) {
                    // SAFETY: our own window
                    unsafe { SetWindowPos(c.thumb, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                    self.raise_zoom();
                }
                self.update_borders();
            }
            if back {
                if self.cfg.extra.clear_on_switch
                    && let Some(c) = self.clients.iter_mut().find(|c| c.eve == fg)
                {
                    c.alert = None;
                }
                self.active_shown();
            }
            if self.show_pending || self.hiding {
                (self.show_pending, self.hiding) = (false, false);
                for i in 0..self.clients.len() {
                    self.show(i);
                }
            }
            return;
        }
        if !self.hiding && self.cfg.hide_on_lost_focus && !self.clients.is_empty() {
            self.hiding = true;
            self.timer(TIMER_HIDE, 500);
        }
        let since = self.unfocused.get_or_insert_with(Instant::now).elapsed();
        let delay = Duration::from_millis(self.cfg.extra.border_clear_delay as u64);
        if !self.lit.is_null() && (since >= delay || !self.cfg.highlight) {
            self.lit = null_mut();
            self.update_borders();
        }
        if !self.away && since >= Duration::from_millis(500) {
            self.away = true;
            self.active_shown();
        }
    }
    /// Shows or hides what is hidden only for the active client.
    fn active_shown(&mut self) {
        let Some(i) = self.clients.iter().position(|c| c.eve == self.active) else { return };
        self.refresh(i);
        self.set_text(i);
        self.shape_border(i);
    }
    /// 500 ms after the game lost the focus.
    pub fn hide_all(&mut self) {
        // SAFETY: timer on our own window
        unsafe { KillTimer(self.main, TIMER_HIDE) };
        let fg = front();
        if self.hiding && fg.is_null() {
            return self.timer(TIMER_HIDE, 500); // no window has the focus for a moment
        }
        if self.hiding && !self.clients.iter().any(|c| c.eve == fg && unsafe { IsIconic(fg) } == 0) {
            for c in &self.clients {
                // the login screen has no character to switch to, its thumbnail stays
                let all = c.windows();
                for w in if c.name.is_empty() { &all[2..] } else { &all[..] } {
                    show(*w, false);
                }
            }
        }
    }
    fn show(&self, i: usize) {
        let c = &self.clients[i];
        let x = &self.cfg.extra;
        let visible = !(self.never_shown(i) || c.hidden || self.paused || x.hide_all || x.only_list && self.clients.iter().any(|c| !c.is_program()) || x.hide_active && c.eve == self.active && !self.away);
        show(c.thumb, visible);
        show(c.overlay, visible && self.cfg.show_text);
        // see `hide_all`
        show(c.border, visible && !(self.hiding && c.name.is_empty()));
    }

    fn create(&mut self, eve: HWND, title: String, program: &str) {
        let old = self.old.iter().find(|o| o.0 == eve);
        // after a restart with its title from before: who has logged in meanwhile gets their own place and marks from `rename`
        let title = old.map_or(title, |o| o.1.clone());
        let name = clean_title(&title).to_string();
        let was = old.filter(|_| name.is_empty()).map_or(&name, |o| &o.2).clone();
        let again = old.is_some();
        let stay = self.stay && again;
        let [thumb, overlay, border] = new_windows(&self.cfg, self.main, &name, self.cfg.start);
        let client = Client {
            eve,
            title,
            name: name.clone(),
            thumb,
            overlay,
            border,
            dwm: 0,
            source: (0, 0),
            place: None,
            restoring: None,
            minimizing: None,
            moving: None,
            frame: None,
            missing: None,
            program: program.to_string(),
            was,
            linked: false,
            hidden: false,
            excluded: false,
            quick: None,
            alert: None,
        };
        diag::log(&format!("new client, {} now", self.clients.len() + 1));
        self.clients.push(client);
        let i = self.clients.len() - 1;
        if (!self.cfg.extra.slow_start || again) && !self.paused {
            self.link(i);
        }
        self.go_home(i);
        self.set_text(i);
        self.fit_thumb(i);
        if !stay {
            self.restore_client(i);
        }
        self.shape_border(i);
        // the login screen has no character to switch to by hotkey, so it always shows
        if !self.cfg.hide_on_lost_focus || name.is_empty() {
            self.show(i);
        }
        if self.hiding {
            self.timer(TIMER_HIDE, 500);
        }
        self.show_pending = true;
        if program.is_empty() {
            self.add_name(name);
        }
    }
    fn rename(&mut self, i: usize, title: String) {
        let name = clean_title(&title).to_string();
        let (hidden, before) = (self.never_shown(i), window_rect(self.clients[i].thumb));
        // its own place in the row: without the search for free places it would move on at every login
        let placed = !self.cfg.extra.place_free && !hidden && self.saved_place(i).is_none() && (self.cfg.extra.place_login || before != self.cfg.start) && !self.other_rects(i).iter().any(|o| (o.0, o.1) == (before.0, before.1));
        let c = &mut self.clients[i];
        c.title = title;
        if c.name == name {
            return;
        }
        c.name = name.clone();
        // SAFETY: our own window
        unsafe { SetWindowTextW(c.thumb, wide(&name).as_ptr()) };
        if c.is_program() {
            self.set_text(i);
            return;
        }
        let x = &self.cfg.extra;
        let again = x.keep_place && c.was == name;
        if !name.is_empty() {
            if !c.was.is_empty() && c.was != name {
                // another character, not the one that was chosen
                (c.excluded, c.quick, c.hidden) = (false, None, false);
            }
            c.was.clone_from(&name);
            NEW_LOGIN.store(true, Relaxed);
        }
        c.quick = c.quick.filter(|_| x.keep_quick);
        c.excluded &= x.keep_excluded;
        c.alert = None;
        QUICK.store(self.clients.iter().any(|c| c.quick.is_some()), Relaxed);
        let rect = if !name.is_empty() { self.settings.thumb_pos(&name) } else { (!self.cfg.extra.keep_place).then_some(self.cfg.start) };
        if let Some(r) = rect {
            self.settle(i, r);
        }
        // the thumbnail of the same character stays where it was, unless another one stands there now;
        // so does a login screen, unless its character is on another client
        let covered = self.cfg.extra.place_free && place::covered(before, &self.other_rects(i));
        let stays = placed && !name.is_empty() || again && !covered;
        // so does one at a free place: it was moved there by hand on the login screen
        let stays = stays || self.cfg.extra.place_free && !name.is_empty() && !hidden && before != self.cfg.start && !self.other_rects(i).iter().chain(&self.offline(i)).any(|o| place::overlap(&before, o));
        if (rect.is_none() != name.is_empty() || rect.is_none() && (hidden || covered && self.place_key(i).is_empty())) && !stays {
            self.auto_place(i);
        } else if rect.is_some_and(|r| r != before || hidden) {
            self.make_room(&[i]);
        }
        self.set_text(i);
        self.restore_client(i);
        self.shape_border(i);
        self.show_pending = true;
        // SAFETY: state query
        if !self.cfg.hide_on_lost_focus || name.is_empty() || unsafe { IsWindowVisible(self.clients[i].thumb) } != 0 {
            self.show(i);
        }
        if self.hiding {
            // it was the login screen, whose thumbnail stays; now it hides like the others
            self.timer(TIMER_HIDE, 500);
        }
        self.add_name(name);
    }
    fn add_name(&mut self, name: String) {
        if !name.is_empty() && !self.names.contains(&name) {
            self.names.push(name);
            self.update_hotkeys();
        }
    }
    fn set_text(&mut self, i: usize) {
        let name = self.label(i);
        let c = &self.clients[i];
        let x = &self.cfg.extra;
        let mut info = if c.is_program() { Info::default() } else { lock(&TEXTS).get(&c.name).cloned().unwrap_or_default() };
        if x.hide_focused_dps && c.eve == self.active && !self.away {
            (info.dps, info.types) = Default::default();
        }
        if let Some(load) = self.load(c) {
            add_load(&mut info.figures, load.into(), x.strip);
        }
        if x.hide_focused_figures && c.eve == self.active && !self.away {
            info.figures.clear();
        }
        let event = self.alert_on(c).filter(|_| x.alert_text).map_or("", |e| EVENTS[e].1);
        let text = Text {
            name,
            system_color: if x.system_colors { self.colors.get(&info.system) } else { None },
            system: info.system,
            dps: info.dps,
            types: info.types,
            event: event.into(),
            figures: info.figures,
            strip: x.strip.then_some(self.cfg.highlight_width),
            fit: x.fit_text,
            font: self.cfg.text_font.clone(),
            size: self.cfg.text_size,
            color: self.cfg.custom(&c.name).text.unwrap_or(self.cfg.text_color),
            margin: self.cfg.text_margin,
        };
        overlay::set(c.overlay, text);
        if let Some(large) = self.zoom.as_ref().filter(|z| z.thumb == c.thumb).and_then(|z| z.large.as_ref()) {
            overlay::enlarge(c.overlay, large.windows[1], large.by);
        }
    }
    /// Computing time and memory of a client as text.
    fn load(&self, c: &Client) -> Option<&str> {
        if !(self.cfg.extra.cpu || self.cfg.extra.memory) || c.is_program() {
            return None;
        }
        self.usage.get(&process_of(c.eve)).map(|u| u.2.as_str()).filter(|u| !u.is_empty())
    }
    /// Reads how much of the computer the clients use. Only runs while it is shown.
    pub fn usage_tick(&mut self) {
        let x = &self.cfg.extra;
        let (cpu, memory) = (x.cpu, x.memory);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let ids: HashSet<u32> = self.clients.iter().filter(|c| !c.is_program()).map(|c| process_of(c.eve)).collect();
        self.usage.retain(|id, _| ids.contains(id));
        for id in ids {
            let (Some((time, bytes)), now) = (usage(id), Instant::now()) else { continue };
            let share = self.usage.get(&id).map(|(before, at, _)| time.saturating_sub(*before) as f64 / 1e5 / (now - *at).as_secs_f64().max(0.1) / cores);
            let mut parts = vec![];
            if let Some(share) = share.filter(|_| cpu) {
                parts.push(format!("CPU {share:.0} %"));
            }
            if memory {
                parts.push(format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64));
            }
            self.usage.insert(id, (time, now, parts.join("   ")));
        }
        for i in 0..self.clients.len() {
            self.set_text(i);
        }
    }
    /// The log reader has new systems or DPS values.
    pub fn texts_changed(&mut self) {
        if self.cfg.extra.system_colors {
            let texts = lock(&TEXTS);
            self.colors.update(self.clients.iter().filter(|c| !c.is_program()).filter_map(|c| texts.get(&c.name)).map(|t| t.system.as_str()));
        }
        for i in 0..self.clients.len() {
            self.set_text(i);
        }
    }
    fn place_thumb(&mut self, i: usize, r: Rect4) {
        for w in self.clients[i].windows() {
            place(w, r);
        }
        self.fit_thumb(i);
        self.shape_border(i);
    }
    /// Follows size changes of the client window.
    fn fit_source(&mut self, i: usize) {
        let c = &self.clients[i];
        let mut r = RECT::default();
        // SAFETY: r is valid for writing
        unsafe { GetClientRect(c.eve, &mut r) };
        if (r.right, r.bottom) != c.source && r.right > 0 && r.bottom > 0 {
            self.fit_thumb(i);
        }
    }
    fn fit_thumb(&mut self, i: usize) {
        let c = &mut self.clients[i];
        let (_, _, w, h) = window_rect(c.thumb);
        c.source = fit_picture(c.dwm, c.eve, w, h);
        if let Some(large) = self.zoom.as_ref().filter(|z| z.thumb == c.thumb).and_then(|z| z.large.as_ref()) {
            let (_, _, w, h) = window_rect(large.windows[0]);
            fit_picture(large.dwm, c.eve, w, h);
        }
    }

    // --- the enlarged thumbnail under the mouse ---

    /// The mouse is over a thumbnail and holds no button.
    fn hover(&mut self, thumb: HWND) {
        let Some(percent) = self.cfg.extra.zoom.filter(|_| self.drag.is_none() && self.zoom.as_ref().is_none_or(|z| z.thumb != thumb)) else { return };
        self.zoom = None;
        let Some(c) = self.clients.iter().find(|c| c.thumb == thumb) else { return };
        let small = window_rect(thumb);
        let (_, _, w, h) = small;
        let r = place::enlarged(small, percent, place::monitor_at(small.0 + w / 2, small.1 + h / 2));
        let windows = new_windows(&self.cfg, self.main, "Enlarged", r);
        let mut large = Large { windows, dwm: 0, by: r.2 as f64 / w.max(1) as f64 };
        // SAFETY: our own windows and valid pointers; the mouse goes through the copy to the thumbnails
        unsafe {
            SetWindowLongPtrW(windows[0], GWL_EXSTYLE, GetWindowLongPtrW(windows[0], GWL_EXSTYLE) | WS_EX_TRANSPARENT as isize);
            SetLayeredWindowAttributes(windows[0], 0, 255, LWA_ALPHA);
            DwmRegisterThumbnail(windows[0], c.eve, &mut large.dwm);
            let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: thumb, dwHoverTime: 0 };
            TrackMouseEvent(&mut leave);
        }
        fit_picture(large.dwm, c.eve, r.2, r.3);
        overlay::enlarge(c.overlay, windows[1], large.by);
        shape(windows[2], Some([(0xFF_FFFF, 2), (0xFF_FFFF, 0)]), r.2, r.3);
        self.zoom = Some(Zoom { thumb, large: Some(large) });
        self.raise_zoom();
        for (window, shown) in windows.into_iter().zip([true, self.cfg.show_text, true]) {
            show(window, shown);
        }
    }
    /// The enlarged thumbnail in front of all others: the picture, then its text and its border. The others stay where they are.
    fn raise_zoom(&self) {
        for w in self.zoom.iter().filter_map(|z| z.large.as_ref()).flat_map(|l| l.windows) {
            // SAFETY: our own window
            unsafe { SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        }
    }
    /// Windows does not always tell that the mouse has left a thumbnail.
    fn check_zoom(&mut self) {
        // SAFETY: state query
        self.zoom.take_if(|z| !inside(window_rect(z.thumb), cursor()) || unsafe { IsWindowVisible(z.thumb) } == 0);
    }

    // --- borders ---

    fn update_borders(&mut self) {
        // the new border first, then the old one goes
        let active = self.clients.iter().position(|c| c.eve == self.active);
        for i in active.into_iter().chain((0..self.clients.len()).filter(|i| Some(*i) != active)) {
            self.shape_border(i);
        }
    }
    /// The border window always lies on top of the thumbnail; only its shape changes,
    /// which is much faster than showing and hiding windows.
    fn shape_border(&mut self, i: usize) {
        let cfg = &self.cfg;
        let alert = self.alert_on(&self.clients[i]);
        let c = &mut self.clients[i];
        let custom = cfg.custom(&c.name);
        let x = &cfg.extra;
        let frame = if c.eve == self.lit && cfg.highlight {
            Some((custom.border.unwrap_or(cfg.highlight_color), cfg.highlight_width))
        } else if c.excluded {
            Some((x.excluded_color, cfg.highlight_width))
        } else if c.quick.is_some() {
            Some((x.quick_color, cfg.highlight_width))
        } else if cfg.all_borders && c.eve != self.lit {
            Some((custom.inactive.unwrap_or(cfg.inactive_color), cfg.inactive_width))
        } else {
            None
        };
        let (_, _, w, h) = window_rect(c.thumb);
        let flash = alert.filter(|_| x.flash.is_some() && c.alert.as_ref().is_some_and(|a| a.on)).map(|e| (x.alerts[e].color, cfg.highlight_width));
        let frame = both_borders(frame, flash, x.alert_layout).map(|f| (f, w, h));
        if frame != c.frame {
            shape(c.border, frame.map(|f| f.0), w, h);
            c.frame = frame;
        }
    }

    // --- switching ---

    fn wants_maximized(&self, eve: HWND) -> bool {
        let client = self.clients.iter().find(|c| c.eve == eve && !c.is_program());
        client.is_some_and(|c| self.cfg.always_maximize || self.cfg.track_positions && self.settings.client_pos(&c.name).is_some_and(|(_, max)| max))
    }
    pub fn activate(&mut self, eve: HWND, mask: bool) {
        // SAFETY: state queries
        let from = front();
        if from == eve && unsafe { IsIconic(eve) } == 0 && self.switch.as_ref().is_none_or(|s| s.to == eve) {
            if mask {
                press_own_key();
            }
            return;
        }
        COMING.store(eve as isize, Relaxed);
        if self.clients.iter().any(|c| c.eve == eve) {
            self.used(eve);
        }
        let mut late = vec![];
        if let Some(s) = self.switch.take() {
            // SAFETY: state query
            late.extend(s.late.into_iter().chain([s.to]).filter(|h| *h != eve && (*h != from || unsafe { IsIconic(*h) } != 0)));
        }
        self.switch = Some(Switch { to: eve, from, late, tries: 0, retried: false, waiting: true, started: Instant::now(), arrived: false });
        press_own_key();
        self.timer(TIMER_ENSURE, 60);
        if self.cfg.minimize_inactive && self.clients.iter().any(|c| c.eve == eve && !c.is_program()) {
            self.keep = eve;
            self.timer(TIMER_MINIMIZE, self.cfg.minimize_delay);
        }
    }
    /// The program's own hotkey came back. Windows lets the receiver of a hotkey change the active window.
    pub fn own_key(&mut self) {
        let Some(s) = self.switch.as_mut().filter(|s| s.waiting) else { return };
        s.waiting = false;
        let eve = s.to;
        let maximize = self.wants_maximized(eve);
        // SAFETY: calls on another program's window only fail when it is gone
        unsafe {
            if IsIconic(eve) != 0 {
                restore(&mut self.clients, eve, maximize);
            } else if maximize && IsZoomed(eve) == 0 {
                ShowWindowAsync(eve, SW_SHOWMAXIMIZED);
            }
            SetForegroundWindow(eve);
        }
    }
    /// Checks for a while that the client really came to the front and is not minimized.
    pub fn ensure(&mut self) {
        let maximize = self.switch.as_ref().is_some_and(|s| self.wants_maximized(s.to));
        let (mut done, mut press, mut back) = (true, false, false);
        if self.switch.as_ref().is_some_and(|s| s.waiting && s.tries == 0) {
            // Windows blocks the own key while a program with administrator rights is active
            self.own_key();
        }
        let clients = &mut self.clients;
        if let Some(s) = &mut self.switch {
            s.tries += 1;
            // SAFETY: state queries; the restore is asynchronous
            unsafe {
                let fg = front();
                let stolen = s.late.iter().position(|h| *h == fg);
                let elsewhere = !fg.is_null() && fg != s.to && stolen.is_none() && (s.arrived || fg != s.from && !clients.iter().any(|c| c.eve == fg));
                // no window is in front until a client that is loading takes the switch, which can last seconds
                let loading = fg.is_null() && !s.arrived;
                let minimizing = clients.iter().any(|c| c.eve == s.to && c.is_minimizing());
                if minimizing && (fg.is_null() || fg == s.to) {
                    // three more looks once another window is in front: the player goes on with that one,
                    // or Windows has activated it a moment before the client is minimized
                    s.tries = 4;
                }
                let opening = clients.iter().any(|c| c.restoring.is_some() && s.late.contains(&c.eve) && IsIconic(c.eve) != 0);
                if minimizing && IsIconic(s.to) != 0 {
                    // the command was still on its way when the player came back to the client
                    restore(clients, s.to, maximize);
                    (s.from, s.arrived, s.tries, s.waiting, press, done) = (fg, false, 1, true, true, false);
                    diag::log("switch after minimizing");
                } else if (s.tries <= 6 || loading || opening || stolen.is_some()) && IsWindow(s.to) != 0 && (!elsewhere || minimizing) {
                    done = false;
                    if IsIconic(s.to) != 0 {
                        restore(clients, s.to, maximize);
                    } else if let Some(i) = stolen.filter(|_| IsIconic(fg) == 0) {
                        // once for every client, which can be minimized after that
                        s.late.remove(i);
                        (s.from, s.arrived, s.tries, s.waiting, press, back) = (fg, false, 1, true, true, true);
                        diag::log("switch taken back");
                    } else if fg != s.to && !s.retried && (s.tries == 1 || !s.arrived) {
                        (s.retried, s.waiting, press) = (true, true, true);
                        diag::log("switch repeated");
                    }
                }
            }
        }
        if press {
            press_own_key();
        }
        if back && self.cfg.minimize_inactive {
            self.timer(TIMER_MINIMIZE, self.cfg.minimize_delay);
        }
        if done {
            // SAFETY: timer on our own window
            unsafe { KillTimer(self.main, TIMER_ENSURE) };
            self.switch = None;
            COMING.store(0, Relaxed);
        }
    }
    pub fn minimize_others(&mut self) {
        /// Not before the client answers: one that is loading would do it seconds later, also when it is the active one again.
        unsafe extern "system" fn answered(eve: HWND, _: u32, _: usize, _: isize) {
            post(APP_MINIMIZE, eve as usize, 0);
        }
        // SAFETY: timer on our own window; the clients are asked without waiting
        unsafe {
            KillTimer(self.main, TIMER_MINIMIZE);
            for c in self.clients.iter().filter(|c| self.unused(c)) {
                SendMessageCallbackW(c.eve, WM_NULL, 0, 0, Some(answered), 0);
            }
        }
    }
    pub fn minimize(&mut self, eve: HWND) {
        if let Some(i) = self.clients.iter().position(|c| c.eve == eve && self.unused(c)) {
            (self.clients[i].restoring, self.clients[i].minimizing) = (None, Some(Instant::now()));
            // SAFETY: asynchronous call on the client
            unsafe { ShowWindowAsync(eve, SW_FORCEMINIMIZE) };
        }
    }
    /// Asks a client to minimize itself.
    fn put_down(&mut self, i: usize) {
        let eve = self.clients[i].eve;
        self.clients[i].restoring = None;
        self.switch.take_if(|s| s.to == eve);
        // SAFETY: a posted message, which fails when the window is gone
        unsafe { PostMessageW(eve, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0) };
    }
    /// Minimizes these characters or all clients. The active one is the last, or Windows would bring the others to the front.
    fn put_down_all(&mut self, names: Option<&[String]>) {
        let member = |c: &Client| names.is_none_or(|names| Some(c.character(self.cfg.extra.keep_hotkeys)).filter(|c| !c.is_empty()).is_some_and(|c| names.iter().any(|n| same_name(n, c))));
        // SAFETY: state query
        let open = |c: &Client| unsafe { IsIconic(c.eve) } == 0 || c.restoring.is_some();
        let wanted = |c: &Client| !c.is_program() && member(c) && open(c) && !self.cfg.dont_minimize.contains(&c.name.to_lowercase());
        let mut list: Vec<usize> = (0..self.clients.len()).filter(|i| wanted(&self.clients[*i])).collect();
        list.sort_by_key(|i| self.clients[*i].eve == front());
        for i in list {
            self.put_down(i);
        }
    }
    /// Is it one of the other clients that are minimized after switching?
    fn unused(&self, c: &Client) -> bool {
        // SAFETY: state query
        let open = unsafe { IsIconic(c.eve) } == 0 || c.restoring.is_some();
        self.cfg.minimize_inactive && open && c.eve != self.keep && c.eve != front() && !c.is_program() && !c.name.is_empty() && !self.cfg.dont_minimize.contains(&c.name.to_lowercase())
    }
    /// Some = a command of the tray menu to run, which must not happen inside `with`.
    /// `w`: place in the list, and above 16 bits whether the key is held.
    pub fn hotkey(&mut self, w: usize, list_id: isize) -> Option<usize> {
        let i = w & 0xFFFF;
        self.held = w > 0xFFFF;
        let newest = Arc::clone(&lock(&HOTKEYS));
        let list = Arc::clone(self.old_hotkeys.iter().chain([&newest]).find(|l| Arc::as_ptr(l) as isize == list_id)?);
        let mut h = list.get(i)?;
        if !h.pending.swap(false, Relaxed) {
            return None; // meant for an older list at the same address
        }
        if !Arc::ptr_eq(&list, &newest) {
            // pressed while the list was made again: what these keys do now
            h = newest.iter().find(|n| n.same_keys(h) && live(n))?;
        }
        let mut command = None;
        self.not_quick(self.current());
        // a character can have two windows, for example a disconnected one: the one used last counts
        let order = self.find_clients();
        let place = |h: HWND| [&self.history, &order].map(|list| list.iter().position(|o| *o == h).unwrap_or(usize::MAX));
        let keep = self.cfg.extra.keep_hotkeys;
        let online = |name: &str| {
            let find = |f: &dyn Fn(&&Client) -> bool| self.clients.iter().filter(|c| !name.is_empty() && !c.is_program() && alive(c.eve)).filter(f).min_by_key(|c| place(c.eve)).map(|c| c.eve);
            find(&|c| same_name(&c.name, name)).or_else(|| find(&|c| keep && c.name.is_empty() && same_name(&c.was, name)))
        };
        // skips characters that are not in the groups right now
        let member = |name: &str| online(name).filter(|h| self.in_groups(*h));
        let now = self.after_quick.filter(|_| !matches!(h.action, Action::Quick | Action::Previous | Action::Newest)).unwrap_or_else(|| self.current());
        let at = |list: &[HWND]| list.iter().position(|h| *h == now);
        let to = match &h.action {
            // a held key does these only once
            Action::Suspend | Action::CloseActive | Action::Minimize(_) | Action::Newest | Action::Command(_) | Action::Profile(_) | Action::Fleet(_) if self.held => return None,
            Action::Suspend => {
                toggle_suspend();
                None
            }
            Action::Switch(name) => online(name),
            Action::Cycle { names, step } => {
                let active = self.clients.iter().find(|c| c.eve == now).map_or("", |c| c.character(keep));
                let at = names.iter().position(|n| same_name(n, active));
                let targets: Vec<_> = names.iter().map(|n| member(n)).collect();
                let id = names.join("\n");
                self.cycle(&id, at, self.last_place(&id), &targets, *step)
            }
            Action::First(names) => {
                let to = names.iter().enumerate().find_map(|(i, n)| Some((i, member(n)?)));
                self.after_quick = None;
                if let Some(first) = to {
                    self.positions.insert(names.join("\n"), first);
                }
                to.map(|t| t.1)
            }
            Action::Quick => {
                let list = self.quick_group();
                let targets: Vec<_> = list.iter().copied().map(Some).collect();
                let at = at(&list);
                let to = if self.too_fast() { None } else { next_in_group(list.len(), at, 1, |i| alive(list[i])).and_then(|i| targets[i]) };
                if to.is_some() {
                    self.after_quick = self.after_quick.or(Some(now));
                    if self.cfg.extra.quick_restarts {
                        self.after_quick = Some(null_mut());
                        self.positions.clear();
                    }
                }
                to
            }
            Action::Previous => {
                let to = self.history.iter().copied().find(|h| *h != now && alive(*h));
                if self.too_fast() { None } else { to }
            }
            // the one before it when that client is active
            Action::Newest => self.past.iter().find_map(|p| online(&p.name).filter(|h| *h != now)),
            Action::LoggedIn => {
                let mut names: Vec<&str> = self.clients.iter().filter(|c| !c.name.is_empty() && !c.is_program()).map(|c| c.name.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                let active = self.clients.iter().find(|c| c.eve == now).map_or("", |c| &c.name);
                let (at, targets) = (names.iter().position(|n| *n == active), names.iter().map(|n| member(n)).collect::<Vec<_>>());
                // these lists change with every login, so only the window tells the place
                let last = self.positions.get(LOGGED_IN).and_then(|p| names.iter().position(|n| online(n) == Some(p.1)));
                self.cycle(LOGGED_IN, at, last, &targets, 1)
            }
            Action::Login => {
                let mut list: Vec<HWND> = self.clients.iter().filter(|c| !c.is_program() && c.name.is_empty() && !(keep && !c.was.is_empty())).map(|c| c.eve).collect();
                list.sort_by_cached_key(|h| (start_time(*h), *h as usize));
                if !self.cfg.extra.oldest_first {
                    list.reverse();
                }
                let targets: Vec<_> = list.iter().map(|h| Some(*h).filter(|h| self.in_groups(*h))).collect();
                let last = self.positions.get(LOGIN).and_then(|p| list.iter().position(|h| *h == p.1));
                self.cycle(LOGIN, at(&list), last, &targets, 1)
            }
            Action::Programs { id, programs, step } => {
                let open = lock(&PROGRAMS).clone();
                let list: Vec<HWND> = programs.iter().map(|p| open.iter().find(|o| o.0 == *p).map_or(null_mut(), |o| o.1 as HWND)).collect();
                if id.is_empty() {
                    list.first().copied().filter(|h| !h.is_null())
                } else {
                    // two rows can fit the same window, which counts once
                    let targets: Vec<_> = list.iter().enumerate().map(|(i, h)| Some(*h).filter(|h| !h.is_null() && !list[..i].contains(h) && self.in_groups(*h))).collect();
                    let id = format!("\0{id}{programs:?}");
                    self.cycle(&id, at(&list), self.last_place(&id), &targets, *step)
                }
            }
            Action::CloseActive => {
                let fg = front();
                if self.clients.iter().any(|c| c.eve == fg && !c.is_program()) {
                    close(fg);
                }
                None
            }
            Action::Minimize(names) => {
                self.put_down_all(names.as_deref());
                None
            }
            Action::Command(c) => {
                command = Some(*c);
                None
            }
            Action::Fleet(c) => {
                fleet::shortcut(*c);
                None
            }
            Action::Profile(name) => {
                command = self.settings.profiles().iter().position(|p| p == name).map(|i| tray::PROFILE + i);
                None
            }
        };
        match to {
            Some(eve) => self.activate(eve, h.needs_menu_mask()),
            None if h.needs_menu_mask() => press_own_key(),
            None => {}
        }
        command
    }

    // --- mouse on a thumbnail ---

    fn index(&self, thumb: HWND) -> Option<usize> {
        self.clients.iter().position(|c| c.thumb == thumb)
    }
    fn rects(&self) -> Vec<(HWND, Rect4)> {
        self.clients.iter().map(|c| (c.thumb, window_rect(c.thumb))).collect()
    }
    /// Moves or resizes to the mouse.
    fn move_drag(&mut self, all: bool, now: (i32, i32)) {
        let Some(d) = &mut self.drag else { return };
        let resizing = d.resizing;
        let (dx, dy) = (now.0 - d.from.0, now.1 - d.from.1);
        if (dx, dy) == (0, 0) && !d.moved {
            return;
        }
        d.moved = true;
        let (thumb, rects) = (d.thumb, d.rects.clone());
        let Some((_, own)) = rects.iter().find(|(t, _)| *t == thumb) else { return };
        let size = ((own.2 + dx).max(self.cfg.min_size.0), (own.3 + dy).max(self.cfg.min_size.1));
        for (t, r) in &rects {
            if (all || *t == thumb)
                && let Some(i) = self.index(*t)
            {
                self.place_thumb(i, if resizing { (r.0, r.1, size.0, size.1) } else { (r.0 + dx, r.1 + dy, r.2, r.3) });
            }
        }
    }
    fn end_drag(&mut self) {
        if let Some(d) = self.drag.take() {
            // SAFETY: releases our own capture
            unsafe { ReleaseCapture() };
            if d.moved
                && !d.resizing
                && !d.all
                && let (Some(i), Some(range)) = (self.index(d.thumb), self.cfg.snap)
                && let Some(r) = snap(window_rect(d.thumb), &self.other_rects(i), range)
            {
                self.place_thumb(i, r);
            }
            if d.moved && self.cfg.extra.auto_save {
                self.save_moved(&d);
            }
        }
    }
    fn stop_drag(&mut self) {
        if self.drag.take().is_some() {
            // SAFETY: releases our own capture
            unsafe { ReleaseCapture() };
        }
    }

    // --- tray menu commands ---

    pub fn names(&self) -> Vec<String> {
        self.clients.iter().filter(|c| !c.name.is_empty() && !c.is_program()).map(|c| c.name.clone()).collect()
    }
    pub fn save_thumb_positions(&mut self) {
        self.tick(); // who has just logged in counts too
        // a login screen can stand somewhere else than its character
        self.save_places(|a, i| !a.clients[i].key().is_empty());
    }
    /// After a drag. Windows can have moved the others, when a screen went away.
    fn save_moved(&mut self, d: &Drag) {
        let mut moved: Vec<HWND> = d.rects.iter().filter(|(t, r)| d.all && self.index(*t).is_some_and(|i| !self.clients[i].key().is_empty() || self.saved_place(i) == Some(*r))).map(|r| r.0).collect();
        moved.push(d.thumb);
        self.save_places(|a, i| moved.contains(&a.clients[i].thumb));
    }
    /// Saves these places and the ones of thumbnails that have no saved place yet.
    fn save_places(&mut self, these: impl Fn(&App, usize) -> bool) {
        for i in (0..self.clients.len()).filter(|i| !self.never_shown(*i)).collect::<Vec<_>>() {
            let key = self.place_key(i).to_string();
            if !key.is_empty() && (these(self, i) || self.saved_place(i).is_none()) {
                self.settings.set_thumb_pos(&key, window_rect(self.clients[i].thumb));
            }
        }
        self.changed();
    }
    pub fn save_client_positions(&mut self) {
        self.tick(); // who has just logged in counts too
        // a window that is still on its way to its saved position keeps that one
        let moving = |c: &Client| c.moving.is_some_and(|(place, t)| t.elapsed() < Duration::from_secs(10) && client_place(c.eve) == place);
        for c in self.clients.iter().filter(|c| !c.name.is_empty() && !c.is_program() && !moving(c)) {
            // SAFETY: state query
            let small = unsafe { IsIconic(c.eve) } != 0;
            // Windows does not tell for a minimized window that it was snapped to a screen edge
            let (r, max) = c.place.filter(|_| small).unwrap_or_else(|| client_place(c.eve));
            self.settings.set_client_pos(&c.name, r, max);
        }
        self.changed();
    }
    fn restore_client(&mut self, i: usize) {
        let c = &mut self.clients[i];
        if !self.cfg.track_positions || c.name.is_empty() || c.is_program() {
            return;
        }
        let Some((r, max)) = self.settings.client_pos(&c.name) else { return };
        c.moving = Some((client_place(c.eve), Instant::now()));
        // SAFETY: p is initialized; the change itself is asynchronous
        unsafe {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..std::mem::zeroed() };
            if GetWindowPlacement(c.eve, &mut p) == 0 {
                return;
            }
            p.flags = WPF_ASYNCWINDOWPLACEMENT;
            p.rcNormalPosition = RECT { left: r.0, top: r.1, right: r.0 + r.2, bottom: r.1 + r.3 };
            let other_monitor = MonitorFromWindow(c.eve, MONITOR_DEFAULTTONEAREST) != MonitorFromRect(&p.rcNormalPosition, MONITOR_DEFAULTTONEAREST);
            if max && other_monitor && IsZoomed(c.eve) != 0 {
                // a window that is already maximized would stay on its monitor
                p.showCmd = SW_SHOWNOACTIVATE as u32;
                SetWindowPlacement(c.eve, &p);
            }
            p.showCmd = if max { SW_SHOWMAXIMIZED } else { SW_SHOWNOACTIVATE } as u32;
            SetWindowPlacement(c.eve, &p);
        }
    }
    pub fn close_all(&mut self) {
        self.tick(); // who has just logged in can be one that stays open
        let x = &self.cfg.extra;
        // the client used last: the tray menu itself takes the focus away
        let active = self.history.iter().find(|h| self.clients.iter().any(|c| c.eve == **h && !c.is_program()));
        for c in self.clients.iter().filter(|c| !c.is_program()) {
            let keep = x.dont_close.contains(&c.name.to_lowercase())
                || x.keep_login && c.name.is_empty()
                || x.keep_active && active == Some(&c.eve)
                || x.keep_excluded_open && c.excluded
                || x.keep_quick_open && c.quick.is_some();
            if !keep {
                close(c.eve);
            }
        }
    }
    pub fn tracks_positions(&self) -> bool {
        self.cfg.track_positions
    }
    pub fn toggle_tracking(&mut self) {
        let on = !self.cfg.track_positions;
        self.settings.set(&["p", "Client Settings", "TrackClientPossitions"], (on as i32).into());
        self.changed();
    }

    // --- other programs, labels and live pictures ---

    /// Tells the keyboard hook, the log reader and the fleet about the clients.
    fn share_clients(&self) {
        let keep = self.cfg.extra.keep_hotkeys;
        let name = |c: &Client| c.character(keep).to_string();
        *lock(&CLIENTS) = self.clients.iter().filter(|c| !c.is_program()).map(|c| (c.eve as isize, name(c), !c.name.is_empty())).collect();
    }
    /// The windows of the other programs in the settings, looked for once a second.
    fn find_programs(&mut self) -> Vec<(HWND, String)> {
        let x = &self.cfg.extra;
        if self.programs.1.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            // SAFETY: state query
            return self.programs.0.iter().filter(|p| unsafe { IsWindow(p.0) } != 0).cloned().collect();
        }
        self.programs.1 = Some(Instant::now());
        let wanted: Vec<&Program> = x.programs.iter().map(|p| &p.0).chain(x.program_groups.iter().flat_map(|g| &g.programs)).collect();
        let mut open: Vec<(Program, isize)> = vec![];
        if !wanted.is_empty() {
            let mut windows = program_windows();
            windows.retain(|w| !self.clients.iter().any(|c| c.eve == w.0 && !c.is_program()));
            open = own_windows(wanted, &lock(&PROGRAMS), &windows);
        }
        // always in the same order, because the places are given in this order
        let mut first: Vec<_> = open.iter().enumerate().filter(|(i, o)| !open[..*i].iter().any(|p| p.1 == o.1)).map(|o| o.1).collect();
        first.sort_by_key(|o| (o.0.1.is_empty(), &o.0));
        let list: Vec<(HWND, String)> = first.into_iter().map(|((exe, title), h)| (*h as HWND, if title.is_empty() { exe.clone() } else { title.clone() })).collect();
        *lock(&PROGRAMS) = open;
        self.programs.0.clone_from(&list);
        list
    }
    /// The name on the thumbnail.
    fn label(&mut self, i: usize) -> String {
        let c = &self.clients[i];
        let name = c.character(self.cfg.extra.keep_label).to_string();
        // the title of another program can change all the time
        let id = if c.is_program() { &c.program } else { &name }.clone();
        self.shown_as(&name, &id)
    }
    fn shown_as(&mut self, name: &str, id: &str) -> String {
        let x = &self.cfg.extra;
        if x.anonymous && !name.is_empty() {
            let id = id.to_lowercase();
            if let Some(a) = self.aliases.get(&id) {
                return a.clone();
            }
            let random = |n: usize| std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0) as usize % n;
            let taken = |a: &str| self.aliases.values().any(|t| t.eq_ignore_ascii_case(a));
            let free: Vec<&String> = x.aliases.iter().filter(|a| !taken(a)).collect();
            let mut alias = if free.is_empty() { String::new() } else { free[random(free.len())].clone() };
            while alias.is_empty() || taken(&alias) {
                alias = format!("Pilot {}", 1000 + random(9000));
            }
            self.aliases.insert(id, alias.clone());
            return alias;
        }
        x.labels.get(&name.to_lowercase()).cloned().unwrap_or_else(|| name.into())
    }
    /// With "create previews one by one": the first ones 3 s after the start, then four a second.
    fn links_now(&self) -> bool {
        self.started.elapsed() >= Duration::from_secs(3) && Instant::now() >= self.next_link
    }
    /// Starts the live picture.
    fn link(&mut self, i: usize) {
        self.next_link = Instant::now() + Duration::from_millis(250);
        let c = &mut self.clients[i];
        c.linked = true;
        // SAFETY: a valid pointer
        let failed = c.dwm == 0 && unsafe { DwmRegisterThumbnail(c.thumb, c.eve, &mut c.dwm) } != 0;
        if failed {
            c.dwm = 0;
            // SAFETY: state query; a client that has just been closed is no failure
            if self.cfg.extra.pause_on_failure && !self.paused && unsafe { IsWindow(c.eve) } != 0 {
                self.pause();
                tray::tip("Live previews paused: Windows cannot show them now");
                return;
            }
        }
        self.fit_thumb(i);
    }
    /// Pauses the live pictures or goes on with them.
    pub fn pause(&mut self) {
        self.paused = !self.paused;
        for i in 0..self.clients.len() {
            if self.paused {
                let c = &mut self.clients[i];
                if c.dwm != 0 {
                    // SAFETY: registered by `link`
                    unsafe { DwmUnregisterThumbnail(c.dwm) };
                }
                (c.dwm, c.linked) = (0, false);
            } else {
                self.link(i);
            }
            self.refresh(i);
        }
    }
    /// Shows or hides a thumbnail after a setting changed.
    fn refresh(&self, i: usize) {
        let c = &self.clients[i];
        // SAFETY: state query
        if !self.hiding || c.name.is_empty() || unsafe { IsWindowVisible(c.thumb) } != 0 {
            self.show(i);
        }
    }
    /// The client used last is the first one in the history.
    fn used(&mut self, eve: HWND) {
        self.history.retain(|h| *h != eve);
        self.history.insert(0, eve);
        self.not_quick(eve);
    }
    /// A group goes on from this client, not from its place before the Quick Group, unless it is in the Quick Group.
    fn not_quick(&mut self, eve: HWND) {
        self.after_quick.take_if(|h| !h.is_null() && self.clients.iter().any(|c| c.eve == eve && c.quick.is_none()));
    }
    /// Another client is active now.
    fn activated(&mut self, fg: HWND) {
        self.used(fg);
        let x = &self.cfg.extra;
        let (hide_active, texts) = (x.hide_active, x.hide_focused_dps || x.hide_focused_figures || x.hide_focused_alert || x.clear_on_switch);
        if x.clear_on_switch
            && let Some(c) = self.clients.iter_mut().find(|c| c.eve == fg)
        {
            c.alert = None;
        }
        for i in 0..self.clients.len() {
            if hide_active && !self.show_pending && !self.hiding {
                self.refresh(i);
            }
            if texts {
                self.set_text(i);
            }
        }
    }

    // --- automatic places ---

    /// Finds a place for a thumbnail that has no saved one.
    fn auto_place(&mut self, i: usize) {
        let x = &self.cfg.extra;
        if self.never_shown(i) || !(if self.clients[i].name.is_empty() { x.place_login } else { x.place_unsaved }) {
            return;
        }
        let running = self.other_rects(i);
        let grid = self.grid(self.cfg.start.2, self.cfg.start.3);
        let find = |taken: &[Rect4]| grid.free_anywhere(taken, &place::monitors()).filter(|_| x.place_free);
        // a character does not get the place of one that is not running, unless there is no other
        let mut spot = find(&[self.offline(i), running.clone()].concat()).or_else(|| find(&running));
        // one that has a place stays there when no other one is free
        if !x.place_free || spot.is_none() && window_rect(self.clients[i].thumb) == self.cfg.start {
            spot = grid.next(self.next_spot).or_else(|| grid.next(None));
        }
        if let Some(s) = spot {
            self.next_spot = Some(s);
            self.settle(i, (s.0, s.1, self.cfg.start.2, self.cfg.start.3));
        }
    }
    /// The saved places of all other characters. A login screen without a character does not care about them.
    fn offline(&self, i: usize) -> Vec<Rect4> {
        let own = self.place_key(i);
        let others = self.settings.keys(&["p", "Thumbnail Positions"]).into_iter().filter(|n| !own.is_empty() && *n != own);
        others.filter_map(|n| self.settings.thumb_pos(&n)).collect()
    }
    /// Gives a thumbnail its own place. When all are being moved, it stays behind there.
    fn settle(&mut self, i: usize, r: Rect4) {
        let thumb = self.clients[i].thumb;
        if let Some(d) = &mut self.drag {
            d.rects.retain(|(t, _)| *t != thumb || *t == d.thumb);
        }
        self.place_thumb(i, r);
    }
    /// The places for thumbnails of this size.
    fn grid(&self, w: i32, h: i32) -> place::Grid {
        let (x, y, ..) = self.cfg.start;
        place::Grid { first: (x, y, w, h), screen: place::monitor_at(x, y), direction: self.cfg.extra.direction, step: self.cfg.extra.step }
    }
    fn other_rects(&self, i: usize) -> Vec<Rect4> {
        self.clients.iter().enumerate().filter(|(n, c)| *n != i && !self.never_shown(*n) && alive(c.eve)).map(|(_, c)| window_rect(c.thumb)).collect()
    }
    /// The settings say: no thumbnail for this one.
    fn never_shown(&self, i: usize) -> bool {
        let c = &self.clients[i];
        self.cfg.is_hidden(&c.name) || self.cfg.is_hidden(c.key())
    }
    /// The name its place is saved under. A login screen can keep the place of its character.
    fn place_key(&self, i: usize) -> &str {
        let c = &self.clients[i];
        if c.key().is_empty() && self.cfg.extra.keep_place && !self.clients.iter().any(|o| o.name == c.was) { &c.was } else { c.key() }
    }
    fn saved_place(&self, i: usize) -> Option<Rect4> {
        [self.place_key(i), &self.clients[i].name].into_iter().filter(|n| !n.is_empty()).find_map(|n| self.settings.thumb_pos(n))
    }
    /// To its saved place or a free one. A login screen does not cover others at the place of its character,
    /// except login screens that have no place of their own.
    fn go_home(&mut self, i: usize) {
        let login = |n: usize| self.clients[n].key().is_empty();
        let others = || (0..self.clients.len()).filter(|n| *n != i && !self.never_shown(*n) && !(login(*n) && self.saved_place(*n).is_none())).map(|n| window_rect(self.clients[n].thumb)).collect::<Vec<_>>();
        match self.saved_place(i).filter(|r| !(login(i) && self.cfg.extra.place_free && place::covered(*r, &others()))) {
            Some(r) => {
                self.settle(i, r);
                self.make_room(&[i]);
            }
            None => self.auto_place(i),
        }
    }
    /// Thumbnails without a saved place make room for these new ones, which have one.
    fn make_room(&mut self, new: &[usize]) {
        let (named, login) = (self.cfg.extra.place_unsaved, self.cfg.extra.place_login);
        if !self.cfg.extra.place_free {
            return;
        }
        for i in 0..self.clients.len() {
            let c = &self.clients[i];
            let r = window_rect(c.thumb);
            let empty = c.name.is_empty();
            // a login screen on the place of its character goes only when it cannot be seen there
            let kept = empty && self.cfg.extra.keep_place && !c.was.is_empty();
            let in_the_way = |n: &usize| {
                let o = window_rect(self.clients[*n].thumb);
                *n != i && !self.never_shown(*n) && if kept { place::covered(r, &[o]) } else { place::overlap(&r, &o) }
            };
            let may_move = if empty { login } else { named && self.saved_place(i).is_none() };
            if may_move && new.iter().any(in_the_way) {
                self.auto_place(i);
            }
        }
    }
    /// Brings thumbnails back that are not completely on the screens. Returns how many.
    pub fn recover(&mut self) -> usize {
        self.tick(); // who has just logged in counts too
        let screens = place::monitors();
        let mut n = 0;
        for i in (0..self.clients.len()).filter(|i| !self.never_shown(*i)).collect::<Vec<_>>() {
            let r = window_rect(self.clients[i].thumb);
            if let Some((x, y)) = place::recover(r, &screens) {
                // not behind another one, which can have come from the same place outside
                let taken = self.other_rects(i);
                let (x, y) = if place::covered((x, y, r.2, r.3), &taken) { self.grid(r.2, r.3).free_anywhere(&taken, &place::monitors()) } else { None }.unwrap_or((x, y));
                let to = (x, y, r.2, r.3);
                self.place_thumb(i, to);
                let key = self.place_key(i).to_string();
                if !key.is_empty() {
                    self.settings.set_thumb_pos(&key, to);
                    self.changed();
                }
                n += 1;
            }
        }
        n
    }

    // --- groups ---

    /// The client the next switch starts from. A switch still on its way counts as done, so fast presses move on.
    /// No window is in front for a moment while a late client opens, and some other one while the client is minimized once more.
    fn current(&self) -> HWND {
        let fg = front();
        self.switch.as_ref().filter(|s| s.late.contains(&fg) || fg.is_null() || !s.arrived && s.from == fg || self.clients.iter().any(|c| c.eve == s.to && c.is_minimizing())).map_or(fg, |s| s.to)
    }
    fn in_groups(&self, h: HWND) -> bool {
        self.clients.iter().find(|c| c.eve == h).is_none_or(|c| !c.excluded && !(c.quick.is_some() && self.cfg.extra.quick_skipped))
    }
    /// A held group hotkey switches only so often.
    fn too_fast(&mut self) -> bool {
        let fast = self.held && self.last_cycle.is_some_and(|t| t.elapsed() < Duration::from_millis(self.cfg.extra.cycle_delay as u64));
        if !fast {
            self.last_cycle = Some(Instant::now());
        }
        fast
    }
    /// The last place in a group.
    fn last_place(&self, id: &str) -> Option<usize> {
        self.positions.get(id).map(|p| p.0)
    }
    /// The next target of a group. `at`: place of the active client, `last`: the place before.
    fn cycle(&mut self, id: &str, at: Option<usize>, last: Option<usize>, targets: &[Option<HWND>], step: i32) -> Option<HWND> {
        if self.too_fast() {
            return None;
        }
        let at = match self.after_quick.take() {
            _ if self.cfg.extra.keep_positions => last,
            Some(h) if h.is_null() => None,
            Some(_) => at.or(last),
            None => at,
        };
        // the client that is in front already would be a press for nothing
        let here = Some(front()).filter(|h| *h == self.current());
        let i = next_in_group(targets.len(), at, step, |i| targets[i].is_some_and(alive) && targets[i] != here)?;
        self.positions.insert(id.to_string(), (i, targets[i]?));
        targets[i]
    }
    /// Clients of the Quick Group in their order.
    fn quick_group(&self) -> Vec<HWND> {
        let mut list: Vec<&Client> = self.clients.iter().filter(|c| c.quick.is_some()).collect();
        if self.cfg.extra.quick_by_name {
            // on the login screen it keeps its turn
            let name = |c: &&Client| if c.name.is_empty() { c.was.clone() } else { c.name.clone() };
            list.sort_by_key(|c| (name(c), c.quick));
        } else {
            list.sort_by_key(|c| c.quick);
        }
        list.iter().map(|c| c.eve).collect()
    }
    fn group_changed(&mut self, i: usize) {
        QUICK.store(self.clients.iter().any(|c| c.quick.is_some()), Relaxed);
        self.shape_border(i);
    }

    // --- mouse actions ---

    fn gesture(&mut self, thumb: HWND, keys: u32, at: (i32, i32)) {
        self.lost_drag();
        if let Some(z) = &mut self.zoom {
            z.large = None;
        }
        let Some(i) = self.index(thumb) else { return };
        let action = self.cfg.extra.gestures.get(&(keys & 15)).copied();
        if !matches!(action, Some(Gesture::Move { .. } | Gesture::Resize { .. }))
            && let Some(d) = &self.drag
        {
            // the right button came first and began to move it: a click counts when it has not gone far
            if action.is_none() || (at.0 - d.from.0).abs() > 4 || (at.1 - d.from.1).abs() > 4 {
                return;
            }
            let back = d.rects.clone();
            self.stop_drag();
            for (t, r) in back {
                if let Some(i) = self.index(t) {
                    self.place_thumb(i, r);
                }
            }
        }
        let eve = self.clients[i].eve;
        let (all, resizing) = match action {
            Some(Gesture::Move { all }) => (all, false),
            Some(Gesture::Resize { all }) => (all, true),
            Some(Gesture::Activate) => return self.activate(eve, false),
            Some(Gesture::Minimize) => return self.put_down(i),
            Some(Gesture::Close) => return close(eve),
            Some(Gesture::Hide) => {
                self.clients[i].hidden = true;
                return self.show(i);
            }
            Some(Gesture::Exclude) => {
                let c = &mut self.clients[i];
                (c.excluded, c.quick) = (!c.excluded, None);
                return self.group_changed(i);
            }
            Some(Gesture::Quick) => {
                self.quick_count += 1;
                let c = &mut self.clients[i];
                c.quick = if c.quick.is_some() { None } else { Some(self.quick_count) };
                c.excluded &= c.quick.is_none();
                return self.group_changed(i);
            }
            None => return,
        };
        if let Some(d) = self.drag.take_if(|d| d.moved && self.cfg.extra.auto_save) {
            self.save_moved(&d);
        }
        if !self.cfg.extra.locked {
            self.drag = Some(Drag { thumb, all, from: at, rects: self.rects(), resizing, moved: false, buttons: keys & (LEFT | RIGHT) });
            // SAFETY: our own window
            unsafe { SetCapture(thumb) };
        }
    }
    /// A thumbnail that is hidden or closed while it is held gets no release.
    fn lost_drag(&mut self) {
        // SAFETY: state query
        let lost = self.drag.take_if(|d| unsafe { GetCapture() } != d.thumb);
        if let Some(d) = lost.filter(|d| d.moved && self.cfg.extra.auto_save) {
            self.save_moved(&d);
        }
    }
    /// The mouse moved or a button was released.
    fn gesture_to(&mut self, released: bool, keys: u32, at: (i32, i32)) {
        self.lost_drag();
        let Some(d) = &self.drag else { return };
        let (thumb, all, moving) = (d.thumb, d.all, keys & (LEFT | RIGHT) == d.buttons);
        // a busy program can get the release without the last movement
        if moving || released {
            self.move_drag(all, at);
        }
        if moving {
            return;
        }
        let next = self.cfg.extra.gestures.get(&(keys & 15));
        if keys & (LEFT | RIGHT) != 0 && matches!(next, Some(Gesture::Move { .. } | Gesture::Resize { .. })) {
            self.gesture(thumb, keys, at);
        } else {
            self.end_drag();
        }
    }

    // --- alerts ---

    /// The alert to show on a thumbnail right now.
    fn alert_on(&self, c: &Client) -> Option<usize> {
        let x = &self.cfg.extra;
        c.alert.as_ref().filter(|a| a.visible && !(x.hide_focused_alert && c.eve == self.active && !self.away)).map(|a| a.event)
    }
    /// The log reader found new alerts.
    pub fn new_alerts(&mut self) {
        let mut done: Vec<(usize, usize)> = vec![];
        let mut aloud = vec![];
        let fg = front();
        let now = Instant::now();
        let running = self.clients.iter().any(|c| c.alert.is_some());
        for (name, event, time) in std::mem::take(&mut *lock(&ALERTS)) {
            // a character can have two windows, for example a disconnected one
            let mine: Vec<usize> = (0..self.clients.len()).filter(|i| self.clients[*i].name == name && !self.clients[*i].is_program()).collect();
            let Some(first) = mine.first().copied() else { continue };
            if self.cfg.extra.keep_alerts {
                self.past.retain(|p| !(p.name == name && p.event == event && now - p.at < Duration::from_secs(60)));
                let day = time.rem_euclid(86_400);
                let time = format!("{:02}:{:02}:{:02}", day / 3600, day / 60 % 60, day % 60);
                self.past.push_front(Past { at: now, time, name: name.clone(), event });
                self.past.truncate(30);
            }
            let x: &Extra = &self.cfg.extra;
            let focused = mine.iter().any(|i| self.clients[*i].eve == fg);
            let (hide, mute) = (focused && (x.hide_focused_alert || x.hide_active), focused && x.mute_focused);
            if hide && mute {
                continue;
            }
            let after = |ms: u32| now + Duration::from_millis(ms as u64);
            // each kind has its own sound, also when several come at once
            if !mute && !done.contains(&(first, event)) {
                sound::play_alert(x, event);
                aloud.push((first, event));
            }
            done.push((first, event));
            if !x.latest_alert && self.clients[first].alert.as_ref().is_some_and(|a| a.visible) {
                continue;
            }
            for i in mine {
                // the flashing goes on; a new kind is seen at once
                let flash = self.clients[i].alert.as_ref().filter(|a| a.visible).map(|a| (a.on || a.event != event, a.next));
                let (on, next) = flash.unwrap_or_else(|| (true, after(x.flash.unwrap_or(0))));
                self.clients[i].alert = Some(Shown { event, until: after(x.alert_time), visible: !hide, on, next });
                done.push((i, event));
            }
        }
        if self.cfg.extra.speak.is_some() {
            for (i, event) in aloud {
                let name = if self.cfg.extra.speak_name { self.label(i) } else { String::new() };
                sound::speak(&self.cfg.extra, event, &name);
            }
        }
        done.sort_unstable();
        done.dedup_by_key(|d| d.0);
        for (i, _) in done {
            self.set_text(i);
            self.shape_border(i);
        }
        if !running {
            self.timer(TIMER_ALERT, 50);
        }
    }
    /// Flashes the borders and ends the alerts.
    pub fn alert_tick(&mut self) {
        let now = Instant::now();
        let mut left = false;
        for i in 0..self.clients.len() {
            let Some(a) = &mut self.clients[i].alert else { continue };
            if now >= a.until {
                self.clients[i].alert = None;
            } else {
                left = true;
                if let Some(ms) = self.cfg.extra.flash.filter(|_| now >= a.next) {
                    a.on = !a.on;
                    a.next = now + Duration::from_millis(ms as u64);
                }
            }
            self.set_text(i);
            self.shape_border(i);
        }
        if !left {
            // SAFETY: timer on our own window
            unsafe { KillTimer(self.main, TIMER_ALERT) };
        }
    }

    // --- applying settings ---

    /// Settings from the settings window. Thumbnails stay where they are, unless their place was changed there.
    /// `sizes`: the ones with a saved place get their saved size.
    pub fn apply(&mut self, s: Settings, renamed: &[(String, String)], sizes: bool) {
        let (mut rects, next) = (self.places(), self.next_spot);
        let mut old = std::mem::replace(&mut self.settings, s);
        let replaced = old.replaced(renamed);
        for (from, to) in renamed {
            old.rename_profile(from, to);
        }
        let other = |path: &[&str]| old.get(path) != self.settings.get(path);
        let (same, start) = (!replaced && old.profile() == self.settings.profile(), other(&["g", "ThumbnailStartLocation"]));
        if replaced || other(&["p", "Thumbnails Visuals", "AnonymousNames"]) {
            self.aliases.clear();
        }
        // turned off, as in the tray menu: also the ones that were hidden with the mouse
        let hide = ["p", "Thumbnails Behavior", "HideThumbnails"];
        let all_back = other(&hide) && !crate::settings::on(self.settings.get(&hide));
        self.changed();
        self.restart(!all_back && same, same);
        if same {
            // a new start position is for the ones without a place of their own
            let place = |s: &Settings, c: &Client| s.thumb_pos(c.key()).map(|r| if sizes { (r.0, r.1, 0, 0) } else { r });
            rects.retain(|r| self.clients.iter().enumerate().any(|(i, c)| c.eve == r.0 && place(&old, c) == place(&self.settings, c) && !(start && self.saved_place(i).is_none())));
            for (eve, r) in rects.iter_mut().filter(|_| sizes) {
                if let Some(saved) = self.clients.iter().position(|c| c.eve == *eve).and_then(|i| self.saved_place(i)) {
                    (r.2, r.3) = (saved.2, saved.3);
                }
            }
            self.put_back(&rects, next.filter(|_| !start));
        }
        // turned on for this profile: saves the places at once, as in the tray menu
        old.set(&["g", "LastUsedProfile"], self.settings.profile().into());
        let path = ["p", "Thumbnails Behavior", "AutoSaveThumbnailPositions"];
        if self.cfg.extra.auto_save && old.get(&path) != self.settings.get(&path) {
            self.save_thumb_positions();
        }
    }
    /// Thumbnails go back to where they were before a restart. After that the new ones get places that are free.
    fn put_back(&mut self, rects: &[(HWND, Rect4)], next: Option<(i32, i32)>) {
        self.next_spot = next.filter(|_| !rects.is_empty());
        let mut new = vec![];
        for i in 0..self.clients.len() {
            match rects.iter().find(|r| r.0 == self.clients[i].eve) {
                Some(r) => self.place_thumb(i, r.1),
                None if !self.never_shown(i) => new.push(i),
                None => {}
            }
        }
        let (free, saved): (Vec<_>, Vec<_>) = new.into_iter().partition(|i| self.saved_place(*i).is_none());
        for i in saved {
            self.go_home(i);
        }
        for i in free {
            self.auto_place(i);
        }
    }
    /// Where the thumbnails are; the ones that are never shown have no place of their own.
    fn places(&self) -> Vec<(HWND, Rect4)> {
        self.clients.iter().enumerate().filter(|(i, _)| !self.never_shown(*i)).map(|(_, c)| (c.eve, window_rect(c.thumb))).collect()
    }
    pub fn extra(&self) -> &Extra {
        &self.cfg.extra
    }
    /// Turns a setting on or off that can also be changed in the tray menu or with a hotkey.
    pub fn toggle(&mut self, section: &str, key: &str) {
        let path = ["p", section, key];
        let on = !crate::settings::on(self.settings.get(&path));
        self.settings.set(&path, (on as i32).into());
        self.changed();
        match key {
            "HideThumbnails" => {
                for i in 0..self.clients.len() {
                    self.clients[i].hidden &= on;
                    self.refresh(i);
                }
            }
            "ClickThroughActive" => {
                for c in &self.clients {
                    // SAFETY: our own window
                    unsafe {
                        let ex = GetWindowLongPtrW(c.thumb, GWL_EXSTYLE) & !(WS_EX_TRANSPARENT as isize);
                        SetWindowLongPtrW(c.thumb, GWL_EXSTYLE, ex | if on { WS_EX_TRANSPARENT as isize } else { 0 });
                    }
                }
            }
            "AnonymizeThumbnails" => (0..self.clients.len()).for_each(|i| self.set_text(i)),
            "AutoSaveThumbnailPositions" if on => self.save_thumb_positions(),
            "ShowThumbnailsAlwaysOnTop" => {
                let (rects, next) = (self.places(), self.next_spot);
                self.restart(true, true);
                self.put_back(&rects, next);
            }
            _ => {}
        }
    }
}

/// The live picture fills its window. Returns the size of the client, which is empty while it is minimized.
fn fit_picture(dwm: isize, eve: HWND, w: i32, h: i32) -> (i32, i32) {
    let mut source = RECT::default();
    // SAFETY: valid pointers; without a size of the client DWM uses the whole window
    unsafe {
        GetClientRect(eve, &mut source);
        let sized = if source.right > 0 && source.bottom > 0 { DWM_TNP_RECTSOURCE } else { 0 };
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY | sized,
            rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
            rcSource: source,
            opacity: 255,
            fVisible: 1,
            fSourceClientAreaOnly: 1,
        };
        if dwm != 0 {
            DwmUpdateThumbnailProperties(dwm, &p);
        }
    }
    (source.right, source.bottom)
}
/// Asks a window to close, like its X button.
fn close(h: HWND) {
    // SAFETY: a posted message, which fails when the window is gone
    unsafe { PostMessageW(h, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
}
/// Thumbnail, text and border window. Nothing is visible yet.
fn new_windows(cfg: &Cfg, main: HWND, name: &str, rect: Rect4) -> [HWND; 3] {
    let through = if cfg.extra.click_through { WS_EX_TRANSPARENT } else { 0 };
    let top = if cfg.topmost { WS_EX_TOPMOST } else { 0 };
    // SAFETY: windows of this thread; handles are checked by Windows
    unsafe {
        let new = |class, ex, owner, text: &str| CreateWindowExW(ex | WS_EX_NOACTIVATE, class, wide(text).as_ptr(), WS_POPUP, rect.0, rect.1, rect.2, rect.3, owner, null_mut(), null_mut(), null());
        let thumb = new(windows_sys::w!("LpsThumb"), WS_EX_LAYERED | WS_EX_TOOLWINDOW | top | through, main, name);
        SetWindowLongPtrW(thumb, GWLP_USERDATA, cfg.background as isize);
        SetLayeredWindowAttributes(thumb, 0, cfg.opacity, LWA_ALPHA);
        let overlay = new(windows_sys::w!("LpsText"), WS_EX_LAYERED | WS_EX_TRANSPARENT | top, thumb, "");
        SetLayeredWindowAttributes(overlay, overlay::KEY, 0, LWA_COLORKEY);
        // only a layered window lets clicks through to another program
        let border = new(windows_sys::w!("LpsBorder"), WS_EX_LAYERED | WS_EX_TRANSPARENT | top, thumb, "");
        SetLayeredWindowAttributes(border, 0, 255, LWA_ALPHA);
        SetWindowRgn(border, CreateRectRgn(0, 0, 0, 0), 0);
        if cfg.extra.no_capture {
            for w in [thumb, overlay, border] {
                SetWindowDisplayAffinity(w, WDA_EXCLUDEFROMCAPTURE);
            }
        }
        [thumb, overlay, border]
    }
}
/// The outer and the inner border of a client that has a border and an alert.
fn both_borders(frame: Option<(COLORREF, i32)>, alert: Option<(COLORREF, i32)>, layout: i32) -> Option<Border> {
    match (frame, alert) {
        (Some(f), Some(a)) if layout == 1 => Some([f, a]),
        (Some(f), Some(a)) if layout == 2 => Some([a, f]),
        (_, Some(a)) => Some([a, (a.0, 0)]),
        (f, None) => f.map(|f| [f, (f.0, 0)]),
    }
}
/// Cuts everything but the border out of the border window.
fn shape(border: HWND, frame: Option<Border>, w: i32, h: i32) {
    // SAFETY: our own window; Windows takes over the region
    unsafe {
        let shape = CreateRectRgn(0, 0, if frame.is_some() { w } else { 0 }, h);
        if let Some([outer, inner]) = frame {
            let t = outer.1 + inner.1;
            let colors = pack(outer, inner.0);
            let inner = CreateRectRgn(t, t, w - t, h - t);
            if w > 2 * t && h > 2 * t {
                CombineRgn(shape, shape, inner, RGN_DIFF);
            }
            DeleteObject(inner);
            SetWindowLongPtrW(border, GWLP_USERDATA, colors);
        }
        SetWindowRgn(border, shape, 1);
        InvalidateRect(border, null(), 1);
    }
}
/// On a strip next to the last figure, if there is room, otherwise in a line of its own.
fn add_load(figures: &mut Vec<(String, String)>, load: String, strip: bool) {
    match figures.last_mut().filter(|f| strip && f.1.is_empty()) {
        Some(last) => last.1 = load,
        None => figures.push((String::new(), load)),
    }
}
/// The test thumbnail of the settings window: the active client with these settings, next to that window.
/// Returns the window to destroy.
pub fn sample(s: &Settings, beside: HWND) -> HWND {
    let cfg = Cfg::new(s);
    let x = &cfg.extra;
    let (w, h) = (cfg.start.2, cfg.start.3);
    // SAFETY: state query
    let (l, t, width, height) = if unsafe { IsIconic(beside) } != 0 { client_place(beside).0 } else { window_rect(beside) };
    let screen = place::monitor_at(l + width / 2, t + height / 2);
    let left = if l + width + 10 + w <= screen.2 { l + width + 10 } else if l - 10 - w >= screen.0 { l - 10 - w } else { screen.2 - w };
    let [thumb, overlay, border] = new_windows(&cfg, beside, "Test thumbnail", (left, t.max(screen.1), w, h));
    let alert = (0..EVENTS.len()).find(|i| x.logs.games && x.logs.on[*i]);
    let on = |v: &[&str; 3]| crate::settings::on(s.get(v));
    let mut colors = SystemColors::default();
    colors.update(["Jita"].into_iter());
    let dps = match (on(&["p", "DPS Monitoring", "incomingDPSEnabled"]), on(&["p", "DPS Monitoring", "outgoingDPSEnabled"])) {
        _ if !x.logs.games => "",
        (true, true) => "DPS: In: 120 | Out: 850",
        (true, false) => "DPS: In: 120",
        (false, true) => "DPS: Out: 850",
        _ => "",
    };
    let logs = &x.logs;
    let mut figures: Vec<_> = [(logs.figures.bounty, "42.5M ISK/h", "18.3M"), (logs.figures.mining, "1240 units/h", "3 % lost"), (logs.figures.session, "2 h 05 min", "")]
        .into_iter()
        .filter(|f| logs.games && f.0)
        .map(|f| (f.1.into(), f.2.into()))
        .collect();
    let load: Vec<&str> = [(x.cpu, "CPU 4 %"), (x.memory, "2.1 GB")].into_iter().filter(|l| l.0).map(|l| l.1).collect();
    if !load.is_empty() {
        add_load(&mut figures, load.join("   "), x.strip);
    }
    overlay::set(overlay, Text {
        name: "Character Name".into(),
        system: if x.logs.systems { "Jita".into() } else { String::new() },
        figures,
        strip: x.strip.then_some(cfg.highlight_width),
        dps: dps.into(),
        event: alert.filter(|_| x.alert_text).map_or("", |e| EVENTS[e].1).into(),
        system_color: if x.system_colors { colors.get("Jita") } else { None },
        fit: x.fit_text,
        font: cfg.text_font.clone(),
        size: cfg.text_size,
        color: cfg.text_color,
        margin: cfg.text_margin,
        ..Text::default()
    });
    let active = cfg.highlight.then_some((cfg.highlight_color, cfg.highlight_width));
    let flash = alert.filter(|_| x.flash.is_some()).map(|e| (x.alerts[e].color, cfg.highlight_width));
    shape(border, both_borders(active, flash, x.alert_layout), w, h);
    show(thumb, true);
    show(overlay, cfg.show_text);
    show(border, true);
    thumb
}
/// Colour and width of the outer border and the colour of the inner one, for `border_proc`.
fn pack(outer: (COLORREF, i32), inner: COLORREF) -> isize {
    outer.0 as isize | (inner as isize) << 24 | (outer.1.min(0x7FFF) as isize) << 48
}
fn destroy(c: &Client) {
    // SAFETY: our own windows; the owned ones go together with the thumbnail
    unsafe {
        if c.dwm != 0 {
            DwmUnregisterThumbnail(c.dwm);
        }
        DestroyWindow(c.thumb);
    }
}
/// Where a client is and whether it is maximized, in the coordinates `restore_client` needs, which leave out
/// a taskbar at the top or left.
fn client_place(eve: HWND) -> (Rect4, bool) {
    // SAFETY: p is valid for writing
    unsafe {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..std::mem::zeroed() };
        let now = window_rect(eve);
        let (small, big) = (IsIconic(eve) != 0, IsZoomed(eve) != 0);
        if GetWindowPlacement(eve, &mut p) == 0 {
            return (now, big);
        }
        let n = p.rcNormalPosition;
        let normal = (n.left, n.top, n.right - n.left, n.bottom - n.top);
        // a window snapped to a screen edge has another size than its normal position
        let snapped = !small && !big && (now.2, now.3) != (normal.2, normal.3);
        // and a maximized one can have it on another monitor
        let moved = big && MonitorFromWindow(eve, MONITOR_DEFAULTTONEAREST) != MonitorFromRect(&n, MONITOR_DEFAULTTONEAREST);
        let (x, y) = place::bars(eve);
        (if snapped || moved { (now.0 - x, now.1 - y, now.2, now.3) } else { normal }, if small { p.flags & WPF_RESTORETOMAXIMIZED != 0 } else { big })
    }
}
/// Which line of the list of programs has which window. As many lines as possible get one of their own. A line keeps
/// the one it has (`old`); otherwise it gets the one with exactly its title or the top one. Lines without a window
/// of their own come last and share one.
fn own_windows(mut lines: Vec<&Program>, old: &[(Program, isize)], windows: &[(HWND, String, String)]) -> Vec<(Program, isize)> {
    let old: Vec<_> = old.iter().filter(|o| lines.contains(&&o.0)).collect();
    let fits = |p: &Program, w: usize| windows[w].1 == p.0.to_lowercase() && windows[w].2.to_lowercase().contains(&p.1.to_lowercase());
    let had = |p: &Program| old.iter().position(|o| o.0 == *p && (0..windows.len()).any(|w| windows[w].0 as isize == o.1 && fits(p, w)));
    lines.sort_by_cached_key(|p| (p.1.is_empty(), had(p).unwrap_or(usize::MAX), Reverse(p.1.len()), *p));
    lines.dedup();
    // for each line its windows, for each window its line
    let choice: Vec<Vec<usize>> = lines.iter().map(|p| (0..windows.len()).filter(|w| fits(p, *w)).collect()).collect();
    let mut owner: Vec<Option<usize>> = vec![None; windows.len()];
    let best = |line: usize, w: usize, taken: bool| {
        let had = |own: bool| old.iter().any(|o| o.1 == windows[w].0 as isize && (o.0 == *lines[line]) == own);
        (if had(true) && !taken { 0 } else if windows[w].2 == lines[line].1 { 1 } else { 2 }, taken || had(false))
    };
    // a window that is taken is given away when its line can have another one
    fn give(line: usize, choice: &[Vec<usize>], best: &dyn Fn(usize, usize, bool) -> (i32, bool), owner: &mut [Option<usize>], seen: &mut [bool]) -> bool {
        while let Some(w) = choice[line].iter().copied().filter(|w| !seen[*w]).min_by_key(|w| best(line, *w, owner[*w].is_some())) {
            seen[w] = true;
            if owner[w].is_none_or(|o| give(o, choice, best, owner, seen)) {
                owner[w] = Some(line);
                return true;
            }
        }
        false
    }
    let shared: Vec<usize> = (0..lines.len()).filter(|l| !give(*l, &choice, &best, &mut owner, &mut vec![false; windows.len()])).collect();
    let own = (0..lines.len()).filter_map(|l| Some((l, owner.iter().position(|o| *o == Some(l))?)));
    let shared = shared.into_iter().filter_map(|l| Some((l, choice[l].iter().copied().min_by_key(|w| best(l, *w, false))?)));
    own.chain(shared).map(|(l, w)| (lines[l].clone(), windows[w].0 as isize)).collect()
}
/// A client that was closed stays in the list for a moment.
fn alive(h: HWND) -> bool {
    // SAFETY: state query
    unsafe { IsWindow(h) != 0 }
}
/// Brings a minimized client back, maximized when it was. A client that is slow to answer is told only once:
/// the second SW_RESTORE would take it off the screen edge it is snapped to.
fn restore(clients: &mut [Client], eve: HWND, maximize: bool) {
    let Some(c) = clients.iter_mut().find(|c| c.eve == eve && c.restoring.is_none_or(|t| t.elapsed() >= Duration::from_secs(10))) else { return };
    (c.restoring, c.minimizing) = (Some(Instant::now()), None);
    // SAFETY: p is initialized; the restore is asynchronous
    unsafe {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..std::mem::zeroed() };
        let was = GetWindowPlacement(eve, &mut p) != 0 && p.flags & WPF_RESTORETOMAXIMIZED != 0;
        ShowWindowAsync(eve, if maximize || was { SW_SHOWMAXIMIZED } else { SW_RESTORE });
    }
}
fn press_own_key() {
    // SAFETY: plain call; the key is registered as this program's hotkey, so no other program gets it
    unsafe {
        keybd_event(OWN_KEY, 0, 0, OWN_INPUT);
        keybd_event(OWN_KEY, 0, KEYEVENTF_KEYUP, OWN_INPUT);
    }
}
/// False = another version of the program has it.
pub fn own_key_is_free() -> bool {
    // SAFETY: a key of this thread, given back at once
    unsafe { RegisterHotKey(null_mut(), 0, 0, OWN_KEY as u32) != 0 && UnregisterHotKey(null_mut(), 0) != 0 }
}
/// The own key with every combination of held modifiers. False = another program has it.
pub fn register_own_key(main: HWND) -> bool {
    let mut ok = false;
    for mods in 0..16 {
        // SAFETY: our own window
        let done = unsafe { RegisterHotKey(main, mods, mods as u32, OWN_KEY as u32) } != 0;
        ok |= mods == 0 && done;
    }
    ok
}
pub fn toggle_suspend() {
    let on = !SUSPENDED.fetch_xor(true, Relaxed);
    tray::suspended(on);
}
/// Nearest position where a corner meets a corner of another thumbnail.
pub fn snap(r: Rect4, others: &[Rect4], range: i32) -> Option<Rect4> {
    let corners = |r: &Rect4| [(r.0, r.1), (r.0 + r.2, r.1), (r.0, r.1 + r.3), (r.0 + r.2, r.1 + r.3)];
    let mut best = None;
    for other in others {
        for a in corners(&r) {
            for b in corners(other) {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let dist = (dx as i64).pow(2) + (dy as i64).pow(2);
                if dist <= (range as i64).pow(2) && best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, (r.0 + dx, r.1 + dy, r.2, r.3)));
                }
            }
        }
    }
    best.map(|(_, r)| r)
}

/// When the program of a window was started.
fn start_time(h: HWND) -> u64 {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: the process handle is closed, all structures are valid for writing
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_of(h));
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [start, end, kernel, user] = &mut t;
        GetProcessTimes(p, start, end, kernel, user);
        CloseHandle(p);
        (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64
    }
}
/// Fills the window with the colour kept in its user data.
unsafe fn fill(h: HWND, dc: HDC) -> isize {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let brush = CreateSolidBrush(GetWindowLongPtrW(h, GWLP_USERDATA) as u32);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
    1
}
unsafe extern "system" fn thumb_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let keys = w as u32;
    match m {
        WM_ERASEBKGND => return unsafe { fill(h, w as HDC) },
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
        WM_CLOSE => return 0,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => _ = with(|a| a.gesture(h, keys, mouse_of(h, l))),
        WM_MOUSEMOVE if keys & (LEFT | RIGHT) == 0 => _ = with(|a| {
            a.gesture_to(false, keys, mouse_of(h, l));
            a.hover(h);
        }),
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP => _ = with(|a| a.gesture_to(m != WM_MOUSEMOVE, keys, mouse_of(h, l))),
        // the mouse can already be on the next one
        WM_MOUSELEAVE => _ = with(|a| a.zoom.take_if(|z| z.thumb == h)),
        WM_CAPTURECHANGED => _ = with(|a| a.lost_drag()),
        WM_DESTROY => {}
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}
unsafe extern "system" fn overlay_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            unsafe { overlay::paint(h) };
            0
        }
        WM_DESTROY => {
            overlay::remove(h);
            0
        }
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}
unsafe extern "system" fn border_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => unsafe {
            let colors = GetWindowLongPtrW(h, GWLP_USERDATA);
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            for color in [colors & 0xFF_FFFF, colors >> 24 & 0xFF_FFFF] {
                let brush = CreateSolidBrush(color as u32);
                FillRect(w as HDC, &r, brush);
                DeleteObject(brush);
                InflateRect(&mut r, -((colors >> 48) as i32), -((colors >> 48) as i32));
            }
            1
        },
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::{Program, own_windows, snap};

    /// The number of the window for each line, as in the list of the settings.
    fn windows_of(lines: &[&str], old: &mut Vec<(Program, isize)>, open: &[(isize, &str)]) -> Vec<isize> {
        let lines: Vec<Program> = lines.iter().map(|t| ("A.exe".to_string(), t.to_string())).collect();
        let open: Vec<_> = open.iter().map(|w| (w.0 as _, "a.exe".to_string(), w.1.to_string())).collect();
        *old = own_windows(lines.iter().collect(), old, &open);
        lines.iter().map(|p| old.iter().find(|o| o.0 == *p).map_or(0, |o| o.1)).collect()
    }
    #[test]
    fn windows_of_programs() {
        let (dotlan, mail, notes, old_notes) = ((1, "Dotlan - Browser"), (2, "Mail - Browser"), (3, "Notes"), (4, "Notes old"));
        // the more general text is the longer one: it moves on, but does not take the window of the other line
        let (lines, old) = (["Dotlan", "Browser"], &mut vec![]);
        assert_eq!(windows_of(&lines, old, &[dotlan, mail]), [1, 2]);
        assert_eq!(windows_of(&lines, old, &[dotlan]), [1, 1]);
        assert_eq!(windows_of(&lines, old, &[dotlan]), [1, 1]);
        assert_eq!(windows_of(&lines, old, &[(5, "Mail - Browser"), dotlan]), [1, 5]);
        // one text is the beginning of the other
        let (lines, old) = (["Notes", "Notes old"], &mut vec![]);
        assert_eq!(windows_of(&lines, old, &[old_notes]), [4, 4]);
        assert_eq!(windows_of(&lines, old, &[old_notes, notes]), [3, 4]);
        assert_eq!(windows_of(&lines, old, &[old_notes]), [4, 4]);
        assert_eq!(windows_of(&lines[..1], &mut vec![], &[old_notes, notes]), [3]);
        // a new line gets the window with exactly its title, and no window is left out
        let old = &mut vec![];
        assert_eq!(windows_of(&["Not"], old, &[notes, old_notes]), [3]);
        assert_eq!(windows_of(&["Not", "Notes"], old, &[notes, old_notes]), [4, 3]);
        assert_eq!(windows_of(&["Not", "Notes"], old, &[old_notes, notes]), [4, 3]);
        // a line without a title takes what is left, also when it had the window first
        let old = &mut vec![];
        assert_eq!(windows_of(&["", "Mail"], old, &[dotlan]), [1, 0]);
        assert_eq!(windows_of(&["", "Mail"], old, &[(1, "Mail")]), [1, 1]);
        assert_eq!(old[0].0.1, "Mail");
        assert_eq!(windows_of(&["", "Mail"], old, &[(1, "Mail"), notes]), [3, 1]);
        // a line that was changed has the window of the old one, and of two with the same title the free one is taken
        assert_eq!(windows_of(&["Browser"], &mut vec![(("A.exe".into(), "Mail".into()), 2)], &[mail, dotlan]), [2]);
        assert_eq!(windows_of(&["Not", "Notes"], &mut vec![(("A.exe".into(), "Not".into()), 3), (("A.exe".into(), "Notes".into()), 3)], &[notes, (6, "Notes")]), [3, 6]);
        // a window that comes to the front changes nothing
        assert_eq!(windows_of(&["", "Mail"], old, &[notes, (1, "Mail")]), [3, 1]);
    }

    #[test]
    fn snapping() {
        let other = [(100, 100, 50, 50)];
        assert_eq!(snap((155, 103, 50, 50), &other, 20), Some((150, 100, 50, 50)));
        assert_eq!(snap((200, 200, 50, 50), &other, 20), None);
        assert_eq!(snap((45, 95, 50, 50), &other, 20), Some((50, 100, 50, 50)));
        assert_eq!(snap((0, 0, 10, 10), &[], 20), None);
    }
}
