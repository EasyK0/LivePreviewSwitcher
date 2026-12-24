//! Hotkeys written the AutoHotkey way ("^Tab", "XButton2", "XButton1 & 1").
//! `Engine` decides what a key event does; `hook` feeds it from Windows on a thread of its own.
use crate::extra::Program;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, VkKeyScanExW, VkKeyScanW};

/// Mouse wheel "keys", outside the range of virtual-key codes.
pub const WHEEL_UP: u16 = 0x101;
pub const WHEEL_DOWN: u16 = 0x102;
pub const WHEEL_LEFT: u16 = 0x103;
pub const WHEEL_RIGHT: u16 = 0x104;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Key {
    vk: u16,
    sc: u16,           // when not 0 only the scan code counts
    ext: Option<bool>, // tells Home from NumpadHome
}
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub vk: u16,
    pub sc: u16, // 0x100 is added for extended keys
    pub down: bool,
    pub time: u32,
}
impl Event {
    fn ext(&self) -> bool {
        self.sc & 0x100 != 0
    }
    fn id(&self) -> (u16, bool) {
        (self.vk, self.ext())
    }
}
impl Key {
    fn matches(&self, e: &Event) -> bool {
        if self.sc != 0 {
            return self.sc == e.sc;
        }
        let vk = match (self.vk, e.vk) {
            (0x10, 0xA0 | 0xA1) | (0x11, 0xA2 | 0xA3) | (0x12, 0xA4 | 0xA5) => self.vk,
            _ => e.vk,
        };
        self.vk == vk && self.ext.is_none_or(|x| x == e.ext())
    }
    pub fn is_mouse(&self) -> bool {
        self.sc == 0 && matches!(self.vk, 1 | 2 | 4 | 5 | 6 | WHEEL_UP..=WHEEL_RIGHT)
    }
    /// Modifier bits (see `Engine::on_event`) this key stands for.
    fn mod_bits(&self) -> u8 {
        match self.vk {
            0x11 => 0b11,
            0xA2 => 0b01,
            0xA3 => 0b10,
            0x12 => 0b11 << 2,
            0xA4 => 0b01 << 2,
            0xA5 => 0b10 << 2,
            0x10 => 0b11 << 4,
            0xA0 => 0b01 << 4,
            0xA1 => 0b10 << 4,
            0x5B => 0b01 << 6,
            0x5C => 0b10 << 6,
            _ => 0,
        }
    }
}

/// Look for a character in all installed keyboard layouts when the current one does not have it.
pub static OTHER_LAYOUTS: AtomicBool = AtomicBool::new(false);

