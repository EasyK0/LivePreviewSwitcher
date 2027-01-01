//! Small windows on the screen: the shortcuts of the fleet as buttons, the client list and the alert history.
//! They stay in front of the game and never take the focus.
use super::*;
use crate::extra::RIGHT;
use crate::fleet::{Command, SHORTCUTS, State};
use crate::place::{monitor_at, overlap};
use crate::settings::Rect4;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL};

/// Names of the lists.
pub const CLIENTS_LIST: &str = "Clients";
pub const HISTORY: &str = "Alerts";
/// How long "Kick" waits for the second click.
const WAIT: Duration = Duration::from_secs(3);
const GAP: i32 = 5;
/// Height of a line of a list.
const ROW: i32 = 26;
const TOP: i32 = 30;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    /// One click is enough.
    Now,
    Ask,
    /// Waits for the second click.
    Sure,
}
/// One button.
#[derive(Clone, PartialEq, Debug)]
struct Face {
    command: Command,
    title: String,
    text: String,
    step: Step,
    off: bool,
}
/// A line of a list.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    /// A click switches to this client. Null = it is closed.
    pub eve: HWND,
    /// Only in the alert history.
    pub time: String,
    pub name: String,
    pub system: String,
    pub system_color: Option<u32>, // all colors are 0xRRGGBB
    pub note: String,
    /// Color of the alert the note is about.
    pub alert: Option<u32>,
    /// Color of the mark of the active client.
    pub active: Option<u32>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct List {
    pub name: &'static str,
    pub rows: usize,
    pub width: i32,
    pub lines: Vec<Line>,
}
/// A window with a list or with buttons: all of them, or one when they are separate.
#[derive(Clone, PartialEq, Debug)]
struct Panel {
    list: Option<List>,
    /// Number of the button when it is alone.
    alone: Option<usize>,
    faces: Vec<Face>,
    columns: usize,
    dark: bool,
}
#[derive(Clone, Copy)]
enum Mouse {
    Press(HWND, usize),
    /// The mouse and the window at the start.
    Move(HWND, (i32, i32), Rect4),
}
thread_local! {
    /// Empty while the windows are being changed.
    static PANELS: RefCell<Vec<(HWND, Panel)>> = const { RefCell::new(vec![]) };
    static MOUSE: Cell<Option<Mouse>> = const { Cell::new(None) };
    /// The first click on "Kick".
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The name of a button in the settings, made from the one of its shortcut.
fn name(shortcut: &str) -> &str {
    shortcut.trim_end_matches("Hotkey")
}
/// The switch of a button, for the field of its shortcut.
pub fn switch(shortcut: &Slot) -> Option<Slot> {
    let Slot::Path(p) = shortcut else { return None };
    SHORTCUTS.iter().find(|s| p[..] == ["g", "Fleet", s.1]).map(|s| switch_of(s.1))
}
fn switch_of(shortcut: &str) -> Slot {
    Slot::path(&["g", "Fleet", &format!("{}Button", name(shortcut))])
}
fn face(command: Command, s: &State, busy: bool, asked: bool) -> Face {
    let d = &s.data;
    let there = s.boss.is_some();
    // without a page of the fleet open, the program looks for the fleet only at a click
    let number = |n: usize, what: &str, who: &str| if there { format!("{n} {what}") } else { who.into() };
    let group = d.groups.get(&d.group).is_some_and(|g| !g.is_empty());
    let (title, text) = match command {
        Command::KickGroup if !group => ("Kick".into(), "choose a group".into()),
        Command::KickGroup if asked => (if there { format!("Kick {}?", s.to_kick()) } else { "Kick?".into() }, "click again".into()),
        // the number first, a long name is cut
        Command::KickGroup => ("Kick".into(), if there { format!("{} \u{b7} {}", s.to_kick(), d.group) } else { d.group.clone() }),
        Command::InviteBack => ("Invite back".into(), number(s.back, if s.back == 1 { "pilot" } else { "pilots" }, "the last kick")),
        Command::InviteAll if s.to_invite() == 0 && s.waiting() > 0 => ("Invite all".into(), number(s.waiting(), "waiting", "running clients")),
        Command::InviteAll => ("Invite all".into(), number(s.to_invite(), "outside", "running clients")),
        Command::Arrange => ("Arrange".into(), if d.layout.is_empty() { "choose a layout".into() } else { d.layout.clone() }),
    };
    let step = match command {
        Command::KickGroup if group => if asked { Step::Sure } else { Step::Ask },
        _ => Step::Now,
    };
    Face { command, title, text, step, off: busy }
}
fn panels(s: &Settings, state: &State, busy: bool, asked: bool) -> Vec<Panel> {
    let faces: Vec<(usize, Face)> = SHORTCUTS.iter().enumerate().filter(|(_, b)| on(&switch_of(b.1).read(s).into())).map(|(i, b)| (i, face(b.0, state, busy, asked))).collect();
    if faces.is_empty() {
        return vec![];
    }
    let dark = is_dark(s);
    let columns = match text(s.get(&["g", "Fleet", "ButtonLayout"])).as_str() {
        "separate" => return faces.into_iter().map(|(i, f)| Panel { list: None, alone: Some(i), faces: vec![f], columns: 1, dark }).collect(),
        "column" => 1,
        "square" => 2,
        _ => faces.len(),
    };
    vec![Panel { list: None, alone: None, faces: faces.into_iter().map(|f| f.1).collect(), columns, dark }]
}
/// Completely on the screen with this point.
fn on_screen((x, y, w, h): Rect4, p: (i32, i32)) -> Rect4 {
    let (l, t, r, b) = monitor_at(p.0, p.1);
    (x.min(r - w).max(l), y.min(b - h).max(t), w, h)
}
impl Panel {
    /// Its place is saved under this name.
    fn name(&self) -> &'static str {
        self.list.as_ref().map_or_else(|| self.alone.map_or("Together", |i| name(SHORTCUTS[i].1)), |l| l.name)
    }
    fn saved(&self) -> Vec<&'static str> {
        if self.list.is_some() { vec!["g", "PanelPlaces", self.name()] } else { vec!["g", "Fleet", "ButtonPlaces", self.name()] }
    }
    fn edge(&self) -> i32 {
        if self.alone.is_some() { 0 } else { d(GAP) }
    }
    fn button(&self, i: usize) -> Box4 {
        let (w, h) = (d(118), d(44));
        let (x, y) = ((i % self.columns) as i32, (i / self.columns) as i32);
        (self.edge() + x * (w + d(GAP)), self.edge() + y * (h + d(GAP)), w, h)
    }
    fn size(&self) -> (i32, i32) {
        if let Some(l) = &self.list {
            return (d(l.width) * self.columns as i32, d(TOP) + d(ROW) * l.rows.div_ceil(self.columns) as i32 + d(6));
        }
        let ends = (0..self.faces.len()).map(|i| self.button(i)).map(|b| (b.0 + b.2, b.1 + b.3));
        let (w, h) = ends.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        (w + self.edge(), h + self.edge())
    }
    fn at(&self, p: (i32, i32)) -> Option<usize> {
        (0..self.faces.len()).find(|i| inside(self.button(*i), p))
    }
    /// The client in this line of a list.
    fn client_at(&self, p: (i32, i32)) -> Option<HWND> {
        let (l, row) = (self.list.as_ref()?, usize::try_from((p.1 - d(TOP)).div_euclid(d(ROW))).ok()?);
        let rows = l.rows.div_ceil(self.columns);
        let i = (p.0 / d(l.width)) as usize * rows + row;
        l.lines.get(i).filter(|_| row < rows).map(|l| l.eve).filter(|h| !h.is_null())
    }
    /// A list that is higher than its screen gets more columns.
    fn fitted(mut self, s: &Settings) -> Self {
        let saved = s.get(&self.saved());
        let (_, t, _, b) = int(&saved["x"]).zip(int(&saved["y"])).map_or_else(|| monitor_at(0, 0), |(x, y)| monitor_at(x, y));
        while self.size().1 > b - t && self.columns < 9 {
            self.columns += 1;
        }
        self
    }
    /// The saved place, or one in the lower part of the first screen. Lists begin at its right side.
    fn place(&self, s: &Settings) -> Rect4 {
        let (w, h) = self.size();
        let saved = s.get(&self.saved());
        let (x, y) = int(&saved["x"]).zip(int(&saved["y"])).unwrap_or_else(|| {
            let (l, t, r, b) = monitor_at(0, 0);
            if self.list.is_some() {
                return (r - w - d(20), if self.name() == HISTORY { b - h - d(60) } else { t + d(60) });
            }
            let left = self.alone.map_or(-w / 2, |i| (i as i32 - 2) * (w + d(GAP)));
            ((l + r) / 2 + left, t + (b - t) * 3 / 4)
        });
        // the corner counts: with another layout the middle can be on the next screen
        on_screen((x, y, w, h), (x, y))
    }
    fn draw(&self, c: &mut Canvas, pressed: Option<usize>) {
        let p = if self.dark { &DARK } else { &LIGHT };
        let (w, h) = self.size();
        c.fill((0, 0, w, h), p.back);
        if let Some(l) = &self.list {
            return l.draw(c, p, self.columns);
        }
        // Windows makes the corners of the window round
        let round = if self.alone.is_some() { 0.0 } else { d(4) as f32 };
        for (i, f) in self.faces.iter().enumerate() {
            let r = self.button(i);
            let (fill, line) = match f.step {
                Step::Now => (p.button, p.edge),
                Step::Ask => (blend(p.button, p.danger, 0.25), p.danger),
                Step::Sure => (p.danger, p.danger),
            };
            let (title, text) = match f.step {
                _ if f.off => (p.muted, p.muted),
                Step::Sure => (0xFFFFFF, 0xFFFFFF),
                _ => (p.text, p.muted),
            };
            c.rounded(r, round, Some(if pressed == Some(i) { p.selected } else { fill }), Some((line, 1.0)));
            let (x, w, format) = (r.0 + d(5), r.2 - d(10), DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            c.text(&f.title, (x, r.1 + d(4), w, d(20)), fonts(BOLD), title, format);
            c.text(&f.text, (x, r.1 + d(22), w, d(17)), fonts(SMALL), text, format);
        }
    }
}

