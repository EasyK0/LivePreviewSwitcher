//! The settings window. Everything in it is drawn by the program; only a text that is being
//! changed is a real input field. All changes go to a draft, which counts after "Apply".
use crate::alerts::EVENTS;
use crate::app;
use crate::canvas::*;
use crate::extra::GESTURES;
use crate::hotkeys::{Hotkey, key_name, readable};
use crate::pages::*;
use crate::settings::{Settings, clean_title, convert_to_hex, int, on, parse_color, text};
use crate::shared::{CLIENTS, RECORDING, SETTINGS_WINDOW, lock};
use crate::win::*;
use crate::{fleet, net, sound, tray};
use fleet_pages::{Do, Load, View};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::{EM_SETSEL, WM_MOUSELEAVE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub mod panels;
mod fleet_pages;

const SIDE: i32 = 226;
const LINE: i32 = 27; // height of an input field
/// Debug builds write a list of everything on the page to a file, for the end-to-end tests.
const WM_LAYOUT: u32 = WM_APP + 77;

struct Palette {
    back: u32,
    side: u32,
    text: u32,
    muted: u32,
    line: u32,
    input: u32,
    edge: u32,
    button: u32,
    accent: u32,
    on_accent: u32,
    selected: u32,
    card: u32,
    warn: u32,
    danger: u32,
    face: u32,
}
static LIGHT: Palette = Palette { back: 0xF7F7F7, side: 0xEEEEEE, text: 0x1A1A1A, muted: 0x666666, line: 0xDCDCDC, input: 0xFFFFFF, edge: 0xB9B9B9, button: 0xFDFDFD, accent: 0x0067C0, on_accent: 0xFFFFFF, selected: 0xD6E6F5, card: 0xFFFFFF, warn: 0xA34A00, danger: 0xC42B1C, face: 0x5C7894 };
static DARK: Palette = Palette { back: 0x202020, side: 0x191919, text: 0xEEEEEE, muted: 0xA0A0A0, line: 0x353535, input: 0x2B2B2B, edge: 0x555555, button: 0x333333, accent: 0x4CC2FF, on_accent: 0x000000, selected: 0x2D3D4A, card: 0x2A2A2A, warn: 0xFFB454, danger: 0xC8443A, face: 0x3C4A5C };

#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    SaveThumbs,
    Recover,
    ResetSizes,
    SaveClients,
}
/// What a click does.
#[derive(Clone, PartialEq, Debug)]
enum Act {
    Page(usize),
    PickProfile,
    NewProfile,
    DeleteProfile,
    PickGroup(bool), // true = of other programs
    NewGroup(bool),
    DeleteGroup(bool),
    Toggle(Slot),
    Edit(Slot, Kind),
    Step(Slot, Kind, i32),
    Slide(Slot, Kind),
    Choose(Slot, Kind),
    Pick(Slot),
    Font(Slot),
    Folder(Slot),
    Record(Slot),
    Clear(Slot),
    Add(Table),
    Move(Table, usize, i32),
    Remove(Table, usize),
    Event(usize),
    EditEvent,
    Back,
    EventColor,
    EventSound(usize),
    PlayEvent(usize),
    Play(usize),
    Do(Order),
    ClearSearch,
    Scroll(Zone),
    Fleet(Do),
    Test,
    Discard,
    Apply,
}
impl Act {
    fn slot(&mut self) -> Option<&mut Slot> {
        match self {
            Act::Toggle(s) | Act::Edit(s, _) | Act::Step(s, ..) | Act::Slide(s, _) | Act::Choose(s, _) | Act::Pick(s) | Act::Font(s) | Act::Folder(s) | Act::Record(s) | Act::Clear(s) => Some(s),
            _ => None,
        }
    }
    /// The row of this table it is for.
    fn row(&mut self, table: &Table) -> Option<&mut usize> {
        let (t, i) = match self {
            Act::Move(t, i, _) | Act::Remove(t, i) => (t, i),
            a => match a.slot()? {
                Slot::Cell(t, i, _) => (t, i),
                _ => return None,
            },
        };
        (t == table).then_some(i)
    }
    fn group_renamed(&mut self, other: bool, from: &str, to: &str) {
        let new = |t: &mut Table| match t {
            Table::Group(g) if !other && g == from => *g = to.into(),
            Table::AppGroup(g) if other && g == from => *g = to.into(),
            _ => {}
        };
        match self {
            Act::Add(t) | Act::Move(t, ..) | Act::Remove(t, _) => new(t),
            a => match a.slot() {
                Some(Slot::Cell(t, ..)) => new(t),
                Some(Slot::Group(g)) if !other && g == from => *g = to.into(),
                Some(Slot::AppGroup(g)) if other && g == from => *g = to.into(),
                Some(Slot::Path(p)) if p.len() > 3 && p[1..3] == group_path(other)[1..] && p[3] == from => p[3] = to.into(),
                Some(Slot::Path(p)) if p.len() > 2 && p[..2] == *group_path(other) && p[2] == from => p[2] = to.into(),
                _ => {}
            },
        }
    }
}
#[derive(Debug)]
enum Look {
    Title(String),
    Heading(String),
    Text(String),
    /// Text in one line.
    Line(String),
    Small(String),
    Side(String), // at the right end
    Note(String),
    Muted(String),
    Warn(String),
    MenuGroup(&'static str),
    MenuPage(&'static str, bool),
    Card,
    Row(bool),
    Switch(bool),
    Input(String),
    Hint(&'static str),
    List(String),
    Button(String),
    Main(String),
    Danger(String),
    Sign(&'static str),
    Check(bool),
    Pick(bool),
    Face(String),
    Chip,
    Pill(String, bool),
    Tile,
    Frame(bool),
    Caret(bool), // true = open
    /// Nothing to see, but it can be clicked or something can be dropped on it.
    Spot,
    Color(Option<u32>),
    Slider(f32),
    Arrow(bool), // true = up
    Bar,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    Fixed,
    Menu,
    Page,
    Pool, // the pilots next to a layout
}
#[derive(Debug)]
struct Item {
    r: Box4,
    look: Look,
    act: Option<Act>,
    zone: Zone,
    /// Switched off by another setting.
    off: bool,
}
struct Editor {
    h: HWND,
    slot: Slot,
    kind: Kind,
    before: String,
}
enum Drag {
    Slider(Slot, Kind, Box4),
    Bar(Zone, i32, i32), // mouse and scroll position at the start
    /// Where it began and where the mouse is now; true = it has been moved.
    Carry(Load, (i32, i32), (i32, i32), bool),
    /// Opens a menu when the button is let go: in a menu that lies under the mouse that would be a choice.
    Menu(Act, Box4),
}
struct Ui {
    h: HWND,
    /// The settings of the program when the draft was last brought up to date.
    base: Settings,
    draft: Settings,
    /// Profiles with a new name in the draft: old, new.
    renamed: Vec<(String, String)>,
    /// "Reset sizes" was clicked for this profile: thumbnails can have another size than the saved one.
    sizes: Option<String>,
    items: Vec<Item>,
    page: usize,
    groups: [String; 2], // shown group of characters and of programs
    event: usize,
    details: bool, // of the event
    search: String,
    scroll: i32,
    height: i32, // of the whole page
    menu: (i32, i32), // scroll position and height of the menu
    focus: Option<Act>,
    /// What was clicked, while the input before it is being finished.
    next: Option<Act>,
    /// The keyboard is used, so the focus is shown.
    keys: bool,
    hover: Option<Act>,
    edit: Option<Editor>,
    record: Option<Slot>,
    /// A modifier key that was pressed alone while recording.
    modifier: Option<u16>,
    /// Time and place of the last mouse click.
    pressed: Option<(Instant, (i32, i32), Act)>,
    drag: Option<Drag>,
    /// What was wrong with the last input.
    note: String,
    sample: HWND,
    clicked: (usize, u32),
    fleet: View,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static FONTS: [HFONT; 7] = [font(14, 400, "Segoe UI"), font(12, 400, "Segoe UI"), font(14, 600, "Segoe UI"), font(20, 600, "Segoe UI Semibold"), font(8, 400, "Segoe UI Symbol"), font(9, 600, "Segoe UI"), font(11, 400, "Segoe UI Symbol")];
}
const NORMAL: usize = 0;
const SMALL: usize = 1;
const BOLD: usize = 2;
const LARGE: usize = 3;
const TINY: usize = 4;
const FACE: usize = 5;
const SIGN: usize = 6;

/// Short access to the state. Never across a call that can send messages to this window.
fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| u.try_borrow_mut().ok()?.as_mut().map(f))
}
fn dpi() -> i32 {
    thread_local!(static DPI: i32 = {
        // SAFETY: the screen DC is released again
        unsafe {
            let dc = GetDC(null_mut());
            let d = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(null_mut(), dc);
            d
        }
    });
    DPI.with(|d| *d)
}
/// Pixels on this screen.
fn d(v: i32) -> i32 {
    (v * dpi() + 48).div_euclid(96)
}
fn font(px: i32, weight: i32, name: &str) -> HFONT {
    // the thin lines of small signs would get colored edges
    let quality = if name.ends_with("Symbol") { ANTIALIASED_QUALITY } else { CLEARTYPE_QUALITY };
    // SAFETY: plain call; the few fonts live as long as the program
    unsafe { CreateFontW(-d(px), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, quality as u32, 0, wide(name).as_ptr()) }
}
fn fonts(i: usize) -> HFONT {
    FONTS.with(|f| f[i])
}
fn is_dark(s: &Settings) -> bool {
    match text(s.get(&["g", "SettingsTheme"])).as_str() {
        "dark" => true,
        "light" => false,
        _ => {
            let (mut light, mut size) = (1u32, 4u32);
            // SAFETY: the value and its size are valid for writing
            unsafe {
                let key = windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
                RegGetValueW(HKEY_CURRENT_USER, key, windows_sys::w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, null_mut(), &mut light as *mut u32 as _, &mut size);
            }
            light == 0
        }
    }
}
fn palette(s: &Settings) -> &'static Palette {
    if is_dark(s) { &DARK } else { &LIGHT }
}
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

// --- layout ---

/// Puts the items of one page below each other.
struct PageView<'a> {
    ui: &'a Ui,
    items: Vec<Item>,
    keys: Vec<(Slot, String, Hotkey)>,
    x: i32,
    y: i32,
    w: i32,
    zone: Zone,
    /// Height of the pilot list.
    pool: i32,
}
impl PageView<'_> {
    fn put(&mut self, r: Box4, look: Look, act: Option<Act>, off: bool) {
        self.items.push(Item { r, look, act: act.filter(|_| !off), zone: self.zone, off });
    }
    fn note(&mut self, text: &str, look: fn(String) -> Look) {
        if !text.is_empty() {
            let h = measure(text, fonts(SMALL), self.w).1;
            self.put((self.x, self.y, self.w, h), look(text.into()), None, false);
            self.y += h + d(8);
        }
    }
    fn heading(&mut self, text: &str) {
        if !text.is_empty() {
            self.y += d(8);
            self.put((self.x, self.y, self.w, d(22)), Look::Heading(text.into()), None, false);
            self.y += d(26);
        }
    }
    /// A card with a name and an explanation. Returns the right end and the top of the controls.
    fn card(&mut self, label: &str, help: &str, warn: &str, controls: i32, off: bool) -> (i32, i32) {
        let (pad, w) = (d(14), self.w - d(controls) - 3 * d(14));
        let label_h = measure(label, fonts(NORMAL), w).1;
        let help_h = measure(help, fonts(SMALL), w).1;
        let warn_h = measure(warn, fonts(SMALL), w).1;
        let h = (label_h + help_h + warn_h + d(12)).max(d(46));
        let mut y = self.y + (h - label_h - help_h - warn_h) / 2;
        self.put((self.x, self.y, self.w, h), Look::Card, None, false);
        for (t, th, look) in [(label, label_h, Look::Text as fn(String) -> Look), (help, help_h, Look::Muted), (warn, warn_h, Look::Warn)] {
            if !t.is_empty() {
                self.put((self.x + pad, y, w, th), look(t.into()), None, off);
                y += th;
            }
        }
        let top = self.y + (h - d(LINE)) / 2;
        self.y += h + d(4);
        (self.x + self.w - pad, top)
    }
    /// Other places with the same shortcut.
    fn also(&self, slot: &Slot) -> String {
        let Some((_, _, own)) = self.keys.iter().find(|k| k.0 == *slot) else { return String::new() };
        let others: Vec<&str> = self.keys.iter().filter(|k| k.0 != *slot && k.2.same_keys(own)).map(|k| k.1.as_str()).collect();
        if others.is_empty() { String::new() } else { format!("Also used for: {}", others.join("; ")) }
    }
    fn field(&mut self, slot: &Slot, label: &str, help: &str, kind: Kind, off: bool) {
        let mut help = help.to_string();
        if let Kind::Int(min, max, unit) = kind {
            help = format!("{help} {min} to {max} {unit}").trim().to_string();
        }
        let button = panels::switch(slot).filter(|_| kind == Kind::Key);
        let controls = match kind {
            Kind::Switch => 38,
            Kind::Int(..) => 110,
            Kind::Number(_) => 110,
            Kind::Slider(..) => 180 + 8 + 56,
            Kind::Color => 92 + 8 + 22 + 8 + 84,
            Kind::Font => 170 + 8 + 84,
            Kind::Key => 160 + 8 + 74 + 6 + LINE + if button.is_some() { 14 + 62 + 38 } else { 0 },
            Kind::Folder => 220 + 8 + 84,
            Kind::Lines => 260,
            _ => 240,
        };
        let value = slot.read(&self.ui.draft);
        let warn = match kind {
            Kind::Key => self.also(slot),
            Kind::Folder if !value.is_empty() && !on_network(&value) => {
                let sub = if matches!(slot, Slot::Path(p) if p[2] == "gameLogsDirectory") { "Gamelogs" } else { "Chatlogs" };
                let log = |f: std::io::Result<std::fs::DirEntry>| f.is_ok_and(|f| f.path().extension().is_some_and(|e| e == "txt"));
                match std::fs::read_dir(crate::win::entered_dir(&value, sub)) {
                    Err(_) => "This folder is not there.".into(),
                    // not more than 1000 files are looked at
                    Ok(mut files) => if files.by_ref().take(1000).any(log) || files.next().is_some() { "" } else { "There are no logs of the game in this folder." }.into(),
                }
            }
            _ => String::new(),
        };
        if kind == Kind::Lines {
            // room for some lines
            let first = self.items.len();
            let (right, _) = self.card(label, &help, &warn, controls, off);
            let (x, y, w, h) = self.items[first].r;
            let more = d(120) - h;
            self.items[first].r = (x, y, w, h + more);
            self.y += more;
            self.put((right - d(controls), y + d(8), d(controls), d(104)), Look::Input(value.replace('\n', "\r\n")), Some(Act::Edit(slot.clone(), kind)), off);
            return;
        }
        let (mut right, top) = self.card(label, &help, &warn, controls, off);
        let mut place = |w: i32, gap: i32| {
            right -= d(w);
            let r = (right, top, d(w), d(LINE));
            right -= d(gap);
            r
        };
        let edit = Some(Act::Edit(slot.clone(), kind));
        match kind {
            Kind::Switch => {
                let r = place(38, 0);
                self.put((r.0, r.1 + d(4), r.2, d(19)), Look::Switch(on(&value.as_str().into())), Some(Act::Toggle(slot.clone())), off);
            }
            Kind::Int(..) => {
                let r = place(110, 0);
                self.put(r, Look::Input(value), edit, off);
                for (up, step) in [(true, 1), (false, -1)] {
                    let half = r.3 / 2;
                    self.put((r.0 + r.2 - d(20), if up { r.1 } else { r.1 + half }, d(20), half), Look::Arrow(up), Some(Act::Step(slot.clone(), kind, step)), off);
                }
            }
            Kind::Slider(min, max) => {
                let v = whole(&value).unwrap_or(min).clamp(min, max);
                let r = place(56, 8);
                self.put(r, Look::Input(format!("{v}%")), edit, off);
                let r = place(180, 0);
                self.put(r, Look::Slider((v - min) as f32 / (max - min) as f32), Some(Act::Slide(slot.clone(), kind)), off);
            }
            Kind::Color => {
                self.put(place(84, 8), Look::Button("Choose\u{2026}".into()), Some(Act::Pick(slot.clone())), off);
                let r = place(22, 8);
                self.put((r.0, r.1 + d(2), r.2, d(22)), Look::Color(color_of(&value)), None, off);
                self.put(place(92, 0), Look::Input(shown_color(&value)), edit, off);
            }
            Kind::Font => {
                self.put(place(84, 8), Look::Button("Choose\u{2026}".into()), Some(Act::Font(slot.clone())), off);
                self.put(place(170, 0), Look::Input(value), edit, off);
            }
            Kind::Folder => {
                self.put(place(84, 8), Look::Button("Choose\u{2026}".into()), Some(Act::Folder(slot.clone())), off);
                self.put(place(220, 0), if value.is_empty() { Look::Hint("automatic") } else { Look::Input(value) }, edit, off);
            }
            Kind::Key => {
                if let Some(b) = button {
                    let r = place(38, 0);
                    self.put((r.0, r.1 + d(4), r.2, d(19)), Look::Switch(on(&b.read(&self.ui.draft).into())), Some(Act::Toggle(b)), off);
                    let r = place(62, 14);
                    self.put((r.0, r.1 + d(5), r.2, d(18)), Look::Muted("On screen".into()), None, off);
                }
                self.put(place(LINE, 6), Look::Button("\u{2715}".into()), Some(Act::Clear(slot.clone())), off || value.is_empty());
                self.record_button(place(74, 8), slot, off);
                self.put(place(160, 0), Look::Input(readable(&value)), edit, off);
            }
            Kind::Choice(list) => {
                let shown = list.iter().find(|c| c.1 == value).map_or(value.as_str(), |c| c.0).to_string();
                self.put(place(240, 0), Look::List(shown), Some(Act::Choose(slot.clone(), kind)), off);
            }
            Kind::Number(_) => self.put(place(110, 0), Look::Input(value), edit, off),
            _ => self.put(place(240, 0), Look::Input(value), edit, off),
        }
    }
    fn record_button(&mut self, r: Box4, slot: &Slot, off: bool) {
        let busy = self.ui.record.as_ref() == Some(slot);
        self.put(r, if busy { Look::Main("Press\u{2026}".into()) } else { Look::Button("Record".into()) }, Some(Act::Record(slot.clone())), off);
    }
    fn fields(&mut self, page: &Page) {
        for f in page.fields {
            self.heading(f.heading);
            self.field(&f.slot(), f.label, &with_scope(f), f.kind, !f.enabled(&self.ui.draft));
        }
    }
    fn buttons(&mut self, label: &str, help: &str, buttons: &[(&str, i32, Act, bool)]) {
        let all: i32 = buttons.iter().map(|b| b.1 + 8).sum::<i32>() - 8;
        let (mut right, top) = self.card(label, help, "", all, false);
        for (name, w, act, off) in buttons.iter().rev() {
            right -= d(*w);
            self.put((right, top, d(*w), d(LINE)), Look::Button(name.to_string()), Some(act.clone()), *off);
            right -= d(8);
        }
    }
    fn table(&mut self, t: &Table) {
        let rows = t.rows(&self.ui.draft);
        let columns = t.columns();
        let ends = if t.ordered() { 3 } else { 1 } * (LINE + 4) + if *t == Table::Library { 62 } else { 0 };
        let (pad, gap) = (d(10), d(8));
        let room = self.w - 2 * pad - d(ends) - gap * columns.len() as i32;
        let all: i32 = columns.iter().map(|c| c.2).sum();
        let mut x = self.x + pad;
        let places: Vec<(i32, i32)> = columns
            .iter()
            .map(|c| {
                let place = (x, room * c.2 / all);
                x += place.1 + gap;
                place
            })
            .collect();
        if !rows.is_empty() && columns.len() > 1 {
            for (c, p) in columns.iter().zip(&places) {
                self.put((p.0, self.y, p.1, d(18)), Look::Muted(c.0.into()), None, false);
            }
            self.y += d(20);
        }
        for (i, row) in rows.iter().enumerate() {
            let (h, top) = (d(LINE + 10), self.y + d(5));
            let card = self.items.len();
            self.put((self.x, self.y, self.w, h), Look::Card, None, false);
            let mut warn = String::new();
            for (n, ((_, kind, _), (x, w))) in columns.iter().zip(&places).enumerate() {
                let (x, w) = (*x, *w);
                let slot = Slot::Cell(t.clone(), i, n);
                let edit = Some(Act::Edit(slot.clone(), *kind));
                match kind {
                    Kind::Key => {
                        warn = self.also(&slot);
                        self.record_button((x + w - d(70), top, d(70), d(LINE)), &slot, false);
                        self.put((x, top, w - d(76), d(LINE)), Look::Input(readable(&row[n])), edit, false);
                    }
                    Kind::Color => {
                        self.put((x + w - d(22), top + d(2), d(22), d(22)), Look::Color(color_of(&row[n])), Some(Act::Pick(slot)), false);
                        self.put((x, top, w - d(28), d(LINE)), Look::Input(shown_color(&row[n])), edit, false);
                    }
                    Kind::Text if *t == Table::Library => self.put((x, top + d(4), w, d(20)), Look::Text(file_name(&row[n]).into()), None, false),
                    _ => self.put((x, top, w, d(LINE)), Look::Input(row[n].clone()), edit, false),
                }
            }
            let mut right = self.x + self.w - pad;
            let mut button = |list: &mut Vec<Item>, name: &str, w: i32, act: Act, off: bool| {
                right -= d(w);
                list.push(Item { r: (right, top, d(w), d(LINE)), look: Look::Button(name.into()), act: (!off).then_some(act), zone: Zone::Page, off });
                right -= d(4);
            };
            button(&mut self.items, "\u{2715}", LINE, Act::Remove(t.clone(), i), false);
            if t.ordered() {
                button(&mut self.items, "\u{2193}", LINE, Act::Move(t.clone(), i, 1), i + 1 == rows.len());
                button(&mut self.items, "\u{2191}", LINE, Act::Move(t.clone(), i, -1), i == 0);
            }
            if *t == Table::Library {
                button(&mut self.items, "Play", 56, Act::Play(i), false);
            }
            self.y += h;
            if !warn.is_empty() {
                let th = measure(&warn, fonts(SMALL), self.w - 2 * pad).1;
                self.put((self.x + pad, self.y - d(2), self.w - 2 * pad, th), Look::Warn(warn), None, false);
                self.items[card].r.3 += th + d(4);
                self.y += th + d(4);
            }
            self.y += d(4);
        }
        let name = match t {
            Table::Programs | Table::AppGroup(_) => "Add program\u{2026}",
            Table::Library => "Add sound\u{2026}",
            _ => "Add character\u{2026}",
        };
        self.y += d(4);
        self.put((self.x, self.y, d(140), d(LINE + 2)), Look::Button(name.into()), Some(Act::Add(t.clone())), false);
        self.y += d(LINE + 14);
    }
    fn group(&mut self, other: bool) {
        let s = &self.ui.draft;
        let names = s.keys(group_path(other));
        let g = self.ui.groups[other as usize].clone();
        let (right, top) = self.card("Group", "", "", 200 + 8 + 60 + 8 + 70, false);
        self.put((right - d(346), top, d(200), d(LINE)), Look::List(if names.is_empty() { "No group yet".into() } else { shown(&g) }), Some(Act::PickGroup(other)), names.is_empty());
        self.put((right - d(138), top, d(60), d(LINE)), Look::Button("New".into()), Some(Act::NewGroup(other)), false);
        self.put((right - d(70), top, d(70), d(LINE)), Look::Button("Delete".into()), Some(Act::DeleteGroup(other)), names.is_empty());
        if !names.contains(&g) {
            return;
        }
        let keys: &[(&str, &str)] = if other { &APP_GROUP_KEYS } else { &GROUP_KEYS };
        self.field(&if other { Slot::AppGroup(g.clone()) } else { Slot::Group(g.clone()) }, "Name", "", Kind::Title, false);
        for (k, name) in keys {
            let mut path = group_path(other).to_vec();
            path.extend([g.as_str(), k]);
            self.field(&Slot::path(&path), name, "", Kind::Key, false);
        }
        self.heading(if other { "Programs" } else { "Characters" });
        self.table(&if other { Table::AppGroup(g) } else { Table::Group(g) });
    }
    fn events(&mut self) {
        if self.ui.details {
            return self.event_details();
        }
        let s = &self.ui.draft;
        let mut x = self.x;
        for (name, w, act) in [("Edit\u{2026}", 66, Act::EditEvent), ("Color\u{2026}", 74, Act::EventColor), ("Sound\u{2026}", 80, Act::EventSound(self.ui.event)), ("Play", 60, Act::PlayEvent(self.ui.event))] {
            let off = matches!(act, Act::PlayEvent(e) if event(s, e, "sound").is_empty());
            self.put((x, self.y, d(w), d(LINE + 2)), Look::Button(name.into()), Some(act), off);
            x += d(w + 7);
        }
        self.y += d(LINE + 11);
        let starts = [10, 84, 306, 420, 532].map(|v| self.x + v * self.w / 610);
        let end = self.x + self.w;
        let width = |i: usize| starts.get(i + 1).copied().unwrap_or(end) - starts[i] - d(8);
        for (i, name) in ["On", "Event", "Color", "Sound", "Volume"].into_iter().enumerate() {
            self.put((starts[i], self.y + d(4), width(i), d(20)), Look::Heading(name.into()), None, false);
        }
        self.y += d(28);
        let rows: Vec<(bool, String, String, String)> = (0..EVENTS.len()).map(|e| (on(&event(s, e, "enabled").as_str().into()), event(s, e, "color"), event(s, e, "sound"), event(s, e, "soundVolume"))).collect();
        for (e, (enabled, color, sound, volume)) in rows.into_iter().enumerate() {
            let (y, h) = (self.y, d(29));
            self.put((self.x, y, self.w, h), Look::Row(e == self.ui.event), Some(Act::Event(e)), false);
            self.put((starts[0], y + d(5), d(38), d(19)), Look::Switch(enabled), Some(Act::Toggle(event_slot(e, "enabled"))), false);
            let mut cell = |i: usize, t: String, indent: i32| self.items.push(Item { r: (starts[i] + indent, y + d(5), width(i) - indent, d(20)), look: Look::Text(t), act: None, zone: Zone::Page, off: false });
            cell(1, EVENTS[e].1.into(), 0);
            cell(2, shown_color(&color), d(21));
            cell(3, if sound.is_empty() { "\u{2013}".into() } else { file_name(&sound).into() }, 0);
            cell(4, if sound.is_empty() { "\u{2013}".into() } else { format!("{volume}%") }, 0);
            self.put((starts[2], y + d(7), d(14), d(14)), Look::Color(color_of(&color)), None, false);
            self.y += h;
        }
        self.y += d(8);
        self.note("Double-click an event to change its conditions, color, sound and volume.", Look::Muted);
    }
    fn event_details(&mut self) {
        let e = self.ui.event;
        self.put((self.x, self.y, d(130), d(LINE + 2)), Look::Button("\u{2190} All alerts".into()), Some(Act::Back), false);
        self.y += d(LINE + 6);
        self.heading(EVENTS[e].1);
        self.field(&event_slot(e, "enabled"), "On", "", Kind::Switch, false);
        self.field(&event_slot(e, "color"), "Color", "For the border.", Kind::Color, false);
        let sound = event(&self.ui.draft, e, "sound");
        let (right, top) = self.card("Sound", &sound, "", 200 + 8 + 60, false);
        self.put((right - d(268), top, d(200), d(LINE)), Look::List(if sound.is_empty() { "No sound".into() } else { file_name(&sound).into() }), Some(Act::EventSound(e)), false);
        self.put((right - d(60), top, d(60), d(LINE)), Look::Button("Play".into()), Some(Act::PlayEvent(e)), sound.is_empty());
        let aloud = on(self.ui.draft.get(&["p", "Game Logs Monitoring", "speakAlerts"]));
        self.field(&event_slot(e, "soundVolume"), "Volume", "", Kind::Slider(0, 300), sound.is_empty() && !aloud);
        for (key, label, help) in [
            ("includeMisses", "Also for misses", "Shots that do no damage count too."),
            ("includeNeutralization", "Also for energy neutralizers", "Neutralizers and nosferatus on your ship count too."),
            ("ignoreSmartbombDamage", "Not for smartbombs", ""),
        ] {
            let path = [&EVENT_PATH[..], &[EVENTS[e].0, key]].concat();
            if !self.ui.draft.default_value(&path).is_null() {
                self.field(&event_slot(e, key), label, help, Kind::Switch, false);
            }
        }
        if e == crate::alerts::STOPPED {
            self.field(&Slot::path(&["p", "Game Logs Monitoring", "shootingInterval"]), "After this time without a shot", "", Kind::Int(100, 3_600_000, "ms"), false);
        }
    }
    fn more(&mut self, more: More) {
        match more {
            More::Nothing => {}
            More::Fleet(tab) => self.fleet(tab),
            More::Rows(table, heading) => {
                self.heading(heading);
                self.table(&table());
            }
            More::Positions => {
                self.heading("At once");
                self.buttons("Thumbnail positions", "Saves where the thumbnails are now.", &[("Save positions", 130, Act::Do(Order::SaveThumbs), false)]);
                self.buttons("Thumbnails outside of the screen", "For example after a monitor was removed. Their new places are saved.", &[("Bring back", 130, Act::Do(Order::Recover), false)]);
                self.buttons("Saved sizes", "All saved thumbnails get the start width and height. Counts after Apply.", &[("Reset sizes", 130, Act::Do(Order::ResetSizes), false)]);
            }
            More::Clients => {
                self.buttons("Client positions", "Saves where the clients are now.", &[("Save positions", 130, Act::Do(Order::SaveClients), false)]);
                self.heading("Characters that are never minimized");
                self.table(&Table::KeepShown);
            }
            More::Gestures => {
                self.y += d(6);
                let bits: Vec<String> = GESTURES.iter().map(|g| Slot::Gesture(g.0).read(&self.ui.draft)).collect();
                for (i, (action, _)) in GESTURES.iter().enumerate() {
                    let first = (0..i).find(|j| bits[*j] == bits[i] && bits[i] != "0");
                    let warn = first.map_or(String::new(), |j| format!("Does nothing: the same as \"{}\".", GESTURE_NAMES[j]));
                    let (right, top) = self.card(GESTURE_NAMES[i], "", &warn, 240, false);
                    let shown = GESTURE_CHOICES.iter().find(|c| c.1 == bits[i]).map_or("Off", |c| c.0);
                    self.put((right - d(240), top, d(240), d(LINE)), Look::List(shown.into()), Some(Act::Choose(Slot::Gesture(action), Kind::Choice(GESTURE_CHOICES))), false);
                }
            }
            More::Group => self.group(false),
            More::AppGroup => self.group(true),
            More::Events => self.events(),
            More::Sounds => {
                self.heading("Sound library");
                self.note("Sounds you can choose for the alerts.", Look::Muted);
                self.table(&Table::Library);
            }
            More::Profile => {
                let name = self.ui.draft.profile();
                let fixed = name == "Default";
                self.buttons("Profile", &format!("Shown now: {name}"), &[("New\u{2026}", 70, Act::NewProfile, false), ("Delete", 70, Act::DeleteProfile, fixed)]);
                self.field(&Slot::Profile, "Name", if fixed { "This profile always has the name Default." } else { "" }, Kind::Title, fixed);
                self.field(&Slot::path(&PROFILE_KEY), "Shortcut", "Makes this profile the active one.", Kind::Key, false);
            }
            More::Sharing => {
                let own = self.ui.draft.profile() != "Default";
                for new in [false, true] {
                    if !new && !own {
                        self.note("Default itself is shown now. Choose another profile at the top left to share its sections.", Look::Muted);
                        continue;
                    }
                    self.heading(&if new { "New profiles with default settings share".to_string() } else { format!("{} uses from Default", self.ui.draft.profile()) });
                    for (part, name, help) in PARTS {
                        self.field(&Slot::Share(new, part), name, help, Kind::Switch, false);
                    }
                }
            }
            More::Tray => {
                for (name, _) in tray::OPTIONAL.iter().filter(|o| !o.0.is_empty()) {
                    self.field(&Slot::path(&["p", "Tray Menu Settings", "TrayMenuShortcuts", name]), name, "", Kind::Switch, false);
                }
            }
        }
    }
    /// What is different from what one expects on this page.
    fn warnings(&mut self, page: &Page) {
        let shared: Vec<&str> = PARTS.iter().filter(|part| page.parts.contains(&part.0) && self.ui.draft.is_shared(part.0)).map(|part| part.1).collect();
        if !shared.is_empty() {
            self.note(&format!("Shared with the profile Default: {}. A change counts for every profile that shares this.", shared.join(", ")), Look::Warn);
        }
        if !on(self.ui.draft.get(&["p", "Game Logs Monitoring", "gameLogsMonitoringEnabled"])) {
            match page.name {
                "Alert behavior" | "Event alerts" | "DPS" => self.note("The game logs are not read, so nothing of this happens. Turn them on first, on the page Log sources.", Look::Warn),
                "Client list and alert history" => self.note("The game logs are not read, so there are no alerts for the history. Turn them on first, on the page Log sources.", Look::Warn),
                "Figures on the thumbnails" => self.note("The game logs are not read, so only the figures from Windows can be shown. Turn them on first, on the page Log sources.", Look::Warn),
                _ => {}
            }
        }
        if page.name == "Figures on the thumbnails" && !on(self.ui.draft.get(&["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"])) {
            self.note("The text on the thumbnails is turned off, and the figures with it. Turn it on first, on the page Appearance.", Look::Warn);
        }
    }
    /// Every setting and page with these words.
    fn found(&mut self) {
        let words: Vec<String> = self.ui.search.to_lowercase().split_whitespace().map(String::from).collect();
        let fits = |text: String| words.iter().all(|w| text.to_lowercase().contains(w));
        let start = self.y;
        for (i, p) in PAGES.iter().enumerate() {
            let more: Vec<&str> = match p.more {
                More::Events => EVENTS.iter().map(|e| e.1).collect(),
                More::Gestures => GESTURE_NAMES.to_vec(),
                More::Group => GROUP_KEYS.iter().map(|k| k.1).collect(),
                More::Sharing => PARTS.iter().map(|part| part.1).collect(),
                More::Tray => tray::OPTIONAL.iter().map(|o| o.0).collect(),
                _ => vec![],
            };
            let whole = fits(format!("{} {} {} {} {}", p.group, p.name, p.help, p.words, more.join(" ")));
            let fields: Vec<&Field> = p.fields.iter().filter(|f| fits(format!("{} {} {} {}", p.name, f.heading, f.label, f.help))).collect();
            if !whole && fields.is_empty() {
                continue;
            }
            self.heading(&format!("{}: {}", p.group, p.name));
            if !fields.is_empty() {
                self.warnings(p);
            }
            for f in fields {
                self.field(&f.slot(), f.label, &with_scope(f), f.kind, !f.enabled(&self.ui.draft));
            }
            if whole {
                self.buttons(p.name, "", &[("Open page", 110, Act::Page(i), false)]);
            }
        }
        if self.y == start {
            self.note("Nothing found.", Look::Muted);
        }
    }
}
fn with_scope(f: &Field) -> String {
    if f.path.starts_with("g/") && f.path != "g/SettingsTheme" && !f.path.starts_with("g/Fleet/") { format!("{} For all profiles.", f.help).trim().into() } else { f.help.into() }
}
fn group_path(other: bool) -> &'static [&'static str] {
    if other { &["p", "Non-EVE Applications", "NonEVEGroups"] } else { &["p", "Hotkey Groups"] }
}
fn event_slot(e: usize, key: &str) -> Slot {
    Slot::path(&[&EVENT_PATH[..], &[EVENTS[e].0, key]].concat())
}
fn event(s: &Settings, e: usize, key: &str) -> String {
    event_slot(e, key).read(s)
}
fn shown_color(v: &str) -> String {
    convert_to_hex(v).to_uppercase()
}
/// 0xRRGGBB of a colour text.
fn color_of(v: &str) -> Option<u32> {
    parse_color(v).map(|c| (c & 0xFF) << 16 | c & 0xFF00 | c >> 16)
}