/// When a hotkey is live.
#[derive(Clone, PartialEq, Debug)]
pub enum Scope {
    /// While any client runs, also when hotkeys are suspended.
    Suspend,
    /// While one of these characters is logged in (and a client is active, unless hotkeys are global).
    Names(Vec<String>),
    Always,
    /// While a client is on the login screen, while any client runs, while the Quick Group has members.
    Login,
    Clients,
    Quick,
    /// While one of these programs (exe, title) has a window.
    Programs(Vec<Program>),
}
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Suspend,
    Switch(String),
    Cycle { names: Vec<String>, step: i32 },
    First(Vec<String>),
    Quick,
    Previous,
    /// To the client with the newest alert.
    Newest,
    LoggedIn,
    Login,
    Programs { id: String, programs: Vec<Program>, step: i32 },
    CloseActive,
    /// These characters, or all clients.
    Minimize(Option<Vec<String>>),
    /// Command of the tray menu.
    Command(usize),
    Profile(String),
    Fleet(crate::fleet::Command),
}
#[derive(Debug)]
pub struct Hotkey {
    pub key: Key,
    pub prefix: Option<Key>,
    prefix_tilde: bool,
    any: u8,  // ctrl, alt, shift, win: either side
    side: u8, // left/right pairs in the same order
    wild: bool,
    tilde: bool,
    up: bool,
    pub scope: Scope,
    pub action: Action,
    /// Set while a press waits for the main thread, so a held key cannot pile up switches.
    pub pending: AtomicBool,
}
impl Hotkey {
    pub fn parse(text: &str, scope: Scope, action: Action) -> Result<Self, String> {
        let mut h = Hotkey { key: Key::default(), prefix: None, prefix_tilde: false, any: 0, side: 0, wild: false, tilde: false, up: false, scope, action, pending: AtomicBool::new(false) };
        let mut t = text.trim();
        if t.len() > 3 && t.is_char_boundary(t.len() - 3) && t[t.len() - 3..].eq_ignore_ascii_case(" up") && !t[..t.len() - 3].trim_end().ends_with(" &") {
            h.up = true;
            t = t[..t.len() - 3].trim_end();
        }
        if let Some((a, b)) = t.split_once(" & ") {
            let (a, b) = (a.trim(), b.trim());
            let a2 = a.strip_prefix(['~', '$']).unwrap_or(a);
            h.prefix_tilde = a.starts_with('~');
            // the wheel cannot be held
            h.prefix = Some(key(a2).filter(|k| k.vk < WHEEL_UP).ok_or_else(|| format!("\"{a}\" is not a key name"))?);
            let b2 = b.strip_prefix('~').unwrap_or(b);
            h.tilde = b2.len() != b.len();
            h.key = key(b2).ok_or_else(|| format!("\"{b}\" is not a key name"))?;
            h.wild = true;
            h.up = false; // combinations always act on the press
            return Ok(h);
        }
        let mut side = 0; // 1 = left, 2 = right
        while t.chars().count() > 1 {
            let c = t.as_bytes()[0];
            match c {
                b'<' => side |= 1,
                b'>' => side |= 2,
                b'^' | b'!' | b'+' | b'#' => {
                    let g = b"^!+#".iter().position(|m| *m == c).unwrap();
                    if side == 0 { h.any |= 1 << g } else { h.side |= side << (2 * g) }
                    side = 0;
                }
                b'*' => h.wild = true,
                b'~' => h.tilde = true,
                b'$' => {}
                _ => break,
            }
            t = &t[1..];
        }
        h.key = key(t).ok_or_else(|| format!("\"{t}\" is not a key name"))?;
        // "!" is Shift+1
        h.any |= single(t).and_then(scan).map_or(0, |s| s.1);
        if matches!(h.key.vk, 0x10..=0x12) && h.key.sc == 0 {
            // Ctrl, Alt or Shift alone: acts on release, so it still works together with other keys
            (h.up, h.tilde) = (true, true);
        }
        Ok(h)
    }
    /// Of several hotkeys for the same key press the smallest wins: it names the most modifiers, then the keys
    /// more exactly ("Enter" is also the one on the number pad), then no other modifiers, then their side.
    fn rank(&self) -> (Reverse<u32>, usize, bool, Reverse<u32>) {
        let vague = |k: Key| [k.sc == 0, k.ext.is_none(), matches!(k.vk, 0x10..=0x12)].iter().filter(|v| **v).count();
        (Reverse(self.any.count_ones() + self.side.count_ones()), vague(self.key) + self.prefix.map_or(0, vague), self.wild, Reverse(self.side.count_ones()))
    }
    /// The same key press, whatever it does.
    pub fn same_keys(&self, o: &Hotkey) -> bool {
        self.keys() == o.keys()
    }
    fn keys(&self) -> Keys {
        (self.key, self.prefix, self.any, self.side, self.up)
    }
    /// Ctrl, Alt or Shift alone, which must not act after a click with this key held.
    pub fn is_modifier_alone(&self) -> bool {
        self.up && self.prefix.is_none() && matches!(self.key.vk, 0x10..=0x12)
    }
    fn mods_match(&self, mods: u8) -> bool {
        (0..4).all(|g| {
            let state = mods >> (2 * g) & 3;
            let side = self.side >> (2 * g) & 3;
            let any = self.any >> g & 1 == 1;
            state & side == side && (!any || state != 0) && (self.wild || any || state == side)
        })
    }
    /// `mods` while the key of `e` goes down or up. Right Alt comes with a left Ctrl on layouts that have AltGr.
    fn mods_fit(&self, e: &Event, mods: u8) -> bool {
        self.mods_match(mods) || e.vk == 0xA5 && self.mods_match(mods & !1)
    }
    /// Alt, Shift or Win is held, or can be: without another key press Windows would open a menu on release, or
    /// change the keyboard layout (Ctrl+Shift, Alt+Shift).
    pub fn needs_menu_mask(&self) -> bool {
        self.wild || self.any & 0b1110 != 0 || (self.side | self.prefix.map_or(0, |p| p.mod_bits())) & 0b1111_1100 != 0
    }
}