impl List {
    fn draw(&self, c: &mut Canvas, p: &Palette, columns: usize) {
        const LINE: DRAW_TEXT_FORMAT = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        let (history, w, rows) = (self.name == HISTORY, d(self.width), self.rows.div_ceil(columns));
        c.text(self.name, (d(12), d(4), w - d(24), d(TOP - 6)), fonts(BOLD), p.muted, LINE);
        if self.lines.is_empty() {
            c.text("No alerts yet", (d(12), d(TOP), w - d(24), d(ROW)), fonts(NORMAL), p.muted, LINE);
        }
        for (i, l) in self.lines.iter().enumerate() {
            let (left, y) = ((i / rows) as i32 * w, d(TOP) + (i % rows) as i32 * d(ROW));
            let put = |c: &mut Canvas, x: i32, end: i32, text: &str, font: usize, color: u32, format: u32| c.text(text, (left + d(x), y, d(end - x), d(ROW)), fonts(font), color, LINE | format);
            if history {
                put(c, 12, 72, &l.time, NORMAL, p.muted, 0);
                put(c, 82, 222, &l.name, NORMAL, if l.eve.is_null() { p.muted } else { p.text }, 0);
                put(c, 246, 490, &l.note, NORMAL, p.text, 0);
                c.rounded((left + d(230), y + d(9), d(8), d(8)), d(4) as f32, l.alert, None);
                continue;
            }
            let back = l.alert.map(|a| blend(p.back, a, 0.3)).or(l.active.map(|_| p.selected));
            let row = (left + d(4), y + d(1), w - d(8), d(ROW - 2));
            c.rounded(row, d(3) as f32, Some(back.unwrap_or(p.back)), None);
            if let Some(mark) = l.active {
                c.rounded((row.0, row.1, d(3), row.3), 0.0, Some(mark), None);
            }
            put(c, 16, if l.system.is_empty() { 246 } else { 152 }, &l.name, if l.active.is_some() { BOLD } else { NORMAL }, p.text, 0);
            put(c, 158, 246, &l.system, NORMAL, l.system_color.unwrap_or(p.muted), 0);
            put(c, 252, self.width - 12, &l.note, NORMAL, l.alert.map_or(p.muted, |a| blend(a, p.text, 0.5)), DT_RIGHT);
        }
    }
}