impl Ui {
    fn dirty(&self) -> bool {
        self.sizes.as_ref() == Some(&self.draft.profile()) || !self.draft.same(&self.base)
    }
    fn size(&self) -> (i32, i32) {
        let mut r = RECT::default();
        // SAFETY: r is valid for writing
        unsafe { GetClientRect(self.h, &mut r) };
        (r.right, r.bottom)
    }
    /// The visible part of a zone.
    fn area(&self, zone: Zone) -> Box4 {
        let (w, h) = self.size();
        match zone {
            Zone::Fixed => (0, 0, w, h),
            Zone::Menu => (0, d(104), d(SIDE), h - d(104 + 52)),
            Zone::Page => (d(SIDE), d(56), w - d(SIDE), h - d(56 + 54)),
            Zone::Pool => (w - d(22 + fleet_pages::POOL), d(56), d(fleet_pages::POOL), h - d(56 + 54)),
        }
    }
    fn layout(&mut self) {
        for other in [false, true] {
            let names = self.draft.keys(group_path(other));
            if !names.contains(&self.groups[other as usize]) {
                self.groups[other as usize] = names.first().cloned().unwrap_or_default();
            }
        }
        let (w, h) = self.size();
        let mut items = vec![];
        let mut put = |r: Box4, look: Look, act: Option<Act>, zone: Zone| items.push(Item { r, look, act, zone, off: false });
        let (x, side) = (d(12), d(SIDE - 24));
        put((x, d(10), side, d(18)), Look::Muted("Profile".into()), None, Zone::Fixed);
        put((x, d(31), side, d(LINE)), Look::List(shown(&self.draft.profile())), Some(Act::PickProfile), Zone::Fixed);
        let search = Some(Act::Edit(Slot::Search, Kind::Search));
        put((x, d(66), side, d(LINE)), if self.search.is_empty() { Look::Hint("Search settings") } else { Look::Input(String::new()) }, search, Zone::Fixed);
        if !self.search.is_empty() {
            put((x + d(9), d(66), side - d(33), d(LINE)), Look::Line(self.search.clone()), None, Zone::Fixed);
            put((x + side - d(24), d(66), d(24), d(LINE)), Look::Muted(" \u{2715}".into()), Some(Act::ClearSearch), Zone::Fixed);
        }
        let area = self.area(Zone::Menu);
        let mut y = area.1 - self.menu.0;
        let mut group = "";
        for (i, p) in PAGES.iter().enumerate() {
            if p.group != group {
                group = p.group;
                put((x, y + d(3), side, d(19)), Look::MenuGroup(group), None, Zone::Menu);
                y += d(22);
            }
            put((x, y, side, d(19)), Look::MenuPage(p.name, i == self.page && self.search.is_empty()), Some(Act::Page(i)), Zone::Menu);
            y += d(19);
        }
        self.menu.1 = y + self.menu.0 - area.1;
        put((x, h - d(43), side, d(LINE + 3)), Look::Button(if self.sample.is_null() { "Test thumbnail" } else { "Close test thumbnail" }.into()), Some(Act::Test), Zone::Fixed);

        let page = &PAGES[self.page];
        let area = self.area(Zone::Page);
        let (x, width) = (area.0 + d(22), area.2 - d(44));
        let designing = matches!(page.more, More::Fleet(Tab::Layouts)) && self.fleet.design.is_some();
        let title = if !self.search.is_empty() { "Search" } else if designing { "Layout" } else { page.name }.to_string();
        put((x, d(14), width, d(34)), Look::Title(title), None, Zone::Fixed);
        let mut p = PageView { ui: self, items, keys: shortcuts(&self.draft), x, y: area.1 - self.scroll, w: width, zone: Zone::Page, pool: 0 };
        if p.ui.search.is_empty() {
            p.warnings(page);
            p.note(if designing { "" } else { page.help }, Look::Muted);
            if !matches!(page.more, More::Fleet(_)) {
                p.fields(page);
            }
            p.more(page.more);
        } else {
            p.found();
        }
        let height = p.y + self.scroll - area.1;
        let (mut items, pool) = (p.items, p.pool);
        for (zone, x, pos, height) in [(Zone::Menu, d(SIDE - 10), self.menu.0, self.menu.1), (Zone::Page, w - d(12), self.scroll, height), (Zone::Pool, w - d(22 + 10), self.fleet.pool.0, pool)] {
            let area = self.area(zone);
            // nothing can be seen while the window is minimized
            if height > area.3.max(0) {
                let bar = (area.3 * area.3 / height).max(d(30));
                let top = area.1 + (area.3 - bar) * pos.clamp(0, height - area.3) / (height - area.3);
                items.push(Item { r: (x, top, d(8), bar), look: Look::Bar, act: Some(Act::Scroll(zone)), zone, off: false });
            }
        }
        let dirty = self.dirty();
        let fleet = matches!(page.more, More::Fleet(_)) && self.search.is_empty();
        // the page Members has a list of its own after a login, often far below
        let seen = items.iter().any(|i| matches!(&i.look, Look::Heading(t) if t == fleet_pages::LOG) && (area.1..area.1 + area.3 - d(80)).contains(&i.r.1));
        let news = self.fleet.state.log.first().filter(|_| fleet && !seen);
        let status = if !self.note.is_empty() {
            Look::Warn(self.note.clone())
        } else if let Some(e) = news {
            if e.bad { Look::Warn(e.text.clone()) } else { Look::Muted(e.text.clone()) }
        } else {
            Look::Muted(if dirty { "Changes not applied yet".into() } else { String::new() })
        };
        let mut put = |r: Box4, look: Look, act: Option<Act>| items.push(Item { r, look, act: act.filter(|_| dirty), zone: Zone::Fixed, off: !dirty });
        put((x, h - d(46), width - d(190), d(36)), status, None);
        if dirty || !fleet {
            put((x + width - d(176), h - d(43), d(78), d(LINE + 3)), Look::Button("Discard".into()), Some(Act::Discard));
            put((x + width - d(90), h - d(43), d(90), d(LINE + 3)), Look::Main("Apply".into()), Some(Act::Apply));
        }
        self.items = items;
        (self.height, self.fleet.pool.1) = (height, pool);
        // after the page or the window has become shorter
        let before = (self.scroll, self.menu.0, self.fleet.pool.0);
        for zone in [Zone::Page, Zone::Menu, Zone::Pool] {
            self.scroll_by(zone, 0);
        }
        if before != (self.scroll, self.menu.0, self.fleet.pool.0) {
            self.layout();
        }
    }
    fn scroll_by(&mut self, zone: Zone, by: i32) {
        let room = self.area(zone).3;
        let (pos, height) = self.scrolled(zone);
        *pos = (*pos + by).clamp(0, (height - room).max(0));
    }
    /// Scroll position and height of what is in a zone.
    fn scrolled(&mut self, zone: Zone) -> (&mut i32, i32) {
        match zone {
            Zone::Menu => (&mut self.menu.0, self.menu.1),
            Zone::Pool => (&mut self.fleet.pool.0, self.fleet.pool.1),
            _ => (&mut self.scroll, self.height),
        }
    }
    fn hit(&self, p: (i32, i32)) -> Option<(Act, Box4)> {
        let i = self.items.iter().rev().find(|i| i.act.is_some() && inside(i.r, p) && inside(self.area(i.zone), p))?;
        Some((i.act.clone()?, i.r))
    }
    fn rect_of(&self, act: &Act) -> Option<(Box4, Zone)> {
        self.items.iter().find(|i| i.act.as_ref() == Some(act)).map(|i| (i.r, i.zone))
    }
    /// Scrolls until the item can be seen.
    fn reveal(&mut self, act: &Act) -> Option<Box4> {
        let (r, zone) = self.rect_of(act)?;
        let area = self.area(zone);
        let by = if r.1 < area.1 { r.1 - area.1 - d(8) } else { (r.1 + r.3 - area.1 - area.3 + d(8)).max(0) };
        if zone != Zone::Fixed && by != 0 {
            self.scroll_by(zone, by);
            self.layout();
        }
        self.rect_of(act).map(|r| r.0)
    }
    fn paint(&self, to: HDC) {
        let (w, h) = self.size();
        let Some(mut c) = Canvas::new(w, h) else { return };
        let p = palette(&self.draft);
        c.fill((0, 0, w, h), p.back);
        c.fill((0, 0, d(SIDE), h), p.side);
        let line = d(1) as f32;
        let single = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        let carried = match &self.drag {
            Some(Drag::Carry(load, _, at, true)) => Some((load, *at)),
            _ => None,
        };
        let target = carried.and_then(|(load, at)| fleet_pages::spot(self, load, at)).map(|s| Act::Fleet(Do::Spot(s)));
        for zone in [Zone::Menu, Zone::Page, Zone::Pool, Zone::Fixed] {
            let area = self.area(zone);
            c.clip(area);
            for i in self.items.iter().filter(|i| i.zone == zone && i.r.1 < area.1 + area.3 && i.r.1 + i.r.3 > area.1) {
                let r = i.r;
                let hot = i.act.is_some() && self.hover == i.act;
                let fg = if i.off { blend_half(p.muted, p.card) } else { p.text };
                let muted = if i.off { blend_half(p.muted, p.card) } else { p.muted };
                let inner = (r.0 + d(9), r.1, r.2 - d(18), r.3);
                let round = d(5) as f32;
                match &i.look {
                    Look::Title(t) => c.text(t, r, fonts(LARGE), fg, single),
                    Look::Heading(t) => c.text(t, r, fonts(BOLD), fg, single),
                    Look::Text(t) => c.text(t, r, fonts(NORMAL), fg, DT_WORDBREAK | DT_END_ELLIPSIS),
                    Look::Line(t) => c.text(t, r, fonts(NORMAL), fg, single),
                    Look::Small(t) => c.text(t, r, fonts(SMALL), muted, single),
                    Look::Side(t) => c.text(t, r, fonts(SMALL), muted, single | DT_RIGHT),
                    Look::Note(t) => c.text(t, r, fonts(SMALL), fg, DT_WORDBREAK),
                    Look::Muted(t) => c.text(t, r, fonts(SMALL), muted, if zone == Zone::Fixed { single } else { DT_WORDBREAK }),
                    Look::Warn(t) => c.text(t, r, fonts(SMALL), p.warn, DT_WORDBREAK),
                    Look::MenuGroup(t) => c.text(t, r, fonts(BOLD), fg, single),
                    Look::MenuPage(t, selected) => {
                        if *selected || hot {
                            c.rounded(r, d(4) as f32, Some(if *selected { p.selected } else { p.line }), None);
                        }
                        if *selected {
                            c.fill((r.0, r.1, d(3), r.3), p.accent);
                        }
                        c.text(t, (r.0 + d(17), r.1, r.2 - d(20), r.3), fonts(SMALL), if *selected { p.text } else { p.muted }, single);
                    }
                    Look::Card => c.rounded(r, d(6) as f32, Some(p.card), Some((p.line, line))),
                    Look::Row(selected) => {
                        c.fill(r, if *selected { p.selected } else { p.card });
                        c.fill((r.0, r.1 + r.3 - d(1), r.2, d(1)), p.line);
                    }
                    Look::Switch(on) => {
                        let (fill, knob) = match (*on, i.off) {
                            (true, false) => (p.accent, p.on_accent),
                            (true, true) => (p.edge, p.card),
                            _ => (p.input, p.muted),
                        };
                        c.rounded(r, r.3 as f32, Some(fill), Some((if *on { fill } else { p.edge }, line)));
                        let k = d(11);
                        c.rounded((if *on { r.0 + r.2 - k - d(5) } else { r.0 + d(5) }, r.1 + (r.3 - k) / 2, k, k), k as f32, Some(knob), None);
                    }
                    Look::Input(t) => {
                        c.rounded(r, round, Some(p.input), Some((if hot { p.muted } else { p.edge }, line)));
                        let lines = r.3 > d(40);
                        let place = if lines { (inner.0, r.1 + d(5), inner.2, r.3 - d(10)) } else { inner };
                        c.text(t, place, fonts(NORMAL), fg, if lines { DT_LEFT } else { single });
                    }
                    Look::Hint(t) => {
                        c.rounded(r, round, Some(p.input), Some((if hot { p.muted } else { p.edge }, line)));
                        c.text(t, inner, fonts(NORMAL), muted, single);
                    }
                    Look::List(t) => {
                        c.rounded(r, round, Some(p.input), Some((if hot { p.muted } else { p.edge }, line)));
                        c.text(t, (inner.0, r.1, inner.2 - d(14), r.3), fonts(NORMAL), fg, single);
                        c.text("\u{25BC}", (r.0 + r.2 - d(20), r.1, d(14), r.3), fonts(TINY), muted, single | DT_CENTER);
                    }
                    Look::Button(t) => {
                        c.rounded(r, round, Some(if hot { p.selected } else { p.button }), Some((p.edge, line)));
                        c.text(t, r, fonts(NORMAL), fg, single | DT_CENTER);
                    }
                    Look::Main(t) => {
                        c.rounded(r, round, Some(if i.off { p.line } else { p.accent }), None);
                        c.text(t, r, fonts(NORMAL), if i.off { p.muted } else { p.on_accent }, single | DT_CENTER);
                    }
                    Look::Danger(t) => {
                        c.rounded(r, round, Some(if i.off { p.line } else { p.danger }), hot.then_some((p.text, line)));
                        c.text(t, r, fonts(NORMAL), if i.off { p.muted } else { 0xFFFFFF }, single | DT_CENTER);
                    }
                    Look::Sign(t) => c.text(t, r, fonts(SIGN), if hot { p.text } else { muted }, single | DT_CENTER),
                    Look::Check(on) => {
                        c.rounded(r, d(3) as f32, Some(if *on { p.accent } else { p.input }), Some((if *on { p.accent } else { p.muted }, line)));
                        if *on {
                            c.text("\u{2713}", r, fonts(SMALL), p.on_accent, single | DT_CENTER);
                        }
                    }
                    Look::Pick(marked) => c.fill(r, if *marked { p.selected } else if hot { p.line } else { p.card }),
                    Look::Face(t) => {
                        c.rounded(r, r.3 as f32 / 2.0, Some(p.face), None);
                        c.text(t, r, fonts(FACE), 0xFFFFFF, single | DT_CENTER);
                    }
                    Look::Chip => c.rounded(r, r.3 as f32 / 2.0, Some(if hot { p.selected } else { p.button }), Some((p.line, line))),
                    Look::Pill(t, strong) => {
                        c.rounded(r, r.3 as f32 / 2.0, strong.then_some(p.accent), (!strong).then_some((p.line, line)));
                        c.text(t, r, fonts(SMALL), if *strong { p.on_accent } else { muted }, single | DT_CENTER);
                    }
                    Look::Tile => c.rounded(r, d(6) as f32, Some(if hot { p.selected } else { p.card }), Some((p.line, line))),
                    Look::Frame(on) => c.rounded(r, d(6) as f32, Some(p.back), Some((if *on { p.accent } else { p.line }, line))),
                    Look::Caret(open) => c.text(if *open { "\u{25BC}" } else { "\u{25B6}" }, r, fonts(TINY), muted, single),
                    Look::Spot => {}
                    Look::Color(color) => {
                        c.rounded(r, d(4) as f32, color.or(Some(p.input)), Some((p.edge, line)));
                        if color.is_none() {
                            c.text("?", r, fonts(NORMAL), p.warn, single | DT_CENTER);
                        }
                    }
                    Look::Slider(v) => {
                        let (x, y) = slider(r);
                        let knob = x + (r.2 - d(16)) as f32 as i32 * (v * 1000.0) as i32 / 1000;
                        let bar = |to: i32| (r.0 + d(2), y - d(2), to - r.0 - d(2), d(4));
                        c.rounded(bar(r.0 + r.2 - d(2)), d(2) as f32, Some(p.edge), None);
                        c.rounded(bar(knob), d(2) as f32, Some(if i.off { p.muted } else { p.accent }), None);
                        c.rounded((knob - d(8), y - d(8), d(16), d(16)), d(8) as f32, Some(if i.off { p.muted } else { p.accent }), None);
                    }
                    Look::Arrow(up) => c.text(if *up { "\u{25B2}" } else { "\u{25BC}" }, r, fonts(TINY), if hot { p.text } else { muted }, single | DT_CENTER),
                    Look::Bar => c.rounded(r, d(4) as f32, Some(if hot { p.muted } else { p.edge }), None),
                }
                if target.is_some() && i.act == target {
                    c.rounded(r, d(6) as f32, None, Some((p.accent, d(2) as f32)));
                }
                if self.keys && i.act.is_some() && self.focus == i.act {
                    c.rounded((r.0 - d(3), r.1 - d(3), r.2 + d(6), r.3 + d(6)), d(7) as f32, None, Some((p.accent, d(2) as f32)));
                }
            }
        }
        c.clip((0, 0, w, h));
        if let Some((load, at)) = carried {
            let name = fleet_pages::load_name(self, load);
            let r = (at.0 + d(10), at.1 + d(6), measure(&name, fonts(NORMAL), w).0 + d(24), d(25));
            c.rounded(r, r.3 as f32 / 2.0, Some(p.selected), Some((p.accent, line)));
            c.text(&name, r, fonts(NORMAL), p.text, single | DT_CENTER);
        }
        c.show(to);
    }
}
/// Smallest position of the knob and the middle of the bar.
fn slider(r: Box4) -> (i32, i32) {
    (r.0 + d(8), r.1 + r.3 / 2)
}
fn blend_half(a: u32, b: u32) -> u32 {
    (a >> 1 & 0x7F7F7F) + (b >> 1 & 0x7F7F7F)
}