/// Key names; the first name of a key is the usual one.
const NAMES: [(&str, u16); 58] = [
    ("LButton", 1), ("RButton", 2), ("CtrlBreak", 3), ("MButton", 4), ("XButton1", 5), ("XButton2", 6),
    ("WheelUp", WHEEL_UP), ("WheelDown", WHEEL_DOWN), ("WheelLeft", WHEEL_LEFT), ("WheelRight", WHEEL_RIGHT), ("Backspace", 0x08), ("Bs", 0x08),
    ("Tab", 0x09), ("Enter", 0x0D), ("Return", 0x0D), ("Shift", 0x10), ("Ctrl", 0x11), ("Control", 0x11),
    ("Alt", 0x12), ("Pause", 0x13), ("CapsLock", 0x14), ("Escape", 0x1B), ("Esc", 0x1B), ("Space", 0x20),
    ("PrintScreen", 0x2C), ("Help", 0x2F), ("LWin", 0x5B), ("RWin", 0x5C), ("AppsKey", 0x5D), ("Sleep", 0x5F),
    ("NumLock", 0x90), ("ScrollLock", 0x91), ("LShift", 0xA0), ("RShift", 0xA1), ("LCtrl", 0xA2), ("Lcontrol", 0xA2),
    ("RCtrl", 0xA3), ("Rcontrol", 0xA3), ("LAlt", 0xA4), ("RAlt", 0xA5), ("Browser_Back", 0xA6), ("Browser_Forward", 0xA7),
    ("Browser_Refresh", 0xA8), ("Browser_Stop", 0xA9), ("Browser_Search", 0xAA), ("Browser_Favorites", 0xAB), ("Browser_Home", 0xAC), ("Volume_Mute", 0xAD),
    ("Volume_Down", 0xAE), ("Volume_Up", 0xAF), ("Media_Next", 0xB0), ("Media_Prev", 0xB1), ("Media_Stop", 0xB2), ("Media_Play_Pause", 0xB3),
    ("Launch_Mail", 0xB4), ("Launch_Media", 0xB5), ("Launch_App1", 0xB6), ("Launch_App2", 0xB7),
];
/// Keys that exist twice, the second time on the number pad.
const TWINS: [(&str, u16); 12] = [
    ("home", 0x24), ("end", 0x23), ("pgup", 0x21), ("pgdn", 0x22), ("up", 0x26), ("down", 0x28),
    ("left", 0x25), ("right", 0x27), ("insert", 0x2D), ("ins", 0x2D), ("delete", 0x2E), ("del", 0x2E),
];
/// Keys of the number pad, after "Numpad".
const PAD: [(&str, u16); 6] = [
    ("dot", 0x6E), ("div", 0x6F), ("mult", 0x6A), ("add", 0x6B), ("sub", 0x6D), ("clear", 0x0C),
];
/// Name of a key that was pressed.
pub fn key_name(vk: u16, ext: bool) -> String {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    let capital = |s: &str| s[..1].to_uppercase() + &s[1..];
    let pad = |s: &str| format!("Numpad{}", capital(s));
    if let Some(t) = TWINS.iter().find(|t| t.1 == vk) {
        return match t.0 {
            "pgup" | "pgdn" if ext => format!("Pg{}", capital(&t.0[2..])),
            "pgup" | "pgdn" => format!("NumpadPg{}", capital(&t.0[2..])),
            n if ext => capital(n),
            n => pad(n),
        };
    }
    match vk {
        0x0D if ext => return "NumpadEnter".into(),
        0x60..=0x69 => return format!("Numpad{}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        _ => {}
    }
    if let Some(p) = PAD.iter().find(|p| p.1 == vk) {
        return pad(p.0);
    }
    if let Some(n) = NAMES.iter().find(|n| n.1 == vk) {
        return n.0.into();
    }
    // SAFETY: plain lookup in the current keyboard layout
    let c = char::from_u32(unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF).filter(|c| !c.is_control());
    match c.map(|c| c.to_lowercase().to_string()).filter(|c| single(c).and_then(scan) == Some((vk, 0))) {
        Some(c) => c,
        None => format!("vk{vk:02X}"),
    }
}
/// The hotkey text in words.
pub fn readable(text: &str) -> String {
    let t = text.trim();
    if let Some((a, b)) = t.split_once(" & ") {
        return format!("{} + {}", a.trim().trim_start_matches(['~', '$']), b.trim().trim_start_matches('~'));
    }
    let mut parts: Vec<String> = vec![];
    let mut rest = t;
    let (mut side, mut any) = ("", false);
    while rest.chars().count() > 1 {
        match rest.as_bytes()[0] {
            b'<' => side = "Left ",
            b'>' => side = "Right ",
            m @ (b'^' | b'!' | b'+' | b'#') => {
                let name = ["Ctrl", "Alt", "Shift", "Win"][b"^!+#".iter().position(|x| *x == m).unwrap()];
                parts.push(format!("{side}{name}"));
                side = "";
            }
            b'*' => any = true,
            b'~' | b'$' => {}
            _ => break,
        }
        rest = &rest[1..];
    }
    parts.push(if rest.chars().count() == 1 { rest.to_uppercase() } else { rest.to_string() });
    parts.join(" + ") + if any { " (with any keys)" } else { "" }
}

/// The character of a key name that has only one.
fn single(name: &str) -> Option<char> {
    let mut chars = name.chars();
    chars.next().filter(|_| chars.next().is_none())
}
/// The key that types a character, and what must be held for it, as in `Hotkey::any`.
fn scan(c: char) -> Option<(u16, u8)> {
    if c.is_ascii_alphabetic() {
        return Some((c.to_ascii_uppercase() as u16, 0));
    }
    let mut unit = [0u16; 2];
    if c.encode_utf16(&mut unit).len() > 1 {
        return None;
    }
    // SAFETY: plain lookup in the current keyboard layout
    let mut scan = unsafe { VkKeyScanW(unit[0]) };
    if scan == -1 && OTHER_LAYOUTS.load(Relaxed) {
        let mut layouts = [std::ptr::null_mut(); 32];
        // SAFETY: the list is as long as stated
        let n = unsafe { GetKeyboardLayoutList(layouts.len() as i32, layouts.as_mut_ptr()) }.max(0) as usize;
        // SAFETY: as above
        scan = layouts[..n.min(32)].iter().map(|l| unsafe { VkKeyScanExW(unit[0], *l) }).find(|s| *s != -1).unwrap_or(-1);
    }
    if scan == -1 {
        return c.is_ascii_digit().then_some((c as u16, 0));
    }
    let [vk, mut held] = scan.to_le_bytes();
    if c.is_alphabetic() {
        held &= !1; // a capital letter means the same as a small one
    }
    // Shift, Ctrl, Alt in the order of `any`
    Some((vk as u16, (held & 1) << 2 | (held & 6) >> 1))
}
/// Virtual key of a key name.
fn key(name: &str) -> Option<Key> {
    let vk = |vk: u16| Some(Key { vk, sc: 0, ext: None });
    if let Some(c) = single(name) {
        return scan(c).and_then(|s| vk(s.0));
    }
    let n = name.to_ascii_lowercase();
    let hex = |s: &str| u16::from_str_radix(s, 16).ok().filter(|v| *v > 0);
    if let Some(r) = n.strip_prefix("vk") {
        let r = r.split_once("sc").map_or(r, |(v, _)| v);
        return hex(r.trim_start_matches("0x")).filter(|v| *v < 0xFF).and_then(vk);
    }
    if let Some(r) = n.strip_prefix("sc")
        && let Some(sc) = hex(r.trim_start_matches("0x")).filter(|v| *v < 0x200)
    {
        return Some(Key { vk: 0, sc, ext: None });
    }
    if let Some(num) = n.strip_prefix('f').and_then(|r| r.parse::<u16>().ok()) {
        return if (1..=24).contains(&num) { vk(0x6F + num) } else { None };
    }
    if let Some(num) = n.strip_prefix("numpad").and_then(|r| r.parse::<u16>().ok()) {
        return if num < 10 { vk(0x60 + num) } else { None };
    }
    let (n, pad) = match n.strip_prefix("numpad") {
        Some(rest) => (rest, true),
        None => (n.as_str(), false),
    };
    // keys that exist twice: the grey one is "extended", the numpad one is not
    let twin = TWINS.iter().find(|t| t.0 == n).map_or(0, |t| t.1);
    if twin != 0 {
        return Some(Key { vk: twin, sc: 0, ext: Some(!pad) });
    }
    if pad {
        if n == "enter" {
            return Some(Key { vk: 0x0D, sc: 0, ext: Some(true) });
        }
        return PAD.iter().find(|p| p.0 == n).and_then(|p| vk(p.1));
    }
    NAMES.iter().find(|k| k.0.eq_ignore_ascii_case(n)).and_then(|k| vk(k.1))
}

/// The next usable place in a list of `len`, after place `now`.
pub fn next_in_group(len: usize, now: Option<usize>, step: i32, usable: impl Fn(usize) -> bool) -> Option<usize> {
    let len = len as i32;
    let start = match now {
        Some(i) => i as i32 + step,
        None if step > 0 => 0,
        None => len - 1,
    };
    (0..len).map(|i| (start + i * step).rem_euclid(len) as usize).find(|i| usable(*i))
}
/// The hotkey text that also works while other modifier keys are held.
pub fn with_any_modifiers(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() || t.contains('*') || t.contains(" & ") { t.to_string() } else { format!("*{t}") }
}

#[derive(Default, Debug, PartialEq)]
pub struct Outcome {
    pub swallow: bool,
    pub fire: Option<usize>,
}
/// A held key repeats at least this often (ms); a later "repeat" is a new press whose release got lost.
const REPEAT_MAX: u32 = 1100;
/// The first key of a combination counts as held this long (ms) after its last use, in case Windows
/// kept its release to itself (lock screen, administrator prompt).
const PREFIX_MAX: u32 = 30_000;

type Keys = (Key, Option<Key>, u8, u8, bool);

#[derive(Default)]
pub struct Engine {
    swallowed: HashMap<(u16, bool), u32>,
    /// Held first keys of "a & b" hotkeys: was a combination used, and the hotkey of the key itself.
    prefixes: Vec<(Event, bool, Option<usize>)>,
    /// The key or mouse button that went down last.
    last: (u16, bool),
    /// The key of the keyboard that is held, and when it came last.
    key: Option<((u16, bool), u32)>,
    /// The hotkey that a held key has set off. It does nothing else until it is let go.
    fired: Option<((u16, bool), Keys)>,
    /// Modifiers at the press, which count for hotkeys that act on the release.
    mods: HashMap<(u16, bool), u8>,
    /// Keys whose press was not swallowed and that are not up again.
    through: HashSet<(u16, bool)>,
    /// The last event was the repeat of a held key.
    pub held: bool,
}
impl Engine {
    /// The hotkey list changed: indexes in `prefixes` are no longer valid.
    pub fn list_changed(&mut self) {
        for p in &mut self.prefixes {
            p.2 = None;
        }
    }
    /// A key or mouse button is held whose release still counts.
    pub fn waits_for(&self, mouse: bool) -> bool {
        self.swallowed.keys().copied().chain(self.prefixes.iter().map(|p| p.0.id())).any(|(vk, _)| Key { vk, ..Key::default() }.is_mouse() == mouse)
    }
    /// `mods`: held modifiers, two bits (left, right) each for Ctrl, Alt, Shift, Win.
    pub fn on_event(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        if !e.down {
            return self.on_up(list, e, mods, live);
        }
        let out = self.on_down(list, e, mods, live);
        if !out.swallow {
            self.through.insert(e.id());
        }
        out
    }
    fn on_down(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        // the mouse does not repeat, and does not end the repeating of a key
        let mouse = Key { vk: e.vk, ..Key::default() }.is_mouse();
        self.held = !mouse && self.key.is_some_and(|k| k.0 == e.id() && e.time.wrapping_sub(k.1) < REPEAT_MAX);
        if !self.held {
            self.last = e.id();
        }
        if !mouse {
            self.key = Some((e.id(), e.time));
        }
        self.prefixes.retain(|(pe, ..)| e.time.wrapping_sub(pe.time) < PREFIX_MAX);
        let repeat = self.swallowed.get(&e.id()).is_some_and(|t| e.time.wrapping_sub(*t) < REPEAT_MAX);
        let mods = mods & !Key { vk: e.vk, ..Key::default() }.mod_bits();
        if !self.held {
            self.mods.insert(e.id(), mods);
            self.fired.take_if(|f| f.0 == e.id());
        }
        let own = self.fired.filter(|f| f.0 == e.id()).map(|f| f.1);
        let live = |h: &Hotkey| own.is_none_or(|o| o == h.keys()) && live(h);
        if (Key { vk: e.vk, ..Key::default() }).mod_bits() == 0 && !self.held {
            // held keys that are used together with another one do not act on their own when released
            self.prefixes.iter_mut().filter(|(pe, ..)| pe.id() != e.id()).for_each(|p| p.1 = true);
        }
        // second key of a combination
        let held = |p: Key| self.prefixes.iter().position(|(pe, ..)| p.matches(pe));
        let fits = list.iter().enumerate().filter(|(_, h)| h.prefix.is_some_and(|p| held(p).is_some() || mods & p.mod_bits() != 0) && h.key.matches(&e) && live(h));
        if let Some((i, h)) = fits.min_by_key(|(_, h)| h.rank()) {
            if let Some(n) = h.prefix.and_then(held) {
                self.prefixes[n].0.time = e.time;
                self.prefixes[n].1 = true;
            }
            return self.fired(h, i, e);
        }
        // "a" wins over "a up", which acts on release
        let fits = list.iter().enumerate().filter(|(_, h)| h.prefix.is_none() && h.key.matches(&e) && h.mods_fit(&e, mods) && live(h));
        let solo = fits.min_by_key(|(_, h)| (h.up, h.rank())).map(|(i, _)| i);
        // first key of a combination: loses its own meaning until released
        let first = list.iter().find(|h| h.prefix.is_some_and(|p| p.mod_bits() == 0 && p.matches(&e)) && live(h));
        if let Some(h) = first {
            match self.prefixes.iter_mut().find(|(pe, ..)| pe.id() == e.id()) {
                Some(p) => p.0.time = e.time,
                None => self.prefixes.push((e, false, solo)),
            }
            if !h.prefix_tilde {
                self.swallowed.insert(e.id(), e.time);
            }
            return Outcome { swallow: !h.prefix_tilde, fire: None };
        }
        if let Some(i) = solo {
            return self.fired(&list[i], i, e);
        }
        if repeat {
            // still held after its hotkey went off: the newly active client must not get the rest
            self.swallowed.insert(e.id(), e.time);
        } else {
            self.swallowed.remove(&e.id());
        }
        Outcome { swallow: repeat, fire: None }
    }
    fn fired(&mut self, h: &Hotkey, i: usize, e: Event) -> Outcome {
        if self.key.is_some_and(|k| k.0 == e.id()) {
            self.fired = Some((e.id(), h.keys()));
        }
        // the wheel has no release
        if !h.tilde && !matches!(e.vk, WHEEL_UP..=WHEEL_RIGHT) {
            self.swallowed.insert(e.id(), e.time);
        }
        Outcome { swallow: !h.tilde, fire: (!h.up).then_some(i) }
    }
    fn on_up(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        let own = Key { vk: e.vk, ..Key::default() }.mod_bits();
        self.held = false;
        self.key.take_if(|k| k.0 == e.id());
        let fired = self.fired.take_if(|f| f.0 == e.id()).is_some_and(|f| !f.1.4);
        // a key whose press got through (its hotkey only matched later) must not stay down
        let through = self.through.remove(&e.id()) || mods & own != 0;
        let swallow = self.swallowed.remove(&e.id()).is_some() && !through;
        let mods = self.mods.remove(&e.id()).unwrap_or(mods & !own);
        let mut fire = None;
        if let Some(n) = self.prefixes.iter().position(|(pe, ..)| pe.id() == e.id()) {
            let (_, used, solo) = self.prefixes.remove(n);
            if !used {
                fire = solo.filter(|i| list.get(*i).is_some_and(&live));
            }
        } else {
            // Ctrl, Alt or Shift alone: not after Ctrl+C and the like, or a hotkey for only the right Ctrl
            let alone = self.last == e.id() && !fired;
            let fits = list.iter().enumerate().filter(|(_, h)| h.up && (alone || !h.is_modifier_alone()) && h.prefix.is_none() && h.key.matches(&e) && h.mods_fit(&e, mods) && live(h));
            fire = fits.min_by_key(|(_, h)| h.rank()).map(|(i, _)| i);
        }
        Outcome { swallow, fire }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(s: &str) -> Hotkey {
        Hotkey::parse(s, Scope::Suspend, Action::Suspend).unwrap_or_else(|e| panic!("{s}: {e}"))
    }
    const LCTRL: u8 = 1;
    const LALT: u8 = 1 << 2;
    const LSHIFT: u8 = 1 << 4;
    fn ev(vk: u16, down: bool, time: u32) -> Event {
        Event { vk, sc: 0, down, time }
    }
    fn out(swallow: bool, fire: Option<usize>) -> Outcome {
        Outcome { swallow, fire }
    }

    #[test]
    fn any_modifiers() {
        let l = [hk("*Tab"), hk("*+Tab"), hk("*^+Tab"), hk("*Tab")];
        let mut e = Engine::default();
        for (mods, i) in [(0, 0), (LSHIFT, 1), (LCTRL, 0), (LCTRL | LSHIFT, 2), (LALT | LSHIFT, 1)] {
            assert_eq!(e.on_event(&l, ev(9, true, 0), mods, |_| true).fire, Some(i), "{mods}");
            e.on_event(&l, ev(9, false, 0), mods, |_| true);
        }
    }
    #[test]
    fn right_alt_with_altgr() {
        let l = [hk("RAlt"), hk("LAlt"), hk("^RAlt")];
        let fired = |l: &[Hotkey], vk, mods| Engine::default().on_event(l, ev(vk, true, 0), mods, |_| true).fire;
        assert_eq!((fired(&l, 0xA5, 0), fired(&l, 0xA4, LCTRL), fired(&l[..2], 0xA5, LCTRL), fired(&l, 0xA5, LCTRL)), (Some(0), None, Some(0), Some(2)));
    }
    #[test]
    fn held() {
        let l = [hk("F1"), hk("WheelUp")];
        let mut e = Engine::default();
        for (vk, down, held) in [(0x70, true, false), (0x70, true, true), (0x70, false, false), (0x70, true, false), (WHEEL_UP, true, false), (WHEEL_UP, true, false)] {
            e.on_event(&l, ev(vk, down, 0), 0, |_| true);
            assert_eq!(e.held, held, "{vk} {down}");
        }
        // a click or a turn of the wheel does not make a new press of it, a lost release does
        e.on_event(&l, ev(0x70, true, 10), 0, |_| true);
        for (vk, down) in [(1, true), (1, false), (WHEEL_UP, true)] {
            e.on_event(&l, ev(vk, down, 20), 0, |_| true);
        }
        e.on_event(&l, ev(0x70, true, 40), 0, |_| true);
        assert!(e.held);
        e.on_event(&l, ev(0x70, true, 9000), 0, |_| true);
        assert!(!e.held);
    }
    #[test]
    fn a_held_key_keeps_its_hotkey() {
        // Ctrl is let go before F1
        for (a, b) in [("F1", "^F1"), ("*F1", "^F1"), ("F1", "Ctrl & F1")] {
            let l = [hk(a), hk(b), hk("*WheelUp")];
            let mut e = Engine::default();
            assert_eq!(e.on_event(&l, ev(0x70, true, 0), LCTRL, |_| true).fire, Some(1));
            assert_eq!(e.on_event(&l, ev(0x70, true, 500), LCTRL, |_| true).fire, Some(1));
            e.on_event(&l, ev(WHEEL_UP, true, 510), LCTRL, |_| true);
            e.on_event(&l, ev(0xA2, false, 520), 0, |_| true);
            e.list_changed();
            assert_eq!(e.on_event(&l, ev(0x70, true, 530), 0, |_| true), out(true, None));
            assert_eq!(e.on_event(&l, ev(0x70, false, 540), 0, |_| true), out(true, None));
            assert_eq!(e.on_event(&l, ev(0x70, true, 550), 0, |_| true).fire, Some(0));
        }
        // the modifiers of the press count for the release
        let l = [hk("^F1 up"), hk("F2 up"), hk("XButton1"), hk("XButton1 & 1")];
        let mut e = Engine::default();
        for (vk, mods, fire) in [(0x70, LCTRL, Some(0)), (0x71, LCTRL, None), (0x71, 0, Some(1))] {
            e.on_event(&l, ev(vk, true, 600), mods, |_| true);
            assert_eq!(e.on_event(&l, ev(vk, false, 610), 0, |_| true).fire, fire);
        }
        // a key that was held before is not used together with the button
        e.on_event(&l, ev(0x41, true, 700), 0, |_| true);
        e.on_event(&l, ev(5, true, 710), 0, |_| true);
        e.on_event(&l, ev(0x41, true, 720), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(5, false, 730), 0, |_| true).fire, Some(2));
    }
    #[test]
    fn names() {
        for (s, vk) in [("1", 0x31), ("a", 0x41), ("F12", 0x7B), ("f24", 0x87), ("xbutton1", 5), ("Numpad7", 0x67), ("NumpadAdd", 0x6B), ("Esc", 0x1B), ("vkE7", 0xE7), ("vk0x41", 0x41), ("^!Tab", 9), ("+^F1", 0x70), ("~*Space", 0x20)] {
            assert_eq!(hk(s).key.vk, vk, "{s}");
        }
        // a character that needs Shift means the key with Shift, but capital letters do not
        assert!(hk("!").same_keys(&hk("+1")) && hk("~*!").same_keys(&hk("+1")) && hk("A").same_keys(&hk("a")) && !hk("!").same_keys(&hk("1")));
        assert_eq!((scan('Ą'), scan('Ф'), scan('Ö')), (scan('ą'), scan('ф'), scan('ö')));
        assert_eq!(hk("sc029").key.sc, 0x29);
        for s in ["XButton1 & Up", "Ctrl & up", "XButton1 & Up up"] {
            assert_eq!(hk(s).key.vk, 0x26, "{s}");
        }
        assert_eq!(hk("Home").key.ext, Some(true));
        assert_eq!(hk("NumpadHome").key.ext, Some(false));
        for bad in ["", "foo", "^", "F25", "F0", "Numpad12", "a & foo", "foo & a", "^XButton1 & 1", "ctrl+1", "vk", "ąę", "sc999", "WheelUp & 1"] {
            // a lone "^" is the key itself where the layout has one
            if bad != "^" {
                assert!(Hotkey::parse(bad, Scope::Suspend, Action::Suspend).is_err(), "{bad}");
            }
        }
    }
    #[test]
    fn the_exact_key_wins() {
        // "Enter" is both Enter keys, "Ctrl" both Ctrl keys, whatever comes first in the list
        for (any, exact, vk, sc) in [("Enter", "NumpadEnter", 0x0D, 0x11C), ("^Enter", "^NumpadEnter", 0x0D, 0x11C), ("Ctrl", "RCtrl", 0xA3, 0x11D), ("a", "sc01E", 0x41, 0x1E), ("^a", "<^a", 0x41, 0x1E), ("Enter up", "NumpadEnter up", 0x0D, 0x11C), ("F9 & Enter", "F9 & NumpadEnter", 0x0D, 0x11C), ("Enter & a", "NumpadEnter & a", 0x41, 0x1E), ("^Enter", "*^NumpadEnter", 0x0D, 0x11C), ("*Enter up", "Enter up", 0x0D, 0x1C)] {
            for (l, i) in [([hk(any), hk(exact)], 1), ([hk(exact), hk(any)], 0)] {
                let mods = if exact.contains('^') { LCTRL } else { 0 };
                let mut e = Engine::default();
                e.on_event(&l, ev(0x78, true, 0), 0, |_| true);
                e.on_event(&l, Event { vk: 0x0D, sc: 0x11C, down: exact.ends_with("& a"), time: 0 }, 0, |_| true);
                let fired = [true, false].map(|down| e.on_event(&l, Event { vk, sc, down, time: 0 }, mods, |_| true).fire);
                assert_eq!(fired.into_iter().flatten().collect::<Vec<_>>(), [i], "{any}, {exact}");
            }
        }
        let l = [hk("NumpadEnter"), hk("Enter")];
        assert_eq!(Engine::default().on_event(&l, Event { vk: 0x0D, sc: 0x1C, down: true, time: 0 }, 0, |_| true).fire, Some(1));
    }
    #[test]
    fn exact_wins_and_menu_mask() {
        let l = [hk("*1"), hk("^1"), hk("XButton1 & 2 up")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0x31, true, 0), LCTRL, |_| true).fire, Some(1));
        e.on_event(&l, ev(0x31, false, 0), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x31, true, 0), LALT, |_| true).fire, Some(0));
        e.on_event(&l, ev(5, true, 0), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x32, true, 0), 0, |_| true).fire, Some(2));
        for (s, mask) in [("LWin & 1", true), ("Alt & 1", true), ("!1", true), ("*1", true), ("Ctrl & 1", true), ("^+1", true), ("^1", false)] {
            assert_eq!(hk(s).needs_menu_mask(), mask, "{s}");
        }
    }
    #[test]
    fn press_and_release_are_separate() {
        for l in [[hk("F1 up"), hk("F1")], [hk("F1 up"), hk("*F1")]] {
            let mut e = Engine::default();
            assert_eq!(e.on_event(&l, ev(0x70, true, 0), 0, |_| true), out(true, Some(1)));
            assert_eq!(e.on_event(&l, ev(0x70, false, 9), 0, |_| true), out(true, Some(0)));
        }
    }
    #[test]
    fn single_keys_after_use_with_another() {
        let l = [hk("Ctrl"), hk("XButton1"), hk("XButton1 & 1"), hk("XButton1 & LShift")];
        let mut e = Engine::default();
        e.on_event(&l, ev(5, true, 0), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0xA0, true, 1), 0, |_| true).fire, Some(3));
        assert_eq!(e.on_event(&l, ev(5, false, 2), 0, |_| true).fire, None);
        for (held, fires) in [(0xA2, 0), (5, 1)] {
            let mut e = Engine::default();
            e.on_event(&l, ev(held, true, 0), 0, |_| true);
            assert_eq!(e.on_event(&l, ev(held, false, 9), 0, |_| true).fire, Some(fires));
            e.on_event(&l, ev(held, true, 10), 0, |_| true);
            e.on_event(&l, ev(0x43, true, 11), LCTRL, |_| true);
            e.on_event(&l, ev(0x43, false, 12), LCTRL, |_| true);
            assert_eq!(e.on_event(&l, ev(held, false, 13), 0, |_| true).fire, None);
        }
        // also when it repeats after a click
        for (vk, down) in [(0xA2, true), (1, true), (1, false), (0xA2, true)] {
            e.on_event(&l, ev(vk, down, 20), 0, |_| true);
        }
        assert_eq!(e.on_event(&l, ev(0xA2, false, 30), 0, |_| true).fire, None);
    }
    #[test]
    fn lost_release_of_a_first_key() {
        let l = [hk("XButton1 & 1")];
        let mut e = Engine::default();
        e.on_event(&l, ev(5, true, 0), 0, |_| true);
        for t in [20_000, 45_000] {
            assert_eq!(e.on_event(&l, ev(0x31, true, t), 0, |_| true).fire, Some(0));
            e.on_event(&l, ev(0x31, false, t), 0, |_| true);
        }
        assert_eq!(e.on_event(&l, ev(0x31, true, 80_000), 0, |_| true), out(false, None));
    }
    #[test]
    fn modifiers_must_match() {
        let l = [hk("^F1"), hk("F1"), hk("<!F1"), hk("*F2")];
        let mut e = Engine::default();
        let mut press = |vk, mods| {
            let r = e.on_event(&l, ev(vk, true, 0), mods, |_| true);
            e.on_event(&l, ev(vk, false, 0), mods, |_| true);
            r.fire
        };
        assert_eq!(press(0x70, LCTRL), Some(0));
        assert_eq!(press(0x70, LCTRL << 1), Some(0));
        assert_eq!(press(0x70, 0), Some(1));
        assert_eq!(press(0x70, LALT), Some(2));
        assert_eq!(press(0x70, LALT << 1), None);
        assert_eq!(press(0x70, LCTRL | LSHIFT), None);
        assert_eq!(press(0x71, LCTRL | LSHIFT), Some(3));
    }
    #[test]
    fn press_and_release_are_swallowed_together() {
        let l = [hk("F1"), hk("~F2")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0x70, true, 0), 0, |_| true), out(true, Some(0)));
        // the hotkey is no longer live (another window came to the front) while the key is still held
        assert_eq!(e.on_event(&l, ev(0x70, true, 500), 0, |_| false), out(true, None));
        assert_eq!(e.on_event(&l, ev(0x70, false, 510), 0, |_| false), out(true, None));
        assert_eq!(e.on_event(&l, ev(0x70, true, 600), 0, |_| false), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x70, false, 610), 0, |_| false), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x71, true, 700), 0, |_| true), out(false, Some(1)));
        assert_eq!(e.on_event(&l, ev(0x71, false, 710), 0, |_| true), out(false, None));
    }
    #[test]
    fn lost_release_does_not_eat_later_presses() {
        let l = [hk("F1")];
        let mut e = Engine::default();
        e.on_event(&l, ev(0x70, true, 0), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x70, true, 5000), 0, |_| false), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x70, false, 5010), 0, |_| false), out(false, None));
    }
    #[test]
    fn combination_with_mouse_button() {
        let l = [hk("XButton1 & 1"), hk("XButton1")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0x31, true, 0), 0, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x31, false, 0), 0, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(5, true, 1), 0, |_| true), out(true, None));
        assert_eq!(e.on_event(&l, ev(0x31, true, 2), LSHIFT, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0x31, false, 3), 0, |_| true), out(true, None));
        assert_eq!(e.on_event(&l, ev(5, false, 4), 0, |_| true), out(true, None));
        // alone: its own hotkey, on release
        assert_eq!(e.on_event(&l, ev(5, true, 5), 0, |_| true), out(true, None));
        assert_eq!(e.on_event(&l, ev(5, false, 6), 0, |_| true), out(true, Some(1)));
        // not live: the button works as usual
        assert_eq!(e.on_event(&l, ev(5, true, 7), 0, |_| false), out(false, None));
        assert_eq!(e.on_event(&l, ev(5, false, 8), 0, |_| false), out(false, None));
    }
    #[test]
    fn combination_with_ctrl() {
        let l = [hk("ctrl & 1")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0xA2, true, 0), 0, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x31, true, 1), LCTRL, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0x31, true, 2), 0, |_| true), out(true, None));
    }
    #[test]
    fn wheel_and_release_hotkeys() {
        let l = [hk("WheelDown"), hk("F3 up"), hk("Ctrl")];
        let mut e = Engine::default();
        for t in 0..3 {
            assert_eq!(e.on_event(&l, ev(WHEEL_DOWN, true, t), 0, |_| true), out(true, Some(0)));
        }
        assert_eq!(e.on_event(&l, ev(WHEEL_DOWN, true, 4), 0, |_| false), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x72, true, 5), 0, |_| true), out(true, None));
        assert_eq!(e.on_event(&l, ev(0x72, false, 6), 0, |_| true), out(true, Some(1)));
        assert_eq!(e.on_event(&l, ev(0xA2, true, 7), 0, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(0xA2, false, 8), LCTRL, |_| true), out(false, Some(2)));
    }
    #[test]
    fn modifier_as_hotkey_never_stays_down() {
        let l = [hk("LAlt")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0xA4, true, 0), 0, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0xA4, false, 9), 0, |_| true), out(true, None));
        // first together with Ctrl, which is let go before Alt
        assert_eq!(e.on_event(&l, ev(0xA4, true, 10), LCTRL, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(0xA4, true, 40), LALT, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0xA4, false, 60), LALT, |_| true), out(false, None));
    }
    #[test]
    fn hotkey_that_matches_while_the_key_is_held() {
        let l = [hk("F1")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0x70, true, 0), LCTRL, |_| true), out(false, None));
        e.on_event(&l, ev(0xA2, false, 10), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x70, true, 40), 0, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0x70, false, 60), 0, |_| true), out(false, None));
        assert_eq!(e.on_event(&l, ev(0x70, true, 90), 0, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0x70, false, 99), 0, |_| true), out(true, None));
        // a mouse button does not end the repeating of a key
        let l = [hk("XButton1 & 1")];
        assert_eq!(e.on_event(&l, ev(0x31, true, 100), 0, |_| true), out(false, None));
        e.on_event(&l, ev(5, true, 110), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x31, true, 130), 0, |_| true), out(true, Some(0)));
        assert_eq!(e.on_event(&l, ev(0x31, false, 150), 0, |_| true), out(false, None));
    }
    #[test]
    fn same_key_for_two_characters() {
        let l = [hk("F1"), hk("F1")];
        let mut e = Engine::default();
        let second = &l[1] as *const Hotkey;
        assert_eq!(e.on_event(&l, ev(0x70, true, 0), 0, |h| std::ptr::eq(h, second)).fire, Some(1));
    }
    #[test]
    fn group_order() {
        let on = |list: &'static [usize]| move |i: usize| list.contains(&i);
        assert_eq!(next_in_group(4, Some(0), 1, on(&[0, 1, 2, 3])), Some(1));
        assert_eq!(next_in_group(4, Some(3), 1, on(&[0, 1, 2, 3])), Some(0));
        assert_eq!(next_in_group(4, Some(0), -1, on(&[0, 1, 2, 3])), Some(3));
        assert_eq!(next_in_group(4, Some(0), 1, on(&[0, 3])), Some(3));
        assert_eq!(next_in_group(4, None, 1, on(&[2, 3])), Some(2));
        assert_eq!(next_in_group(4, None, -1, on(&[0, 1])), Some(1));
        assert_eq!(next_in_group(4, Some(0), 1, on(&[])), None);
        assert_eq!(next_in_group(0, None, 1, on(&[0])), None);
        assert_eq!(["F1", " *a ", "a & b", "", "^x"].map(with_any_modifiers), ["*F1", "*a", "a & b", "", "*^x"]);
    }
}