/// Makes, changes and removes the windows so that they fit the settings and the fleet.
pub fn update(s: &Settings, lists: Vec<List>, buttons: bool, no_capture: bool) {
    let asked = ASKED.get().is_some_and(|t| t.elapsed() < WAIT);
    let mut new = if buttons { panels(s, &fleet::state(), fleet::busy(), asked) } else { vec![] };
    new.extend(lists.into_iter().map(|l| Panel { list: Some(l), alone: None, faces: vec![], columns: 1, dark: is_dark(s) }.fitted(s)));
    let mut old = PANELS.take();
    let mut now = vec![];
    for p in new {
        let r = p.place(s);
        let found = old.iter().position(|o| o.1.name() == p.name()).map(|i| old.swap_remove(i));
        let h = found.as_ref().map_or_else(|| create(p.name(), r, no_capture), |o| o.0);
        if !matches!(MOUSE.get(), Some(Mouse::Move(m, ..)) if m == h) && window_rect(h) != r {
            place(h, r);
        }
        if found.is_none_or(|o| o.1 != p) {
            repaint(h);
        }
        now.push((h, p));
    }
    for (h, _) in old {
        // SAFETY: our own window
        unsafe { DestroyWindow(h) };
    }
    PANELS.set(now);
}
/// In front of the windows that have come over them, but not of notes and menus.
pub fn uncover(windows: &[HWND], settings: HWND) {
    // the lists are large and would hide the buttons and those of the settings window
    let more = [windows, &lists(), &[settings]].concat();
    PANELS.with_borrow(|panels| {
        let (lists, buttons): (Vec<_>, Vec<_>) = panels.iter().partition(|p| p.1.list.is_some());
        for (h, p) in lists.into_iter().chain(buttons) {
            if let Some(after) = in_front_of(*h, if p.list.is_some() { windows } else { &more }) {
                // SAFETY: our own window
                unsafe { SetWindowPos(*h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
            }
        }
    });
}
pub fn lists() -> Vec<HWND> {
    PANELS.with_borrow(|p| p.iter().filter(|p| p.1.list.is_some()).map(|p| p.0).collect())
}
/// Where a window has to go in the stacking order to be in front of those that cover a part of it. None = it is.
pub fn in_front_of(h: HWND, windows: &[HWND]) -> Option<HWND> {
    let r = window_rect(h);
    // SAFETY: state queries
    let before = |h: &HWND| Some(unsafe { GetWindow(*h, GW_HWNDPREV) }).filter(|h| !h.is_null());
    let above = std::iter::successors(before(&h), before).take(1000);
    let last = above.filter(|w| windows.contains(w) && unsafe { IsWindowVisible(*w) } != 0 && overlap(&window_rect(*w), &r)).last()?;
    Some(before(&last).unwrap_or(HWND_TOPMOST))
}
fn create(name: &str, r: Rect4, no_capture: bool) -> HWND {
    // SAFETY: a window of this thread; older Windows versions only refuse the round corners
    unsafe {
        let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, windows_sys::w!("LpsPanel"), wide(name).as_ptr(), WS_POPUP, r.0, r.1, r.2, r.3, tray::main_window(), null_mut(), null_mut(), null());
        DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &DWMWCP_ROUNDSMALL as *const i32 as _, 4);
        if no_capture {
            SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        }
        show(h, true);
        h
    }
}
fn repaint(h: HWND) {
    // SAFETY: only marks the window for painting
    unsafe { InvalidateRect(h, null(), 0) };
}
fn panel(h: HWND) -> Option<Panel> {
    PANELS.with_borrow(|p| p.iter().find(|p| p.0 == h).map(|p| p.1.clone()))
}
fn click(f: &Face) {
    match f.step {
        _ if f.off => return,
        Step::Ask => ASKED.set(Some(Instant::now())),
        // the second half of a double-click, which is common in the game, does not count
        // SAFETY: plain call
        Step::Sure if ASKED.get().is_some_and(|t| t.elapsed().as_millis() < unsafe { GetDoubleClickTime() } as u128) => return,
        _ => {
            ASKED.set(None);
            fleet::shortcut(f.command);
        }
    }
    app::with(|a| a.update_panels());
}
/// The end of a move with the mouse. Separate buttons snap to each other.
fn moved(h: HWND, from: Rect4) {
    let Some(p) = panel(h).filter(|_| window_rect(h) != from) else { return };
    let others: Vec<Rect4> = PANELS.with_borrow(|p| p.iter().filter(|p| p.0 != h).map(|p| window_rect(p.0)).collect());
    let r = window_rect(h);
    let r = app::snap(r, &others, d(15)).unwrap_or(r);
    let r = on_screen(r, (r.0 + r.2 / 2, r.1 + r.3 / 2));
    app::with(|a| {
        a.settings.set(&p.saved(), json!({"x": r.0, "y": r.1}));
        a.changed();
        a.update_panels();
    });
}
unsafe fn paint(h: HWND) {
    // SAFETY: the structure is valid for writing, the canvas lives until the end
    unsafe {
        let mut ps = std::mem::zeroed();
        let screen = BeginPaint(h, &mut ps);
        if let Some(p) = panel(h)
            && let Some(mut c) = Canvas::new(p.size().0, p.size().1)
        {
            p.draw(&mut c, match MOUSE.get() {
                Some(Mouse::Press(m, i)) if m == h => Some(i),
                _ => None,
            });
            c.show(screen);
        }
        EndPaint(h, &ps);
    }
}
pub unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let hit = || panel(h).and_then(|p| p.at((l as i16 as i32, (l >> 16) as i16 as i32)));
    let hold = |mouse: Mouse| {
        // SAFETY: our own window
        unsafe { SetCapture(h) };
        MOUSE.set(Some(mouse));
        repaint(h);
    };
    // a window that goes away while it is held gets no release
    // SAFETY: state query
    match (m, MOUSE.get().filter(|_| unsafe { GetCapture() } == h)) {
        (WM_ERASEBKGND, _) => return 1,
        (WM_PAINT, _) => unsafe { paint(h) },
        (WM_MOUSEACTIVATE, _) => return MA_NOACTIVATE as isize,
        (WM_CLOSE, _) => {}
        (WM_LBUTTONDOWN, None) => {
            if let Some(i) = hit() {
                hold(Mouse::Press(h, i));
            } else if let Some(eve) = panel(h).and_then(|p| p.client_at((l as i16 as i32, (l >> 16) as i16 as i32))) {
                // at once like a thumbnail: a new alert can move the lines
                app::with(|a| a.activate(eve, false));
            }
        }
        (WM_RBUTTONDOWN, None) => {
            if app::with(|a| a.extra().locked) == Some(false) {
                hold(Mouse::Move(h, mouse_of(h, l), window_rect(h)));
            }
        }
        (WM_MOUSEMOVE | WM_RBUTTONUP, Some(Mouse::Move(_, from, r))) => {
            let (to, held) = (mouse_of(h, l), w as u32 & RIGHT != 0);
            if held || m == WM_RBUTTONUP {
                place(h, (r.0 + to.0 - from.0, r.1 + to.1 - from.1, r.2, r.3));
            }
            // Windows can keep the release for itself, for example with Ctrl+Alt+Del
            if !held {
                // SAFETY: releases our own capture
                unsafe { ReleaseCapture() };
                moved(h, r);
            }
        }
        (WM_LBUTTONUP, Some(Mouse::Press(_, i))) => {
            // SAFETY: releases our own capture
            unsafe { ReleaseCapture() };
            // the mouse can leave the button before it is released, then nothing happens
            if hit() == Some(i)
                && let Some(p) = panel(h)
            {
                click(&p.faces[i]);
            }
        }
        (WM_CAPTURECHANGED, _) => {
            MOUSE.set(None);
            repaint(h);
        }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn settings(layout: &str, buttons: &[&str]) -> Settings {
        let mut s = Settings::new(Path::new(""));
        s.set(&["g", "Fleet", "ButtonLayout"], layout.into());
        for b in buttons {
            s.set(&["g", "Fleet", &format!("{b}Button")], 1.into());
        }
        s
    }
    const ALL: [&str; 4] = ["KickGroup", "InviteBack", "InviteAll", "Arrange"];
    fn state() -> State {
        let mut s = State { boss: Some(1), back: 1, outside: vec![(5, false), (6, false), (7, true)], ..State::default() };
        s.data.groups.insert("Logi".into(), vec![1, 2, 3]);
        (s.data.group, s.data.layout) = ("Logi".into(), "Site 12".into());
        s
    }
    #[test]
    fn layouts() {
        assert!(panels(&settings("bar", &[]), &state(), false, false).is_empty(), "off until they are turned on");
        let shape = |layout: &str, buttons: &[&str]| {
            let all = panels(&settings(layout, buttons), &state(), false, false);
            (all.len(), (all[0].size().0 / d(118), all[0].size().1 / d(44)))
        };
        assert_eq!((shape("bar", &ALL), shape("column", &ALL), shape("square", &ALL), shape("separate", &ALL)), ((1, (4, 1)), (1, (1, 4)), (1, (2, 2)), (4, (1, 1))));
        assert_eq!((shape("bar", &ALL[..1]), shape("square", &ALL[1..]), shape("other", &ALL[..2])), ((1, (1, 1)), (1, (2, 2)), (1, (2, 1))));
        let p = &panels(&settings("square", &ALL[1..]), &state(), false, false)[0];
        let middle = |i: usize| (p.button(i).0 + 9, p.button(i).1 + 9);
        assert_eq!((p.at(middle(0)), p.at(middle(2)), p.at((0, 0)), p.at(middle(3))), (Some(0), Some(2), None, None));
        assert_eq!((p.faces[0].command, p.faces[2].command), (Command::InviteBack, Command::Arrange));
    }
    #[test]
    fn places() {
        let mut s = settings("separate", &ALL);
        let all = panels(&s, &state(), false, false);
        let places: Vec<Rect4> = all.iter().map(|p| p.place(&s)).collect();
        assert!((1..4).all(|i| places[i].0 >= places[i - 1].0 + places[i - 1].2 && places[i].1 == places[0].1), "{places:?}");
        let (l, t, ..) = monitor_at(0, 0);
        s.set(&["g", "Fleet", "ButtonPlaces", "InviteAll"], json!({"x": l + 40, "y": t + 30}));
        assert_eq!(((all[2].place(&s).0, all[2].place(&s).1), all[1].place(&s)), ((l + 40, t + 30), places[1]));
        // a screen that is gone
        s.set(&["g", "Fleet", "ButtonPlaces", "InviteAll"], json!({"x": 90_000, "y": -90_000}));
        let (x, y, w, h) = all[2].place(&s);
        let screen = monitor_at(90_000, -90_000);
        assert!(x >= screen.0 && y >= screen.1 && x + w <= screen.2 && y + h <= screen.3);
        // for all profiles
        s.new_profile("Two", false);
        assert_eq!((s.profile(), panels(&s, &state(), false, false).len()), ("Two".into(), 4));
    }
    /// A list that is higher than the screen goes on in the next column.
    #[test]
    fn long_lists() {
        let s = settings("bar", &[]);
        let line = |i| Line { eve: (i + 1) as HWND, time: String::new(), name: String::new(), system: String::new(), system_color: None, note: String::new(), alert: None, active: None };
        let list = |rows| Panel { list: Some(List { name: CLIENTS_LIST, rows, width: 450, lines: (0..rows).map(line).collect() }), alone: None, faces: vec![], columns: 1, dark: true }.fitted(&s);
        assert_eq!((list(4).columns, list(4).size()), (1, (d(450), d(TOP) + d(ROW) * 4 + d(6))));
        let ((_, t, _, b), p) = (monitor_at(0, 0), list(100));
        let rows = 100usize.div_ceil(p.columns);
        assert!(p.columns > 1 && p.size().0 == d(450) * p.columns as i32 && p.size().1 <= b - t, "{} {:?}", p.columns, p.size());
        let at = |column: i32, row: usize| p.client_at((d(450) * column + 9, d(TOP) + d(ROW) * row as i32 + 9)).map(|h| h as usize);
        assert_eq!((at(0, 0), at(0, rows - 1), at(0, rows), at(1, 0), at(p.columns as i32, 0)), (Some(1), Some(rows), None, Some(rows + 1), None));
    }
    #[test]
    fn texts() {
        let mut s = state();
        let text = |c, s: &State, asked| { let f = face(c, s, false, asked); (f.title, f.text, f.step) };
        let is = |title: &str, text: &str, step| (title.to_string(), text.to_string(), step);
        assert_eq!(text(Command::KickGroup, &s, false), is("Kick", "0 \u{b7} Logi", Step::Ask));
        assert_eq!(text(Command::KickGroup, &s, true), is("Kick 0?", "click again", Step::Sure));
        assert_eq!(text(Command::InviteBack, &s, true), is("Invite back", "1 pilot", Step::Now));
        assert_eq!(text(Command::InviteAll, &s, true), is("Invite all", "2 outside", Step::Now));
        s.outside.iter_mut().for_each(|o| o.1 = true);
        assert_eq!(text(Command::InviteAll, &s, true).1, format!("{} waiting", s.outside.len()));
        assert_eq!(text(Command::Arrange, &s, true), is("Arrange", "Site 12", Step::Now));
        s.boss = None;
        assert_eq!(text(Command::KickGroup, &s, true), is("Kick?", "click again", Step::Sure));
        assert_eq!(text(Command::InviteAll, &s, false), is("Invite all", "running clients", Step::Now));
        s.data.groups.clear();
        s.data.layout.clear();
        assert_eq!(text(Command::KickGroup, &s, true), is("Kick", "choose a group", Step::Now));
        assert_eq!(text(Command::Arrange, &s, false), is("Arrange", "choose a layout", Step::Now));
    }
    #[test]
    fn switches() {
        for (_, k) in SHORTCUTS {
            let slot = switch(&Slot::path(&["g", "Fleet", k])).unwrap();
            let Slot::Path(p) = &slot else { panic!() };
            assert_eq!(*Settings::new(Path::new("")).default_value(&p.iter().map(String::as_str).collect::<Vec<_>>()), json!(0), "{p:?}");
        }
        assert!(switch(&Slot::path(&PROFILE_KEY)).is_none());
    }
}