// --- window ---

pub fn open() {
    let h = WINDOW.get();
    if !h.is_null() {
        return bring_up(h);
    }
    let Some(s) = app::with(|a| a.settings.clone()) else { return };
    register_class("LpsSettings", window_proc, null_mut());
    let fleet = View::new();
    // the fleet needs more room; without a login the settings come first
    let ready = !fleet.state.data.logins.is_empty();
    let page = if ready { 0 } else { PAGES.iter().position(|p| !matches!(p.more, More::Fleet(_))).unwrap_or(0) };
    // SAFETY: a new window of this thread
    unsafe {
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as _, 0);
        let mut r = RECT { left: 0, top: 0, right: d(if ready { 1180 } else { 880 }), bottom: d(930) };
        AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
        let (w, h) = ((r.right - r.left).min(area.right - area.left), (r.bottom - r.top).min(area.bottom - area.top));
        let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
        let h = CreateWindowExW(0, windows_sys::w!("LpsSettings"), windows_sys::w!("EVE-X-Preview - Settings"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, w, h, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        WINDOW.set(h);
        SETTINGS_WINDOW.store(h as isize, Relaxed);
        let new = Ui {
            h,
            base: s.clone(),
            draft: s,
            renamed: vec![],
            sizes: None,
            items: vec![],
            page,
            groups: Default::default(),
            event: 0,
            details: false,
            search: String::new(),
            scroll: 0,
            height: 0,
            menu: (0, 0),
            focus: None,
            next: None,
            keys: false,
            hover: None,
            edit: None,
            record: None,
            modifier: None,
            pressed: None,
            drag: None,
            note: String::new(),
            sample: null_mut(),
            clicked: (0, 0),
            fleet,
        };
        UI.with(|u| *u.borrow_mut() = Some(new));
        update();
    }
    bring_up(WINDOW.get());
}
fn bring_up(h: HWND) {
    // SAFETY: our own window
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        // not SW_SHOW: the first one of a program follows the shortcut it was started with, which can say "Minimized"
        SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(h);
    }
}
/// The settings window is in front of the thumbnails while it is used, and behind the window that is used next.
pub fn stay_in_front(thumbs: &[HWND], fg: HWND) {
    let h = WINDOW.get();
    if h.is_null() || fg.is_null() {
        return;
    }
    // SAFETY: state queries, then our own window is moved
    unsafe {
        let topmost = |h| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
        let (after, flags) = if fg == h || GetWindow(fg, GW_OWNER) == h {
            let Some(after) = panels::in_front_of(h, thumbs) else { return };
            (after, 0)
        } else if topmost(h) && process_of(fg) != process_of(h) {
            // a dialog lies in front of the window it belongs to
            let fg = std::iter::successors(Some(fg), |h| Some(GetWindow(*h, GW_OWNER)).filter(|o| IsWindowVisible(*o) != 0 && !is_desktop(*o))).last().unwrap_or(fg);
            // the desktop is used without being in front of anything
            (if topmost(fg) || is_desktop(fg) { HWND_NOTOPMOST } else { fg }, SWP_NOOWNERZORDER)
        } else {
            return;
        };
        SetWindowPos(h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | flags);
    }
}
/// Asks something, in front of the game. 0 = another question is still open.
fn question(text: &str, buttons: MESSAGEBOX_STYLE) -> i32 {
    thread_local!(static OPEN: Cell<bool> = const { Cell::new(false) });
    if OPEN.replace(true) {
        return 0;
    }
    let answer = message(WINDOW.get(), text, buttons | MB_ICONQUESTION | MB_TOPMOST);
    OPEN.set(false);
    answer
}
/// Closes the window. False = the user wants to go on.
pub fn close() -> bool {
    let h = WINDOW.get();
    if h.is_null() {
        return true;
    }
    if !end_edit(true) {
        // the window says what is wrong
        // SAFETY: our own window
        unsafe { SetForegroundWindow(h) };
        return false;
    }
    sync();
    if ui(|u| u.dirty()) == Some(true) {
        // SAFETY: our own window
        unsafe { SetForegroundWindow(h) };
        match question("Do you want to apply the changes in the settings?", MB_YESNOCANCEL) {
            IDYES => apply(),
            IDNO => {}
            _ => return false,
        }
    }
    if !fleet_pages::leave() {
        return false;
    }
    // SAFETY: our own window
    unsafe { DestroyWindow(h) };
    true
}
/// The settings of the program were changed somewhere else.
pub fn refresh() {
    if !WINDOW.get().is_null() {
        sync();
        update();
    }
}
/// There is something new about the fleet.
pub fn fleet_changed() {
    if ui(|u| {
        u.fleet.update(fleet::state());
        matches!(PAGES[u.page].more, More::Fleet(_)) && u.search.is_empty()
    }) == Some(true)
    {
        update();
    }
}
/// Takes over what the program itself has changed since the last time, for example saved positions.
fn sync() {
    if let Some(now) = app::with(|a| a.settings.clone()) {
        let new = ui(|u| {
            let new = !now.same(&u.base);
            if new {
                let (mut from, mut to) = (u.base.clone(), now.clone());
                for (old, new) in &u.renamed {
                    from.rename_profile(old, new);
                    to.rename_profile(old, new);
                }
                u.draft.take_changes(&from, &to);
                u.base = now;
            }
            new
        });
        if new == Some(true) {
            show_sample(false);
        }
    }
}
/// Shows the state again.
fn update() {
    let Some((h, dark, fleet, edit)) = ui(|u| {
        u.layout();
        // the input field goes with its place on the page
        let edit = u.edit.as_ref().map(|e| (e.h, e.kind, Act::Edit(e.slot.clone(), e.kind)));
        let edit = edit.map(|(h, kind, act)| (h, u.reveal(&act).map(|r| input_place(r, kind))));
        (u.h, is_dark(&u.draft) as i32, matches!(PAGES[u.page].more, More::Fleet(_)) && u.search.is_empty(), edit)
    }) else {
        return;
    };
    match edit {
        // SAFETY: our own window
        Some((e, Some(r))) => _ = unsafe { SetWindowPos(e, null_mut(), r.0, r.1, r.2, r.3, SWP_NOZORDER | SWP_NOACTIVATE) },
        Some((_, None)) => _ = end_edit(false),
        None => {}
    }
    // SAFETY: our own window; older Windows versions only refuse the attribute
    unsafe {
        fleet::watch(fleet && IsIconic(h) == 0);
        DwmSetWindowAttribute(h, 20, &dark as *const i32 as _, 4); // dark title bar
        InvalidateRect(h, null(), 0);
    }
}
/// Changes the draft.
fn change(f: impl FnOnce(&mut Ui)) {
    ui(|u| {
        u.note.clear();
        f(u);
    });
    update();
    show_sample(false);
}
fn write(slot: &Slot, kind: Kind, value: &str) {
    change(|u| slot.write(&mut u.draft, kind, value));
}
/// Shows the test thumbnail with the draft, if it is open or `toggle` opens it.
fn show_sample(toggle: bool) {
    let Some((h, old, draft)) = ui(|u| (u.h, std::mem::replace(&mut u.sample, null_mut()), u.draft.clone())) else { return };
    if old.is_null() == toggle {
        let new = app::sample(&draft, h);
        ui(|u| u.sample = new);
    }
    if !old.is_null() {
        // SAFETY: our own window
        unsafe { DestroyWindow(old) };
    }
}
fn apply() {
    sync();
    let Some((draft, renamed, sizes)) = ui(|u| {
        // rows that were never filled in
        for t in tables(&u.draft) {
            let mut rows = t.rows(&u.draft);
            let n = rows.len();
            rows.retain(|r| !r[0].trim().is_empty());
            if rows.len() < n {
                t.set_rows(&mut u.draft, &rows);
            }
        }
        u.note.clear();
        (u.draft.clone(), std::mem::take(&mut u.renamed), u.sizes.take() == Some(u.draft.profile()))
    }) else {
        return;
    };
    if let Some(now) = app::with(|a| {
        a.apply(draft, &renamed, sizes);
        a.settings.clone()
    }) {
        ui(|u| {
            u.draft = now.clone();
            u.base = now;
        });
    }
}

