//! The program itself: one thumbnail per client, borders, switching and window positions.
//! Runs on the main thread. Window procedures reach it through `with`, which refuses nested calls.
use crate::hook::{self, OWN_INPUT};
use crate::hotkeys::{Action, Hotkey, Scope, next_in_group};
use crate::overlay::{self, Text};
use crate::settings::{Cfg, Rect4, Settings, clean_title};
use crate::shared::*;
use crate::win::*;
use crate::{diag, tray};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_RBUTTON};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_TICK: usize = 1;
pub const TIMER_HIDE: usize = 2;
pub const TIMER_ENSURE: usize = 3;
pub const TIMER_MINIMIZE: usize = 4;
pub const TIMER_SAVE: usize = 5;

const OWN_KEY: u8 = 0xE8;
/// A client window must be gone this long before its thumbnail goes too.
const GONE: Duration = Duration::from_millis(500);

struct Client {
    eve: HWND,
    title: String,
    name: String, // "" on the login screen
    thumb: HWND,
    overlay: HWND,
    border: HWND,
    dwm: isize,
    source: (i32, i32),
    /// Colour, width and window size the border was last shaped for.
    frame: Option<(COLORREF, i32, i32, i32)>,
    missing: Option<Instant>,
}
impl Client {
    fn windows(&self) -> [HWND; 3] {
        [self.thumb, self.overlay, self.border]
    }
}
struct Drag {
    thumb: HWND,
    all: bool,
    from: (i32, i32),
    rects: Vec<(HWND, Rect4)>, // client windows and their thumbnail rectangles at the start
    resizing: bool,
    moved: bool,
}
struct Switch {
    to: HWND,
    from: HWND,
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
    /// Characters seen since the last rebuild; their hotkeys are registered.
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
        self.stop_drag();
        for c in std::mem::take(&mut self.clients) {
            destroy(&c);
        }
        lock(&CLIENTS).clear();
        // messages of the settings before that are not shown yet
        let warned = std::mem::take(&mut self.warned);
        self.warnings.retain(|w| !warned.contains(w));
        self.names.clear();
        self.active = null_mut();
        self.hiding = false;
        self.switch = None;
        self.reload_cfg();
        for w in std::mem::take(&mut self.cfg.warnings) {
            self.warn(w);
        }
        self.update_hotkeys();
        self.tick();
    }
    /// Applies the settings that need no restart.
    pub fn reload_cfg(&mut self) {
        self.cfg = Cfg::new(&self.settings);
        GLOBAL_HOTKEYS.store(self.cfg.global_hotkeys, Relaxed);
    }
    pub fn changed(&mut self) {
        self.reload_cfg();
        self.timer(TIMER_SAVE, 200);
    }
    pub fn save(&mut self) {
        // SAFETY: timer on our own window
        if unsafe { KillTimer(self.main, TIMER_SAVE) } == 0 {
            return;
        }
        match self.settings.save() {
            Ok(()) => self.save_errors = 0,
            Err(e) => {
                // often another program only has the file open for a moment
                self.save_errors += 1;
                self.timer(TIMER_SAVE, 1000);
                diag::log(&format!("save failed: {e}"));
                if self.save_errors == 3 {
                    self.warnings.push(format!("The settings could not be saved: {e}\n\nMove the program to a folder you can write to."));
                    post(APP_WARN, 0, 0);
                }
            }
        }
    }
    /// Saves what is still waiting, before the settings in memory go away.
    pub fn save_now(&mut self) {
        for _ in 0..5 {
            self.save();
            if self.save_errors == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    /// Reads the settings file again, so a file copied or edited by hand counts.
    pub fn reload(&mut self) {
        self.save_now();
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
    fn update_hotkeys(&mut self) {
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
        add(&crate::settings::text(s.get(&["g", "Suspend_Hotkeys_Hotkey"])), "Suspend Hotkeys", Scope::Suspend, Action::Suspend);
        for g in s.keys(&["p", "Hotkey Groups"]) {
            let names: Vec<String> = s.list(&["p", "Hotkey Groups", &g, "Characters"]).iter().map(|n| clean_title(n).to_string()).collect();
            for (key, step) in [("ForwardsHotkey", 1), ("BackwardsHotkey", -1)] {
                let text = crate::settings::text(s.get(&["p", "Hotkey Groups", &g, key]));
                add(&text, &format!("group {g}"), Scope::Names(names.clone()), Action::Cycle { names: names.clone(), step });
            }
        }
        let keys = s.hotkeys();
        for name in &self.names {
            if let Some((_, text)) = keys.iter().find(|(n, _)| n == name) {
                add(text, name, Scope::Names(vec![name.clone()]), Action::Switch(name.clone()));
            }
        }
        *lock(&HOTKEYS) = Arc::new(list);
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
    /// Runs every 50 ms and whenever another window comes to the front.
    pub fn tick(&mut self) {
        let start = Instant::now();
        let found = self.find_clients();
        let mut changed = false;
        for eve in found.iter().copied() {
            let title = window_text(eve);
            match self.clients.iter_mut().position(|c| c.eve == eve) {
                None => {
                    self.create(eve, title);
                    changed = true;
                }
                Some(i) => {
                    self.clients[i].missing = None;
                    if self.clients[i].title != title {
                        self.rename(i, title);
                        changed = true;
                    }
                    self.fit_source(i);
                }
            }
        }
        let mut gone = false;
        self.clients.retain_mut(|c| {
            if found.contains(&c.eve) || c.missing.get_or_insert(start).elapsed() < GONE {
                return true;
            }
            destroy(c);
            gone = true;
            false
        });
        if changed || gone {
            *lock(&CLIENTS) = self.clients.iter().map(|c| (c.eve as isize, c.name.clone())).collect();
        }
        self.follow_foreground();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if ms > 15.0 {
            diag::log(&format!("SLOW tick {ms:.1} ms"));
        }
    }
    fn follow_foreground(&mut self) {
        // SAFETY: state queries
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return;
        }
        let in_game = self.clients.iter().any(|c| c.eve == fg) && unsafe { IsIconic(fg) } == 0;
        if in_game {
            if let Some(s) = self.switch.as_mut().filter(|s| s.to == fg && !s.arrived) {
                s.arrived = true;
                diag::log(&format!("switch {:.1} ms", s.started.elapsed().as_secs_f64() * 1000.0));
            }
            if fg != self.active {
                self.active = fg;
                if let Some(c) = self.clients.iter().find(|c| c.eve == fg).filter(|_| self.cfg.topmost) {
                    // SAFETY: our own window
                    unsafe { SetWindowPos(c.thumb, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                }
                self.update_borders();
            }
            if self.show_pending || self.hiding {
                (self.show_pending, self.hiding) = (false, false);
                for i in 0..self.clients.len() {
                    self.show(i);
                }
            }
        } else if !self.hiding && self.cfg.hide_on_lost_focus && !self.clients.is_empty() {
            self.hiding = true;
            self.timer(TIMER_HIDE, 500);
        }
    }
    /// 500 ms after the game lost the focus.
    pub fn hide_all(&mut self) {
        // SAFETY: timer on our own window, state queries
        let fg = unsafe {
            KillTimer(self.main, TIMER_HIDE);
            GetForegroundWindow()
        };
        if self.hiding && !fg.is_null() && !self.clients.iter().any(|c| c.eve == fg && unsafe { IsIconic(fg) } == 0) {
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
        let visible = !self.cfg.hidden.contains(&c.name);
        show(c.thumb, visible);
        show(c.overlay, visible && self.cfg.show_text);
        show(c.border, visible);
    }

    fn create(&mut self, eve: HWND, title: String) {
        let name = clean_title(&title).to_string();
        let rect = self.settings.thumb_pos(&name).filter(|_| !name.is_empty()).unwrap_or(self.cfg.start);
        let top = if self.cfg.topmost { WS_EX_TOPMOST } else { 0 };
        let new = |class, ex, owner, text: &str| unsafe {
            CreateWindowExW(ex | WS_EX_NOACTIVATE, class, wide(text).as_ptr(), WS_POPUP, rect.0, rect.1, rect.2, rect.3, owner, null_mut(), null_mut(), null())
        };
        // SAFETY: windows of this thread; handles are checked by Windows
        let client = unsafe {
            let thumb = new(windows_sys::w!("LpsThumb"), WS_EX_LAYERED | WS_EX_TOOLWINDOW | top, self.main, &name);
            SetWindowLongPtrW(thumb, GWLP_USERDATA, self.cfg.background as isize);
            SetLayeredWindowAttributes(thumb, 0, self.cfg.opacity, LWA_ALPHA);
            let overlay = new(windows_sys::w!("LpsText"), WS_EX_LAYERED | WS_EX_TRANSPARENT | top, thumb, "");
            SetLayeredWindowAttributes(overlay, overlay::KEY, 0, LWA_COLORKEY);
            let border = new(windows_sys::w!("LpsBorder"), WS_EX_TRANSPARENT | top, thumb, "");
            SetWindowRgn(border, CreateRectRgn(0, 0, 0, 0), 0);
            let mut dwm = 0;
            if DwmRegisterThumbnail(thumb, eve, &mut dwm) != 0 {
                dwm = 0;
            }
            Client { eve, title, name: name.clone(), thumb, overlay, border, dwm, source: (0, 0), frame: None, missing: None }
        };
        diag::log(&format!("new client, {} now", self.clients.len() + 1));
        self.clients.push(client);
        let i = self.clients.len() - 1;
        self.set_text(i);
        self.fit_thumb(i);
        self.restore_client(i);
        self.shape_border(i);
        // the login screen has no character to switch to by hotkey, so it always shows
        if !self.cfg.hide_on_lost_focus || name.is_empty() {
            self.show(i);
        }
        if self.hiding {
            self.timer(TIMER_HIDE, 500);
        }
        self.show_pending = true;
        self.add_name(name);
    }
    fn rename(&mut self, i: usize, title: String) {
        let name = clean_title(&title).to_string();
        let c = &mut self.clients[i];
        c.title = title;
        if c.name == name {
            return;
        }
        c.name = name.clone();
        // SAFETY: our own window
        unsafe { SetWindowTextW(c.thumb, wide(&name).as_ptr()) };
        let rect = if name.is_empty() { Some(self.cfg.start) } else { self.settings.thumb_pos(&name) };
        if let Some(r) = rect {
            self.place_thumb(i, r);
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
    fn set_text(&self, i: usize) {
        let c = &self.clients[i];
        let (system, dps) = lock(&TEXTS).get(&c.name).cloned().unwrap_or_default();
        let text = Text {
            name: c.name.clone(),
            system,
            dps,
            font: self.cfg.text_font.clone(),
            size: self.cfg.text_size,
            color: self.cfg.custom(&c.name).text.unwrap_or(self.cfg.text_color),
            margin: self.cfg.text_margin,
        };
        overlay::set(c.overlay, text);
    }
    /// The log reader has new systems or DPS values.
    pub fn texts_changed(&mut self) {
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
        let mut source = RECT::default();
        // SAFETY: valid pointers; a minimized client has an empty client area, then DWM uses the whole window
        unsafe {
            GetClientRect(c.eve, &mut source);
            c.source = (source.right, source.bottom);
            let sized = if source.right > 0 && source.bottom > 0 { DWM_TNP_RECTSOURCE } else { 0 };
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY | sized,
                rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
                rcSource: source,
                opacity: 255,
                fVisible: 1,
                fSourceClientAreaOnly: 1,
            };
            if c.dwm != 0 {
                DwmUpdateThumbnailProperties(c.dwm, &p);
            }
        }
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
        let c = &mut self.clients[i];
        let custom = cfg.custom(&c.name);
        let frame = if c.eve == self.active && cfg.highlight {
            Some((custom.border.unwrap_or(cfg.highlight_color), cfg.highlight_width))
        } else if cfg.all_borders {
            Some((custom.inactive.unwrap_or(cfg.inactive_color), cfg.inactive_width))
        } else {
            None
        };
        let (_, _, w, h) = window_rect(c.thumb);
        let frame = frame.map(|(color, width)| (color, width, w, h));
        if frame == c.frame {
            return;
        }
        // SAFETY: our own window; Windows takes over the region
        unsafe {
            let shape = CreateRectRgn(0, 0, if frame.is_some() { w } else { 0 }, h);
            if let Some((color, t, ..)) = frame {
                let inner = CreateRectRgn(t, t, w - t, h - t);
                if w > 2 * t && h > 2 * t {
                    CombineRgn(shape, shape, inner, RGN_DIFF);
                }
                DeleteObject(inner);
                SetWindowLongPtrW(c.border, GWLP_USERDATA, color as isize);
            }
            SetWindowRgn(c.border, shape, 1);
            InvalidateRect(c.border, null(), 1);
        }
        c.frame = frame;
    }

    // --- switching ---

    fn wants_maximized(&self, eve: HWND) -> bool {
        self.cfg.always_maximize || self.cfg.track_positions && self.clients.iter().find(|c| c.eve == eve).and_then(|c| self.settings.client_pos(&c.name)).is_some_and(|(_, max)| max)
    }
    fn activate(&mut self, eve: HWND, mask: bool) {
        // SAFETY: state queries
        let from = unsafe { GetForegroundWindow() };
        if from == eve && unsafe { IsIconic(eve) } == 0 {
            // a switch to another client that is still on its way no longer counts
            self.switch.take_if(|s| s.to != eve);
            if mask {
                press_own_key();
            }
            return;
        }
        self.switch = Some(Switch { to: eve, from, tries: 0, retried: false, waiting: true, started: Instant::now(), arrived: false });
        press_own_key();
        self.timer(TIMER_ENSURE, 60);
        if self.cfg.minimize_inactive {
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
                restore(eve, maximize);
            } else if maximize && IsZoomed(eve) == 0 {
                ShowWindowAsync(eve, SW_SHOWMAXIMIZED);
            }
            SetForegroundWindow(eve);
        }
    }
    /// Checks for a while that the client really came to the front and is not minimized.
    pub fn ensure(&mut self) {
        let maximize = self.switch.as_ref().is_some_and(|s| self.wants_maximized(s.to));
        let mut done = true;
        let mut press = false;
        if self.switch.as_ref().is_some_and(|s| s.waiting && s.tries == 0) {
            // Windows blocks the own key while a program with administrator rights is active
            self.own_key();
        }
        let clients = &self.clients;
        if let Some(s) = &mut self.switch {
            s.tries += 1;
            // SAFETY: state queries; the restore is asynchronous
            unsafe {
                let fg = GetForegroundWindow();
                let elsewhere = !fg.is_null() && fg != s.from && !clients.iter().any(|c| c.eve == fg);
                if s.tries <= 6 && IsWindow(s.to) != 0 && !elsewhere {
                    done = false;
                    if IsIconic(s.to) != 0 {
                        restore(s.to, maximize);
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
        if done {
            // SAFETY: timer on our own window
            unsafe { KillTimer(self.main, TIMER_ENSURE) };
            self.switch = None;
        }
    }
    pub fn minimize_others(&mut self) {
        // SAFETY: timer on our own window, asynchronous calls on the clients
        unsafe {
            KillTimer(self.main, TIMER_MINIMIZE);
            let fg = GetForegroundWindow();
            for c in &self.clients {
                if c.eve != self.keep && c.eve != fg && !c.name.is_empty() && !self.cfg.dont_minimize.contains(&c.name) && IsIconic(c.eve) == 0 {
                    ShowWindowAsync(c.eve, SW_FORCEMINIMIZE);
                }
            }
        }
    }
    pub fn hotkey(&mut self, i: usize, list_id: isize) {
        let list = Arc::clone(&lock(&HOTKEYS));
        if Arc::as_ptr(&list) as isize != list_id {
            return;
        }
        let Some(h) = list.get(i) else { return };
        if !h.pending.swap(false, Relaxed) {
            return; // meant for an older list at the same address
        }
        // a character can have two windows, for example a disconnected one: the one used last counts
        let order = self.find_clients();
        let place = |h: HWND| order.iter().position(|o| *o == h).unwrap_or(usize::MAX);
        let online = |name: &str| self.clients.iter().filter(|c| !name.is_empty() && c.name == name).min_by_key(|c| place(c.eve)).map(|c| c.eve);
        let to = match &h.action {
            Action::Suspend => {
                toggle_suspend();
                None
            }
            Action::Switch(name) => online(name),
            Action::Cycle { names, step } => {
                // a switch still on its way counts as done, so fast presses move on
                // SAFETY: state query
                let fg = unsafe { GetForegroundWindow() };
                let now = self.switch.as_ref().filter(|s| !s.arrived && (s.from == fg || fg.is_null())).map_or(fg, |s| s.to);
                let active = self.clients.iter().find(|c| c.eve == now).map_or("", |c| &c.name);
                next_in_group(names, active, *step, |n| online(n).is_some()).and_then(online)
            }
        };
        match to {
            Some(eve) => self.activate(eve, h.needs_menu_mask()),
            None if h.needs_menu_mask() => press_own_key(),
            None => {}
        }
    }

    // --- mouse on a thumbnail ---

    fn index(&self, thumb: HWND) -> Option<usize> {
        self.clients.iter().position(|c| c.thumb == thumb)
    }
    fn click(&mut self, thumb: HWND, keys: u32) {
        let Some(eve) = self.index(thumb).map(|i| self.clients[i].eve) else { return };
        if keys == MK_LBUTTON {
            self.activate(eve, false);
        } else if keys == MK_LBUTTON | MK_CONTROL {
            // SAFETY: asks the client to minimize itself
            unsafe { PostMessageW(eve, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0) };
        }
    }
    fn start_drag(&mut self, thumb: HWND, keys: u32) {
        if self.index(thumb).is_none() {
            return;
        }
        self.drag = Some(Drag { thumb, all: keys & MK_CONTROL != 0, from: cursor(), rects: self.rects(), resizing: false, moved: false });
        // SAFETY: our own window
        unsafe { SetCapture(thumb) };
    }
    fn rects(&self) -> Vec<(HWND, Rect4)> {
        self.clients.iter().map(|c| (c.thumb, window_rect(c.thumb))).collect()
    }
    /// Right button held: move. Both buttons: resize all, or with Ctrl only this one.
    fn drag_to(&mut self, keys: u32) {
        let now = cursor();
        let Some(d) = &mut self.drag else { return };
        if keys & MK_RBUTTON == 0 {
            self.end_drag();
            return;
        }
        let resizing = keys & MK_LBUTTON != 0;
        if resizing != d.resizing {
            d.resizing = resizing;
            d.from = now;
            let rects = self.rects();
            self.drag.as_mut().unwrap().rects = rects;
            return;
        }
        let (dx, dy) = (now.0 - d.from.0, now.1 - d.from.1);
        if (dx, dy) == (0, 0) && !d.moved {
            return;
        }
        d.moved = true;
        let (thumb, rects) = (d.thumb, d.rects.clone());
        let all = if resizing { keys & MK_CONTROL == 0 } else { d.all };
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
                && let (Some(i), Some(range)) = (self.index(d.thumb), self.cfg.snap)
            {
                let others: Vec<Rect4> = self.clients.iter().filter(|c| c.thumb != d.thumb).map(|c| window_rect(c.thumb)).collect();
                if let Some(r) = snap(window_rect(d.thumb), &others, range) {
                    self.place_thumb(i, r);
                }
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
        self.clients.iter().filter(|c| !c.name.is_empty()).map(|c| c.name.clone()).collect()
    }
    pub fn save_thumb_positions(&mut self) {
        for c in self.clients.iter().filter(|c| !c.name.is_empty()) {
            self.settings.set_thumb_pos(&c.name, window_rect(c.thumb));
        }
        self.changed();
    }
    pub fn save_client_positions(&mut self) {
        for c in self.clients.iter().filter(|c| !c.name.is_empty()) {
            // SAFETY: p is valid for writing
            let (r, max) = unsafe {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..std::mem::zeroed() };
                let now = window_rect(c.eve);
                let (small, big) = (IsIconic(c.eve) != 0, IsZoomed(c.eve) != 0);
                if GetWindowPlacement(c.eve, &mut p) == 0 {
                    (now, big)
                } else {
                    // the coordinates `restore_client` needs, which leave out a taskbar at the top or left
                    let n = p.rcNormalPosition;
                    let normal = (n.left, n.top, n.right - n.left, n.bottom - n.top);
                    // a window snapped to a screen edge has another size than its normal position
                    let snapped = !small && !big && (now.2, now.3) != (normal.2, normal.3);
                    // and a maximized one can have it on another monitor
                    let moved = big && MonitorFromWindow(c.eve, MONITOR_DEFAULTTONEAREST) != MonitorFromRect(&n, MONITOR_DEFAULTTONEAREST);
                    (if snapped || moved { now } else { normal }, if small { p.flags & WPF_RESTORETOMAXIMIZED != 0 } else { big })
                }
            };
            self.settings.set_client_pos(&c.name, r, max);
        }
        self.changed();
    }
    fn restore_client(&self, i: usize) {
        let c = &self.clients[i];
        if !self.cfg.track_positions || c.name.is_empty() {
            return;
        }
        let Some((r, max)) = self.settings.client_pos(&c.name) else { return };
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
    pub fn close_all(&self) {
        for c in &self.clients {
            // SAFETY: asks the client to close, like its X button
            unsafe { PostMessageW(c.eve, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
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
/// Brings a minimized client back, maximized when it was. Harmless to repeat, unlike SW_RESTORE,
/// which makes a window that is maximized again small.
unsafe fn restore(eve: HWND, maximize: bool) {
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
fn snap(r: Rect4, others: &[Rect4], range: i32) -> Option<Rect4> {
    let corners = |r: &Rect4| [(r.0, r.1), (r.0 + r.2, r.1), (r.0, r.1 + r.3), (r.0 + r.2, r.1 + r.3)];
    let mut best = None;
    for other in others {
        for a in corners(&r) {
            for b in corners(other) {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let dist = dx * dx + dy * dy;
                if dist <= range * range && best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, (r.0 + dx, r.1 + dy, r.2, r.3)));
                }
            }
        }
    }
    best.map(|(_, r)| r)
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
        WM_LBUTTONDOWN => _ = with(|a| if a.drag.is_none() { a.click(h, keys) } else { a.drag_to(keys) }),
        WM_RBUTTONDOWN => _ = with(|a| a.start_drag(h, keys)),
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP => _ = with(|a| a.drag_to(keys)),
        WM_CAPTURECHANGED => _ = with(|a| a.drag = None),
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
        WM_ERASEBKGND => unsafe { fill(h, w as HDC) },
        WM_NCHITTEST => HTTRANSPARENT as isize,
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::snap;

    #[test]
    fn snapping() {
        let other = [(100, 100, 50, 50)];
        assert_eq!(snap((155, 103, 50, 50), &other, 20), Some((150, 100, 50, 50)));
        assert_eq!(snap((200, 200, 50, 50), &other, 20), None);
        assert_eq!(snap((45, 95, 50, 50), &other, 20), Some((50, 100, 50, 50)));
        assert_eq!(snap((0, 0, 10, 10), &[], 20), None);
    }
}