// --- text input ---

/// Where the text of an input field goes.
fn input_place(r: Box4, kind: Kind) -> Box4 {
    let end = if matches!(kind, Kind::Int(..) | Kind::Search) { d(24) } else { d(9) };
    let height = if kind == Kind::Lines { r.3 - d(10) } else { measure("Mg", fonts(NORMAL), 1000).1 };
    (r.0 + d(9), r.1 + (r.3 - height) / 2, r.2 - d(9) - end, height)
}
fn start_edit(slot: Slot, kind: Kind) {
    end_edit(true);
    let act = Act::Edit(slot.clone(), kind);
    let Some((parent, Some(r), value)) = ui(|u| {
        u.note.clear();
        u.focus = Some(act.clone());
        let value = match &slot {
            Slot::Search => u.search.clone(),
            Slot::Fleet(e) => u.fleet.text(e),
            s => s.read(&u.draft),
        };
        (u.h, u.reveal(&act), if kind == Kind::Color { shown_color(&value) } else { value })
    }) else {
        return;
    };
    let lines = kind == Kind::Lines;
    let style = if lines { WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32 } else { ES_AUTOHSCROLL as u32 };
    let r = input_place(r, kind);
    // SAFETY: a new child window; the text lives until the call returns
    let h = unsafe {
        let h = CreateWindowExW(0, windows_sys::w!("EDIT"), wide(&value.replace('\n', "\r\n")).as_ptr(), WS_CHILD | style, r.0, r.1, r.2, r.3, parent, 1 as _, GetModuleHandleW(null()), null());
        SendMessageW(h, WM_SETFONT, fonts(NORMAL) as usize, 0);
        SendMessageW(h, EM_SETSEL, if lines { usize::MAX } else { 0 }, -1);
        h
    };
    ui(|u| u.edit = Some(Editor { h, slot, kind, before: value }));
    update();
    // SAFETY: our own window
    unsafe {
        ShowWindow(h, SW_SHOW);
        SetFocus(h);
    }
}
/// Ends the input and stores the text. False = it was not right.
fn end_edit(keep: bool) -> bool {
    let Some(e) = ui(|u| u.edit.take()).flatten() else { return true };
    let value = window_text(e.h).replace('\r', "");
    // SAFETY: our own window
    unsafe { DestroyWindow(e.h) };
    if e.slot == Slot::Search {
        update();
        return true;
    }
    if let Slot::Fleet(entry) = &e.slot {
        let fine = fleet_pages::typed(entry, if keep { &value } else { &e.before });
        update();
        return fine;
    }
    let mut fine = true;
    let table = if let Slot::Cell(t, row, _) = &e.slot { ui(|u| (t.clone(), *row, t.rows(&u.draft))) } else { None };
    let typed = if e.kind == Kind::Name { clean_title(&value) } else { &value };
    if keep && matches!(e.slot, Slot::Cell(_, _, 0)) && typed.trim().is_empty() && !e.before.trim().is_empty() {
        // often only cleared to look up the spelling: the row must not go with its colors or shortcut
        ui(|u| u.note = "The name cannot be empty. The cross removes the row.".into());
    } else if keep && value.trim() != e.before.trim() {
        match ui(|u| e.slot.check(&u.draft, e.kind, &value)) {
            Some(Ok(mut v)) => {
                if e.kind == Kind::Name {
                    // upper and lower case as in EVE, from the clients that were seen; what was typed elsewhere can be wrong
                    // (not from `app`, which is busy when a click on a thumbnail ends the input)
                    let mut names: Vec<String> = lock(&CLIENTS).iter().map(|c| c.1.clone()).collect();
                    names.extend(ui(|u| ["Thumbnail Positions", "Client Possitions"].map(|k| u.draft.keys(&["p", k]))).into_iter().flatten().flatten());
                    if let Some(n) = names.into_iter().find(|n| n.to_lowercase() == v.to_lowercase()) {
                        v = n;
                    }
                }
                ui(|u| match &e.slot {
                    Slot::Group(old) | Slot::AppGroup(old) => {
                        u.groups[matches!(e.slot, Slot::AppGroup(_)) as usize].clone_from(&v);
                        for act in [&mut u.focus, &mut u.next].into_iter().flatten() {
                            act.group_renamed(matches!(e.slot, Slot::AppGroup(_)), old, &v);
                        }
                    }
                    Slot::Profile => {
                        u.renamed.push((u.draft.profile(), v.clone()));
                        u.sizes = u.sizes.take().map(|p| if p == u.draft.profile() { v.clone() } else { p });
                    }
                    _ => {}
                });
                write(&e.slot, e.kind, &v);
            }
            Some(Err(text)) => {
                fine = false;
                ui(|u| u.note = text);
            }
            None => {}
        }
    }
    // a new row without a name; a click on another part of this row says why it goes
    if let Slot::Cell(t, row, 0) = &e.slot
        && ui(|u| t.rows(&u.draft).get(*row).is_some_and(|r| r[0].trim().is_empty())) == Some(true)
    {
        ui(|u| {
            if u.next.as_mut().is_some_and(|a| !matches!(a, Act::Remove(..)) && a.row(t).is_some_and(|i| i == row)) {
                u.note = "A new row needs a name first.".into();
            }
        });
        remove(t, *row);
    }
    // the rows can have another place now
    if let Some((t, row, before)) = table {
        ui(|u| {
            let after = t.rows(&u.draft);
            for act in [&mut u.focus, &mut u.next] {
                let Some(i) = act.as_mut().and_then(|a| a.row(&t)) else { continue };
                let place = if *i != row {
                    (0..after.len()).filter(|n| before.get(*i) == after.get(*n)).min_by_key(|n| n.abs_diff(*i))
                } else if before == after {
                    Some(row)
                } else if after.len() < before.len() {
                    None
                } else {
                    after.iter().position(|r| !before.contains(r)).or(Some(row))
                };
                match place {
                    Some(n) => *i = n,
                    None => *act = None,
                }
            }
        });
    }
    update();
    fine
}
fn remove(t: &Table, row: usize) {
    ui(|u| {
        let mut rows = t.rows(&u.draft);
        if row < rows.len() {
            rows.remove(row);
            t.set_rows(&mut u.draft, &rows);
        }
    });
}
fn stop_record() {
    RECORDING.store(false, Relaxed);
    if ui(|u| {
        u.modifier = None;
        u.record.take().is_some()
    }) == Some(true)
    {
        update();
    }
}
/// A key or button was pressed while recording.
fn recorded(key: String) {
    let Some(slot) = ui(|u| u.record.clone()).flatten() else { return };
    // SAFETY: plain call
    let held = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    let mut text = String::new();
    for (keys, sign) in [([VK_CONTROL; 2], '^'), ([VK_MENU; 2], '!'), ([VK_SHIFT; 2], '+'), ([VK_LWIN, VK_RWIN], '#')] {
        if keys.into_iter().any(held) {
            text.push(sign);
        }
    }
    stop_record();
    write(&slot, Kind::Key, &(text + &key));
}
/// In a key message: the key was down already.
const REPEAT: isize = 1 << 30;
/// A key message while recording.
fn record_key(m: u32, w: usize, l: isize) {
    let ext = l >> 24 & 1 == 1;
    let sc = (l >> 16 & 0xFF) as u32;
    let vk = match w as u16 {
        // SAFETY: plain lookup
        // (a Chinese or Japanese input method hides the key behind VK_PROCESSKEY)
        VK_SHIFT | VK_PROCESSKEY => unsafe { MapVirtualKeyW(if ext { 0xE000 | sc } else { sc }, MAPVK_VSC_TO_VK_EX) as u16 },
        VK_CONTROL => if ext { VK_RCONTROL } else { VK_LCONTROL },
        VK_MENU => if ext { VK_RMENU } else { VK_LMENU },
        vk => vk,
    };
    let modifier = matches!(vk, VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN);
    let down = matches!(m, WM_KEYDOWN | WM_SYSKEYDOWN);
    if down && l & REPEAT != 0 {
        return;
    }
    if modifier && down {
        ui(|u| u.modifier = Some(vk));
    } else if modifier {
        // alone: pressed and let go without another key
        if ui(|u| u.modifier == Some(vk)) == Some(true)
            && let Some(slot) = ui(|u| u.record.clone()).flatten()
        {
            stop_record();
            write(&slot, Kind::Key, &key_name(vk, ext));
        }
    } else if (down || vk == VK_SNAPSHOT) && !matches!(vk, 0 | 0xFF) {
        // (Fn and other keys of laptops have no code of their own and come as 0xFF)
        // Windows only tells when Print Screen is let go
        recorded(key_name(vk, ext));
        // SAFETY: takes the text of the key out of the queue, or Alt+Space would open the menu of the window
        unsafe { PeekMessageW(&mut std::mem::zeroed(), WINDOW.get(), WM_SYSCHAR, WM_SYSCHAR, PM_REMOVE) };
    }
}

// --- actions ---

/// The place in a mouse message.
fn point(l: isize) -> (i32, i32) {
    ((l & 0xFFFF) as i16 as i32, (l >> 16 & 0xFFFF) as i16 as i32)
}
/// Shows a menu below an item. Returns the place of the chosen entry; "" = a line.
fn popup(r: Box4, entries: &[String], checked: Option<usize>) -> Option<usize> {
    let h = WINDOW.get();
    let mut p = POINT { x: r.0, y: r.1 + r.3 };
    // SAFETY: the menu is destroyed at the end, texts live until the calls return
    let id = unsafe {
        ClientToScreen(h, &mut p);
        let m = CreatePopupMenu();
        for (i, e) in entries.iter().enumerate() {
            let flags = if e.is_empty() { MF_SEPARATOR } else if checked == Some(i) { MF_CHECKED } else { 0 };
            AppendMenuW(m, flags, i + 1, wide(&e.replace('&', "&&")).as_ptr());
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTBUTTON, p.x, p.y, 0, h, null());
        DestroyMenu(m);
        // a click on the button of an open menu only closes it, and does not open it again
        let mut msg = std::mem::zeroed::<MSG>();
        if PeekMessageW(&mut msg, h, WM_LBUTTONDOWN, WM_LBUTTONDOWN, PM_NOREMOVE) != 0 && inside(r, point(msg.lParam)) {
            PeekMessageW(&mut msg, h, WM_LBUTTONDOWN, WM_LBUTTONDOWN, PM_REMOVE);
        }
        id
    };
    (id as usize).checked_sub(1)
}
/// The answer of a dialog. It counts only while the window still shows the profile it was asked for.
fn ask<T>(dialog: impl FnOnce() -> Option<T>) -> Option<T> {
    let before = ui(|u| u.draft.profile())?;
    let answer = dialog()?;
    ui(|u| {
        let same = u.draft.profile() == before;
        if !same {
            u.note = "The profile has changed meanwhile, so the choice was not used.".into();
        }
        same
    })?
    .then_some(answer)
}
fn choose_color(now: &str) -> Option<String> {
    thread_local!(static OWN: RefCell<[COLORREF; 16]> = const { RefCell::new([0xFFFFFF; 16]) });
    let mut own = OWN.with_borrow(|o| *o);
    // SAFETY: the structure and the list live until the call returns
    let color = unsafe {
        let mut c: CHOOSECOLORW = std::mem::zeroed();
        c.lStructSize = size_of::<CHOOSECOLORW>() as u32;
        c.hwndOwner = WINDOW.get();
        c.rgbResult = parse_color(now).unwrap_or(0);
        c.lpCustColors = own.as_mut_ptr();
        c.Flags = CC_FULLOPEN | CC_RGBINIT;
        (ChooseColorW(&mut c) != 0).then_some(c.rgbResult)
    };
    OWN.set(own);
    color.map(|c| format!("{:02X}{:02X}{:02X}", c & 0xFF, c >> 8 & 0xFF, c >> 16))
}
fn choose_font(now: &str) -> Option<String> {
    // SAFETY: the structures live until the call returns
    unsafe {
        let mut f: LOGFONTW = std::mem::zeroed();
        f.lfHeight = -d(16);
        f.lfCharSet = DEFAULT_CHARSET;
        for (to, from) in f.lfFaceName.iter_mut().take(31).zip(now.encode_utf16()) {
            *to = from;
        }
        let mut c: CHOOSEFONTW = std::mem::zeroed();
        c.lStructSize = size_of::<CHOOSEFONTW>() as u32;
        c.hwndOwner = WINDOW.get();
        c.lpLogFont = &mut f;
        c.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOSCRIPTSEL | CF_NOSTYLESEL | CF_NOSIZESEL | CF_NOVERTFONTS;
        if ChooseFontW(&mut c) == 0 {
            return None;
        }
        let len = f.lfFaceName.iter().position(|c| *c == 0).unwrap_or(32);
        Some(String::from_utf16_lossy(&f.lfFaceName[..len]))
    }
}
fn choose_sound() -> Option<String> {
    pick_file(WINDOW.get(), "Sounds\0*.wav;*.mp3;*.m4a;*.aac;*.wma;*.flac;*.ogg\0All files\0*.*\0", "Choose a sound").map(|p| p.to_string_lossy().into_owned())
}
fn play(path: &str, event_volume: i32) {
    let Some((master, own)) = ui(|u| {
        let own = Table::Library.rows(&u.draft).into_iter().find(|r| r[0].to_lowercase() == path.to_lowercase()).and_then(|r| r[1].parse().ok());
        (int(u.draft.get(&["g", "MasterSoundVolume"])).unwrap_or(100), own.unwrap_or(100))
    }) else {
        return;
    };
    sound::stop_test();
    if std::path::Path::new(path).is_file() {
        sound::play_test(path, sound::volume(master, own, event_volume));
    } else {
        ui(|u| u.note = format!("The file {path} is not there."));
    }
}
/// "Name", "Name 2" and so on: the first one that is free.
fn free_name(name: &str, taken: &[String]) -> String {
    (1..).map(|i| if i == 1 { name.to_string() } else { format!("{name} {i}") }).find(|n| !taken.contains(n)).unwrap_or_default()
}
/// Characters for the menu of "Add character": logged in, and known from other settings.
fn known_names(s: &Settings) -> [Vec<String>; 2] {
    let mut here = app::with(|a| a.names()).unwrap_or_default();
    let mut known: Vec<String> = tables(s).iter().filter(|t| t.columns()[0].1 == Kind::Name).flat_map(|t| t.rows(s)).map(|r| r[0].clone()).collect();
    known.extend(s.keys(&["p", "Client Possitions"]));
    known.retain(|n| !n.is_empty() && n != LOGIN_SCREENS && !here.contains(n) && !n.starts_with("Example "));
    for list in [&mut here, &mut known] {
        list.sort();
        list.dedup();
    }
    [here, known]
}
fn add(t: &Table, r: Box4) {
    let Some(draft) = ui(|u| u.draft.clone()) else { return };
    let (mut entries, mut values): (Vec<String>, Vec<[String; 2]>) = (vec![], vec![]);
    let mut entry = |text: String, a: &str, title: &str| {
        entries.push(text);
        values.push([a.into(), title.into()]);
    };
    match t {
        Table::Library => {
            if let Some(f) = choose_sound() {
                change(|u| _ = t.add(&mut u.draft, &f, ""));
            }
            return;
        }
        Table::Programs | Table::AppGroup(_) => {
            let mut windows: Vec<(String, String)> = program_windows().into_iter().map(|(_, e, t)| (e, t)).filter(|w| w.0 != game_exe()).collect();
            windows.sort();
            windows.dedup();
            for (exe, title) in windows {
                let short: String = title.chars().take(60).collect();
                entry(format!("{exe}: {short}"), &exe, &title);
            }
        }
        _ => {
            let have: Vec<String> = t.rows(&draft).into_iter().map(|r| r[0].to_lowercase()).collect();
            if *t == Table::Hidden && !have.iter().any(|n| n == LOGIN_SCREENS) {
                entry(LOGIN_SCREENS.into(), LOGIN_SCREENS, "");
            }
            for (i, list) in known_names(&draft).into_iter().enumerate() {
                if i == 1 {
                    entry(String::new(), "", "");
                }
                for n in list.iter().filter(|n| *t == Table::Keys || !have.contains(&n.to_lowercase())) {
                    entry(n.clone(), n, "");
                }
            }
        }
    }
    let typed = if matches!(t, Table::Programs | Table::AppGroup(_)) { "Other program\u{2026}" } else { "Other name, spelled as in EVE\u{2026}" };
    entry(String::new(), "", "");
    entry(typed.into(), "", "");
    // no line at the start, and not two of them
    let mut i = 0;
    while i < entries.len() {
        if entries[i].is_empty() && (i == 0 || entries[i - 1].is_empty()) {
            entries.remove(i);
            values.remove(i);
        } else {
            i += 1;
        }
    }
    let Some(i) = (if entries.len() == 1 { Some(0) } else { popup(r, &entries, None) }) else { return };
    let [first, title] = &values[i];
    // the title only tells a second window of the same program apart
    let second = !title.is_empty() && t.rows(&draft).iter().any(|r| r[0].to_lowercase() == first.to_lowercase() && r[1].is_empty());
    let row = ui(|u| t.add(&mut u.draft, first, if second { title } else { "" })).unwrap_or(0);
    update();
    if first.is_empty() {
        start_edit(Slot::Cell(t.clone(), row, 0), t.columns()[0].1);
    } else {
        let last = t.columns().len() - 1;
        ui(|u| u.reveal(&Act::Edit(Slot::Cell(t.clone(), row, last), t.columns()[last].1)));
        change(|u| {
            if second {
                u.note = "Shorten the window title to a part that always stays, or the window is lost when its title changes.".into();
            }
        });
    }
}
fn event_sound(e: usize, r: Box4) {
    let Some((library, now)) = ui(|u| (u.draft.list(&["g", "SoundLibrary"]), event(&u.draft, e, "sound"))) else { return };
    let mut entries = vec!["No sound".to_string()];
    entries.extend(library.iter().map(|f| file_name(f).to_string()));
    entries.extend([String::new(), "Choose a file\u{2026}".into()]);
    let checked = if now.is_empty() { Some(0) } else { library.iter().position(|f| f.to_lowercase() == now.to_lowercase()).map(|i| i + 1) };
    let file = match popup(r, &entries, checked) {
        Some(0) => String::new(),
        Some(i) if i <= library.len() => library[i - 1].clone(),
        Some(_) => {
            let Some(f) = ask(choose_sound) else { return };
            ui(|u| Table::Library.add(&mut u.draft, &f, ""));
            f
        }
        None => return,
    };
    write(&event_slot(e, "sound"), Kind::Text, &file);
}
fn slide(slot: &Slot, kind: Kind, r: Box4, x: i32) {
    if let Kind::Slider(min, max) = kind {
        let width = (r.2 - d(16)).max(1);
        let v = min + ((x - slider(r).0).clamp(0, width) * (max - min) + width / 2) / width;
        if ui(|u| slot.read(&u.draft)) != Some(v.to_string()) {
            write(slot, kind, &v.to_string());
        }
    }
}
fn step(slot: &Slot, kind: Kind, by: i32) {
    if let Kind::Int(min, max, _) | Kind::Slider(min, max) = kind {
        let now = ui(|u| slot.read(&u.draft)).and_then(|v| whole(&v)).unwrap_or(min);
        write(slot, kind, &(now + by).clamp(min, max).to_string());
    }
}
fn run(act: Act, r: Box4) {
    stop_record();
    sync();
    ui(|u| u.note.clear());
    match act {
        Act::Page(i) => {
            if !fleet_pages::leave() {
                return;
            }
            ui(|u| {
                u.search.clear();
                (u.page, u.scroll, u.details) = (i, 0, false);
            });
        }
        Act::PickProfile => {
            let Some((names, now)) = ui(|u| (u.draft.profiles(), u.draft.profile())) else { return };
            if let Some(i) = popup(r, &names.iter().map(|n| shown(n)).collect::<Vec<_>>(), names.iter().position(|n| *n == now)) {
                change(|u| u.draft.set(&["g", "LastUsedProfile"], names[i].as_str().into()));
            }
        }
        Act::NewProfile => {
            let Some(copy) = popup(r, &["Copy of this profile".into(), "With default settings".into()], None) else { return };
            change(|u| {
                let name = free_name("New profile", &u.draft.profiles());
                u.draft.new_profile(&name, copy == 0);
            });
            start_edit(Slot::Profile, Kind::Title);
            return;
        }
        Act::DeleteProfile => change(|u| {
            let name = u.draft.profile();
            u.draft.delete_profile(&name);
        }),
        Act::PickGroup(other) => {
            let Some((names, now)) = ui(|u| (u.draft.keys(group_path(other)), u.groups[other as usize].clone())) else { return };
            if let Some(i) = popup(r, &names.iter().map(|n| shown(n)).collect::<Vec<_>>(), names.iter().position(|n| *n == now)) {
                ui(|u| u.groups[other as usize].clone_from(&names[i]));
            }
        }
        Act::NewGroup(other) => {
            let Some(name) = ui(|u| {
                let name = free_name("New group", &u.draft.keys(group_path(other)));
                let empty = if other { json!({"exe": [], "title": [], "fkey": "", "bkey": ""}) } else { json!({"Characters": [], "ForwardsHotkey": "", "BackwardsHotkey": "", "FirstCharHotkey": ""}) };
                let mut path = group_path(other).to_vec();
                path.push(&name);
                u.draft.set(&path, empty);
                u.groups[other as usize].clone_from(&name);
                name
            }) else {
                return;
            };
            update();
            start_edit(if other { Slot::AppGroup(name) } else { Slot::Group(name) }, Kind::Title);
            return;
        }
        Act::DeleteGroup(other) => change(|u| {
            let name = u.groups[other as usize].clone();
            u.draft.remove(group_path(other), &name);
        }),
        Act::Toggle(slot) => {
            let now = ui(|u| on(&slot.read(&u.draft).as_str().into())) == Some(true);
            write(&slot, Kind::Switch, if now { "0" } else { "1" });
            // the buttons above the list of alerts are for this one now
            if let Some(e) = (0..EVENTS.len()).find(|e| event_slot(*e, "enabled") == slot) {
                ui(|u| u.event = e);
            }
        }
        Act::Edit(slot, kind) => return start_edit(slot, kind),
        Act::Step(slot, kind, by) => step(&slot, kind, by),
        Act::Fleet(act) => return fleet_pages::run_fleet(act, r),
        Act::Slide(..) | Act::Scroll(_) => {}
        Act::Choose(slot, kind) => {
            let Kind::Choice(list) = kind else { return };
            let now = ui(|u| slot.read(&u.draft)).unwrap_or_default();
            let entries: Vec<String> = list.iter().map(|c| c.0.to_string()).collect();
            if let Some(i) = popup(r, &entries, list.iter().position(|c| c.1 == now)) {
                write(&slot, kind, list[i].1);
            }
        }
        Act::Pick(slot) => {
            let now = ui(|u| slot.read(&u.draft)).unwrap_or_default();
            if let Some(c) = ask(|| choose_color(&now)) {
                write(&slot, Kind::Color, &c);
            }
        }
        Act::Font(slot) => {
            let now = ui(|u| slot.read(&u.draft)).unwrap_or_default();
            if let Some(f) = ask(|| choose_font(&now)) {
                write(&slot, Kind::Font, &f);
            }
        }
        Act::Folder(slot) => {
            if let Some(f) = ask(|| pick_folder(WINDOW.get())) {
                write(&slot, Kind::Folder, &f);
            }
        }
        Act::Record(slot) => {
            ui(|u| u.record = Some(slot));
            RECORDING.store(true, Relaxed);
        }
        Act::Clear(slot) => write(&slot, Kind::Key, ""),
        Act::Add(t) => return add(&t, r),
        Act::Move(t, i, by) => change(|u| {
            let mut rows = t.rows(&u.draft);
            let to = i as i32 + by;
            if i < rows.len() && (0..rows.len() as i32).contains(&to) {
                rows.swap(i, to as usize);
                t.set_rows(&mut u.draft, &rows);
                // the keyboard stays on the row
                u.focus = Some(Act::Move(t, to as usize, by));
            }
        }),
        Act::Remove(t, i) => {
            remove(&t, i);
            change(|_| {});
        }
        Act::Event(i) => {
            // SAFETY: plain calls
            let (now, double) = unsafe { (GetMessageTime() as u32, GetDoubleClickTime()) };
            ui(|u| {
                u.details = u.clicked.0 == i && now.wrapping_sub(u.clicked.1) <= double;
                u.event = i;
                u.clicked = if u.details { (0, 0) } else { (i, now) };
                if u.details {
                    u.scroll = 0;
                }
            });
        }
        Act::EditEvent => _ = ui(|u| (u.details, u.scroll) = (true, 0)),
        Act::Back => _ = ui(|u| (u.details, u.scroll) = (false, 0)),
        Act::EventColor => {
            let Some((slot, now)) = ui(|u| (event_slot(u.event, "color"), event(&u.draft, u.event, "color"))) else { return };
            if let Some(c) = ask(|| choose_color(&now)) {
                write(&slot, Kind::Color, &c);
            }
        }
        Act::EventSound(e) => event_sound(e, r),
        Act::PlayEvent(e) => {
            if let Some((file, volume)) = ui(|u| (event(&u.draft, e, "sound"), event(&u.draft, e, "soundVolume"))) {
                play(&file, volume.parse().unwrap_or(100));
            }
        }
        Act::Play(i) => {
            if let Some(Some(file)) = ui(|u| u.draft.list(&["g", "SoundLibrary"]).get(i).cloned()) {
                play(&file, 100);
            }
        }
        Act::Do(order) => {
            let other = ui(|u| u.draft.profile() != u.base.profile() || u.base.replaced(&u.renamed)) == Some(true);
            let done = match order {
                Order::SaveThumbs | Order::SaveClients | Order::Recover if other => Some("Click Apply first: this profile is not in use yet.".into()),
                Order::SaveThumbs => app::with(|a| a.save_thumb_positions()).map(|_| "The thumbnail positions are saved.".to_string()),
                Order::SaveClients => app::with(|a| a.save_client_positions()).map(|_| "The client positions are saved.".to_string()),
                Order::Recover => app::with(|a| a.recover()).map(|n| if n == 0 { "No thumbnail is outside the screens.".into() } else { format!("Thumbnails brought back: {n}.") }),
                Order::ResetSizes => {
                    change(|u| {
                        u.sizes = Some(u.draft.profile());
                        let size = ["width", "height"].map(|k| u.draft.get(&["g", "ThumbnailStartLocation", k]).clone());
                        for name in u.draft.keys(&["p", "Thumbnail Positions"]) {
                            for (k, v) in ["width", "height"].into_iter().zip(&size) {
                                u.draft.set(&["p", "Thumbnail Positions", &name, k], v.clone());
                            }
                        }
                    });
                    None
                }
            };
            sync();
            ui(|u| u.note = done.unwrap_or_default());
        }
        Act::ClearSearch => _ = ui(|u| (u.scroll, _) = (0, u.search.clear())),
        Act::Test => show_sample(true),
        Act::Discard => change(|u| {
            u.draft = u.base.clone();
            u.renamed.clear();
            u.sizes = None;
        }),
        Act::Apply => {
            apply();
            show_sample(false);
        }
    }
    update();
}
/// Moves the keyboard to the next or the previous item.
fn next_item(back: bool) {
    let act = ui(|u| {
        let mut all: Vec<&Act> = vec![];
        for act in u.items.iter().filter_map(|i| i.act.as_ref()).filter(|a| !matches!(a, Act::Step(..) | Act::Scroll(_) | Act::ClearSearch) && !fleet_pages::only_for_drops(a)) {
            // the same thing at two places counts once
            if !all.contains(&act) {
                all.push(act);
            }
        }
        let now = u.focus.as_ref().and_then(|f| all.iter().position(|a| *a == f));
        let next = match (now, back) {
            (Some(i), false) => (i + 1) % all.len(),
            (Some(i), true) => (i + all.len() - 1) % all.len(),
            (None, false) => 0,
            (None, true) => all.len() - 1,
        };
        let act = all[next].clone();
        (u.focus, u.keys) = (Some(act.clone()), true);
        u.reveal(&act);
        act
    });
    update();
    if let Some(Act::Edit(slot, kind)) = act {
        start_edit(slot, kind);
    }
}
fn key(vk: u16) {
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    let focus = ui(|u| u.focus.clone().and_then(|f| u.rect_of(&f).map(|r| (f, r.0)))).flatten();
    let page = ui(|u| u.area(Zone::Page).3).unwrap_or(0);
    let scroll = |by: i32| {
        ui(|u| u.scroll_by(Zone::Page, by));
        update();
    };
    match (vk, focus) {
        (VK_TAB, _) => next_item(unsafe { GetKeyState(VK_SHIFT as i32) } < 0),
        (VK_SPACE | VK_RETURN, Some((act, r))) => run(act, r),
        (VK_LEFT | VK_RIGHT, Some((Act::Slide(slot, kind), _))) => step(&slot, kind, if vk == VK_LEFT { -1 } else { 1 }),
        (VK_UP, _) => scroll(-d(50)),
        (VK_DOWN, _) => scroll(d(50)),
        (VK_PRIOR, _) => scroll(-page),
        (VK_NEXT, _) => scroll(page),
        (VK_HOME, _) => scroll(i32::MIN / 2),
        (VK_END, _) => scroll(i32::MAX / 2),
        // lets go of what is carried
        (VK_ESCAPE, _) => _ = unsafe { ReleaseCapture() },
        (VK_F, _) if ctrl => start_edit(Slot::Search, Kind::Search),
        _ => {}
    }
}
/// More than the hand moves during a click.
fn away(from: (i32, i32), to: (i32, i32)) -> bool {
    (to.0 - from.0).abs().max((to.1 - from.1).abs()) > d(4)
}
fn double_click() -> Duration {
    // SAFETY: state query
    Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}
/// Keys in the input field that mean something for the whole window.
pub fn is_dialog_message(msg: &MSG) -> bool {
    // the second press of a double click: the first one has opened the field and selected its text
    if msg.message == WM_LBUTTONDOWN
        && ui(|u| u.edit.as_ref().is_some_and(|e| e.h == msg.hwnd && e.kind != Kind::Lines) && u.pressed.take().is_some_and(|l| l.0.elapsed() < double_click())) == Some(true)
    {
        // SAFETY: our own window
        unsafe { SendMessageW(msg.hwnd, EM_SETSEL, 0, -1) };
        return true;
    }
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let Some(Some((slot, kind))) = ui(|u| u.edit.as_ref().filter(|e| e.h == msg.hwnd).map(|e| (e.slot.clone(), e.kind))) else { return false };
    let focus = || _ = unsafe { SetFocus(WINDOW.get()) };
    match msg.wParam as u16 {
        VK_RETURN if kind != Kind::Lines => {
            let fine = end_edit(true);
            focus();
            if let (true, Slot::Fleet(e)) = (fine, &slot) {
                fleet_pages::entered(e);
            }
        }
        VK_ESCAPE => {
            end_edit(false);
            if slot == Slot::Search {
                run(Act::ClearSearch, (0, 0, 0, 0));
            }
            focus();
        }
        VK_TAB => {
            let fine = end_edit(true);
            focus();
            if !fine {
                return true;
            }
            next_item(unsafe { GetKeyState(VK_SHIFT as i32) } < 0);
        }
        k @ (VK_UP | VK_DOWN) if matches!(kind, Kind::Int(..) | Kind::Slider(..)) => {
            if !end_edit(true) {
                focus();
                return true;
            }
            step(&slot, kind, if k == VK_UP { 1 } else { -1 });
            start_edit(slot, kind);
        }
        _ => return false,
    }
    true
}
fn mouse_down(p: (i32, i32)) {
    // the edge of the field that is open, which is a bit larger than its text
    let own = ui(|u| u.edit.as_ref().filter(|e| u.hit(p).is_some_and(|h| h.0 == Act::Edit(e.slot.clone(), e.kind))).map(|e| e.h)).flatten();
    if let Some(h) = own {
        // SAFETY: our own window
        unsafe { SetFocus(h) };
        return;
    }
    let Some((hit, waits)) = ui(|u| {
        u.keys = false;
        (u.hit(p), u.items.iter().any(|i| i.off && i.zone == Zone::Fixed && inside(i.r, p)))
    }) else { return };
    let pressed = hit.as_ref().map(|h| h.1);
    // the text that is being changed is finished first
    ui(|u| u.next = hit.map(|h| h.0));
    let fine = end_edit(true);
    let hit = ui(|u| {
        // the text was the first change, only now there is something to apply
        u.next.take().or_else(|| u.hit(p).map(|h| h.0).filter(|a| waits && matches!(a, Act::Apply | Act::Discard)))
    }).flatten();
    // SAFETY: our own window
    unsafe { SetFocus(WINDOW.get()) };
    let recording = ui(|u| u.record.clone()).flatten();
    stop_record();
    let Some(act) = hit.filter(|a| fine || *a == Act::Discard) else { return };
    let last = ui(|u| u.pressed.clone()).flatten().filter(|(t, q, _)| t.elapsed() < double_click() && !away(*q, p));
    // the first press of a double click has put something else under the mouse; pilots are often taken one after the other
    let carry = |a: &Act| matches!(a, Act::Fleet(Do::Carry(_)));
    if last.as_ref().is_some_and(|l| l.2 != act && !(carry(&l.2) && carry(&act))) {
        return;
    }
    ui(|u| u.pressed = Some((Instant::now(), p, act.clone())));
    if last.is_some() && matches!(act, Act::NewGroup(_) | Act::DeleteGroup(_) | Act::Remove(..) | Act::Move(..) | Act::Test | Act::Fleet(Do::Kick(_) | Do::KickGroup(_) | Do::InviteGroup(_) | Do::Command(_) | Do::RemoveWing(_) | Do::RemoveSquad(..) | Do::Take(_) | Do::Invite(_) | Do::Login)) {
        return; // the next one has moved under the mouse, or it would be done twice
    }
    // it can have moved or gone
    let Some(Some((r, _))) = ui(|u| u.rect_of(&act)) else { return };
    ui(|u| u.focus = Some(act.clone()));
    match &act {
        Act::Record(slot) if recording.as_ref() == Some(slot) && last.is_none() => {}
        Act::Slide(slot, kind) => {
            ui(|u| u.drag = Some(Drag::Slider(slot.clone(), *kind, r)));
            unsafe { SetCapture(WINDOW.get()) };
            slide(slot, *kind, r, p.0);
        }
        Act::Scroll(zone) => {
            ui(|u| u.drag = Some(Drag::Bar(*zone, p.1, *u.scrolled(*zone).0)));
            unsafe { SetCapture(WINDOW.get()) };
        }
        Act::Fleet(Do::Carry(load)) => {
            ui(|u| u.drag = Some(Drag::Carry(load.clone(), p, p, false)));
            unsafe { SetCapture(WINDOW.get()) };
        }
        Act::PickProfile | Act::NewProfile | Act::PickGroup(_) | Act::Choose(..) | Act::EventSound(_) | Act::Add(_) | Act::Fleet(Do::EditFolder(_)) => {
            ui(|u| u.drag = Some(Drag::Menu(act, pressed.unwrap_or(r))));
            unsafe { SetCapture(WINDOW.get()) };
        }
        _ => run(act, r),
    }
}
fn mouse_up(p: (i32, i32)) {
    let Some(Some(drag)) = ui(|u| u.drag.take()) else { return };
    unsafe { ReleaseCapture() };
    match drag {
        Drag::Carry(load, _, _, true) => {
            if let Some(Some(place)) = ui(|u| {
                u.note.clear();
                fleet_pages::spot(u, &load, p)
            }) {
                fleet_pages::drop_at(load, place);
            }
            update();
        }
        // not moved: only a click
        Drag::Carry(load, ..) => run(Act::Fleet(Do::Carry(load)), (0, 0, 0, 0)),
        // the press can have moved it by ending a text input
        Drag::Menu(act, r) if inside(r, p) => {
            let now = ui(|u| u.rect_of(&act)).flatten();
            run(act, now.map_or(r, |n| n.0));
        }
        _ => {}
    }
}
fn mouse_move(p: (i32, i32)) {
    enum Next {
        Nothing,
        Paint,
        Slide(Slot, Kind, Box4),
        Scroll,
    }
    // after a way to somewhere else and back it is no double click any more
    ui(|u| u.pressed.take_if(|l| away(l.1, p)));
    let next = ui(|u| match &mut u.drag {
        Some(Drag::Slider(slot, kind, r)) => Next::Slide(slot.clone(), *kind, *r),
        Some(Drag::Bar(zone, from, start)) => {
            let (zone, from, start) = (*zone, *from, *start);
            let room = u.area(zone).3;
            let (pos, height) = u.scrolled(zone);
            let bar = (room * room / height.max(1)).max(d(30));
            *pos = start + (p.1 - from) * (height - room) / (room - bar).max(1);
            u.scroll_by(zone, 0);
            Next::Scroll
        }
        Some(Drag::Menu(..)) => Next::Nothing,
        Some(Drag::Carry(_, from, at, moved)) => {
            *moved |= away(*from, p);
            *at = p;
            if *moved { Next::Paint } else { Next::Nothing }
        }
        None => {
            let hover = u.hit(p).map(|h| h.0);
            if hover == u.hover {
                return Next::Nothing;
            }
            u.hover = hover;
            Next::Paint
        }
    });
    let h = WINDOW.get();
    match next {
        Some(Next::Paint) => unsafe {
            // tells when the mouse leaves the window
            TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
            InvalidateRect(h, null(), 0);
        },
        Some(Next::Slide(slot, kind, r)) => slide(&slot, kind, r, p.0),
        Some(Next::Scroll) => update(),
        _ => {}
    }
}
fn wheel(p: (i32, i32), by: i32) {
    end_edit(true);
    ui(|u| {
        let pool = u.fleet.pool.1 > 0 && inside(u.area(Zone::Pool), p);
        let zone = if p.0 < d(SIDE) { Zone::Menu } else if pool { Zone::Pool } else { Zone::Page };
        u.scroll_by(zone, by);
        u.hover = None;
    });
    update();
}
fn write_layout() {
    let Some(list) = ui(|u| u.items.iter().map(|i| format!("{}\t{}\t{}\t{}\t{:?}\t{:?}\t{:?}\n", i.r.0, i.r.1, i.r.2, i.r.3, i.zone, i.look, i.act)).collect::<String>()) else { return };
    if let Ok(exe) = std::env::current_exe() {
        _ = std::fs::write(exe.with_file_name("layout.txt"), list);
    }
}

unsafe extern "system" fn window_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let recording = RECORDING.load(Relaxed);
    match m {
        WM_PAINT => unsafe {
            let mut ps = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            ui(|u| u.paint(dc));
            EndPaint(h, &ps);
        },
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            end_edit(true);
            update();
        }
        WM_GETMINMAXINFO => unsafe {
            // SAFETY: Windows passes a MINMAXINFO
            (*(l as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: d(780), y: d(480) };
        },
        WM_ACTIVATE if w & 0xFFFF != WA_INACTIVE as usize => {
            refresh();
            // gives the keyboard to the window
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        WM_KILLFOCUS => stop_record(),
        WM_SETTINGCHANGE => {
            update();
            // the input field too, light or dark can have changed
            // SAFETY: our own window
            unsafe { RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN) };
        }
        WM_COMMAND if (w >> 16) as u32 == EN_KILLFOCUS && l != 0 => _ = end_edit(true),
        WM_COMMAND if (w >> 16) as u32 == EN_CHANGE && l != 0 => {
            let searching = ui(|u| u.edit.as_ref().is_some_and(|e| e.slot == Slot::Search && e.h == l as HWND)) == Some(true);
            if searching {
                let text = window_text(l as HWND);
                ui(|u| (u.search, u.scroll) = (text.trim_start().to_string(), 0));
                update();
            }
            // the lists of pilots are searched while typing too
            if let Some(Some(e @ (Entry::History | Entry::Pilots))) = ui(|u| u.edit.as_ref().filter(|e| e.h == l as HWND).and_then(|e| if let Slot::Fleet(e) = &e.slot { Some(e.clone()) } else { None })) {
                fleet_pages::typed(&e, &window_text(l as HWND));
                update();
            }
        }
        WM_CTLCOLOREDIT => {
            let p = ui(|u| palette(&u.draft)).unwrap_or(&LIGHT);
            let swap = |c: u32| (c & 0xFF) << 16 | c & 0xFF00 | c >> 16;
            // SAFETY: the DC Windows passes
            unsafe {
                SetTextColor(w as HDC, swap(p.text));
                SetBkColor(w as HDC, swap(p.input));
                SetDCBrushColor(w as HDC, swap(p.input));
                return GetStockObject(DC_BRUSH) as isize;
            }
        }
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP if recording => record_key(m, w, l),
        WM_SYSCHAR | WM_CHAR if recording => {}
        WM_MBUTTONDOWN if recording => recorded("MButton".into()),
        WM_XBUTTONDOWN if recording => {
            recorded(if w >> 16 & 0xFFFF == 1 { "XButton1" } else { "XButton2" }.into());
            return 1;
        }
        WM_MOUSEWHEEL if recording => recorded(if (w >> 16) as i16 > 0 { "WheelUp" } else { "WheelDown" }.into()),
        WM_KEYDOWN if l & REPEAT != 0 && matches!(w as u16, VK_SPACE | VK_RETURN) => {}
        WM_KEYDOWN => key(w as u16),
        WM_LBUTTONDOWN => mouse_down(point(l)),
        WM_MOUSEMOVE => mouse_move(point(l)),
        WM_LBUTTONUP => mouse_up(point(l)),
        WM_CAPTURECHANGED => {
            ui(|u| u.drag = None);
            unsafe { InvalidateRect(h, null(), 0) };
        }
        WM_MOUSELEAVE => {
            ui(|u| u.hover = None);
            unsafe { InvalidateRect(h, null(), 0) };
        }
        WM_MOUSEWHEEL => {
            let (x, y) = point(l);
            let mut p = POINT { x, y };
            // SAFETY: p is valid for writing
            unsafe { ScreenToClient(h, &mut p) };
            // a touchpad sends many small parts of a notch; what is less than a pixel counts with the next one
            thread_local!(static REST: Cell<i32> = const { Cell::new(0) });
            let sum = REST.get() - (w >> 16) as i16 as i32 * d(90);
            REST.set(sum % 120);
            wheel((p.x, p.y), sum / 120);
        }
        WM_LAYOUT if cfg!(debug_assertions) => write_layout(),
        WM_CLOSE => _ = close(),
        WM_DESTROY => {
            WINDOW.set(null_mut());
            SETTINGS_WINDOW.store(0, Relaxed);
            RECORDING.store(false, Relaxed);
            fleet::watch(false);
            sound::stop_test();
            UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.take()));
        }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}
