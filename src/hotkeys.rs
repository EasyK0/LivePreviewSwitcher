//! Hotkeys written the AutoHotkey way ("^Tab", "XButton2", "XButton1 & 1").
//! `Engine` decides what a key event does; `hook` feeds it from Windows on a thread of its own.
use crate::extra::Program;
use std::collections::HashMap;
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
    // variant New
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
    // variant New
    First(Vec<String>),
    Quick,
    Previous,
    LoggedIn,
    Login,
    Programs { id: String, programs: Vec<Program>, step: i32 },
    CloseActive,
    /// Command of the tray menu.
    Command(usize),
    Profile(String),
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
        if matches!(h.key.vk, 0x10..=0x12) && h.key.sc == 0 {
            // Ctrl, Alt or Shift alone: acts on release, so it still works together with other keys
            (h.up, h.tilde) = (true, true);
        }
        Ok(h)
    }
    fn mods_match(&self, mods: u8) -> bool {
        (0..4).all(|g| {
            let state = mods >> (2 * g) & 3;
            let side = self.side >> (2 * g) & 3;
            let any = self.any >> g & 1 == 1;
            state & side == side && (!any || state != 0) && (self.wild || any || state == side)
        })
    }
    /// Alt or Win is held: without another key press Windows would open a menu on release.
    pub fn needs_menu_mask(&self) -> bool {
        self.any & 0b1010 != 0 || (self.side | self.prefix.map_or(0, |p| p.mod_bits())) & 0b1100_1100 != 0
    }
}

/// Virtual key of a key name.
fn key(name: &str) -> Option<Key> {
    let vk = |vk: u16| Some(Key { vk, sc: 0, ext: None });
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return vk(c.to_ascii_uppercase() as u16);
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
        return if scan == -1 { None } else { vk(scan as u16 & 0xFF) };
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
    let twin = match n {
        "home" => 0x24,
        "end" => 0x23,
        "pgup" => 0x21,
        "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        _ => 0,
    };
    if twin != 0 {
        return Some(Key { vk: twin, sc: 0, ext: Some(!pad) });
    }
    if pad {
        return match n {
            "dot" => vk(0x6E),
            "div" => vk(0x6F),
            "mult" => vk(0x6A),
            "add" => vk(0x6B),
            "sub" => vk(0x6D),
            "clear" => vk(0x0C),
            "enter" => Some(Key { vk: 0x0D, sc: 0, ext: Some(true) }),
            _ => None,
        };
    }
    vk(match n {
        "lbutton" => 1,
        "rbutton" => 2,
        "ctrlbreak" => 3,
        "mbutton" => 4,
        "xbutton1" => 5,
        "xbutton2" => 6,
        "wheelup" => WHEEL_UP,
        "wheeldown" => WHEEL_DOWN,
        "wheelleft" => WHEEL_LEFT,
        "wheelright" => WHEEL_RIGHT,
        "backspace" | "bs" => 0x08,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "shift" => 0x10,
        "ctrl" | "control" => 0x11,
        "alt" => 0x12,
        "pause" => 0x13,
        "capslock" => 0x14,
        "escape" | "esc" => 0x1B,
        "space" => 0x20,
        "printscreen" => 0x2C,
        "help" => 0x2F,
        "lwin" => 0x5B,
        "rwin" => 0x5C,
        "appskey" => 0x5D,
        "sleep" => 0x5F,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "lshift" => 0xA0,
        "rshift" => 0xA1,
        "lctrl" | "lcontrol" => 0xA2,
        "rctrl" | "rcontrol" => 0xA3,
        "lalt" => 0xA4,
        "ralt" => 0xA5,
        "browser_back" => 0xA6,
        "browser_forward" => 0xA7,
        "browser_refresh" => 0xA8,
        "browser_stop" => 0xA9,
        "browser_search" => 0xAA,
        "browser_favorites" => 0xAB,
        "browser_home" => 0xAC,
        "volume_mute" => 0xAD,
        "volume_down" => 0xAE,
        "volume_up" => 0xAF,
        "media_next" => 0xB0,
        "media_prev" => 0xB1,
        "media_stop" => 0xB2,
        "media_play_pause" => 0xB3,
        "launch_mail" => 0xB4,
        "launch_media" => 0xB5,
        "launch_app1" => 0xB6,
        "launch_app2" => 0xB7,
        _ => return None,
    })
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

#[derive(Default)]
pub struct Engine {
    swallowed: HashMap<(u16, bool), u32>,
    /// Held first keys of "a & b" hotkeys: was a combination used, and the hotkey of the key itself.
    prefixes: Vec<(Event, bool, Option<usize>)>,
    /// The key that went down last.
    last: (u16, bool),
}
impl Engine {
    /// The hotkey list changed: indexes in `prefixes` are no longer valid.
    pub fn list_changed(&mut self) {
        for p in &mut self.prefixes {
            p.2 = None;
        }
    }
    /// `mods`: held modifiers, two bits (left, right) each for Ctrl, Alt, Shift, Win.
    pub fn on_event(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        if e.down { self.on_down(list, e, mods, live) } else { self.on_up(list, e, mods, live) }
    }
    fn on_down(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        self.last = e.id();
        self.prefixes.retain(|(pe, ..)| e.time.wrapping_sub(pe.time) < PREFIX_MAX);
        let repeat = self.swallowed.get(&e.id()).is_some_and(|t| e.time.wrapping_sub(*t) < REPEAT_MAX);
        let mods = mods & !Key { vk: e.vk, ..Key::default() }.mod_bits();
        if (Key { vk: e.vk, ..Key::default() }).mod_bits() == 0 {
            // held keys that are used together with another one do not act on their own when released
            self.prefixes.iter_mut().filter(|(pe, ..)| pe.id() != e.id()).for_each(|p| p.1 = true);
        }
        // second key of a combination
        for (i, h) in list.iter().enumerate() {
            let Some(p) = h.prefix else { continue };
            if !h.key.matches(&e) {
                continue;
            }
            let held = self.prefixes.iter().position(|(pe, ..)| p.matches(pe));
            if (held.is_some() || mods & p.mod_bits() != 0) && live(h) {
                if let Some(n) = held {
                    self.prefixes[n].0.time = e.time;
                    self.prefixes[n].1 = true;
                }
                return self.fired(h, i, e);
            }
        }
        // "a" wins over "a up", which acts on release, and the exact hotkey over one for any modifiers
        let solo = |up, wild| list.iter().position(|h| h.up == up && h.wild == wild && h.prefix.is_none() && h.key.matches(&e) && h.mods_match(mods) && live(h));
        let solo = solo(false, false).or_else(|| solo(false, true)).or_else(|| solo(true, false)).or_else(|| solo(true, true));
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
        // the wheel has no release
        if !h.tilde && !matches!(e.vk, WHEEL_UP..=WHEEL_RIGHT) {
            self.swallowed.insert(e.id(), e.time);
        }
        Outcome { swallow: !h.tilde, fire: (!h.up).then_some(i) }
    }
    fn on_up(&mut self, list: &[Hotkey], e: Event, mods: u8, live: impl Fn(&Hotkey) -> bool) -> Outcome {
        let own = Key { vk: e.vk, ..Key::default() }.mod_bits();
        // a modifier whose press got through (its hotkey only matched later) must not stay down
        let swallow = self.swallowed.remove(&e.id()).is_some() && mods & own == 0;
        let mods = mods & !own;
        let mut fire = None;
        if let Some(n) = self.prefixes.iter().position(|(pe, ..)| pe.id() == e.id()) {
            let (_, used, solo) = self.prefixes.remove(n);
            if !used {
                fire = solo.filter(|i| list.get(*i).is_some_and(&live));
            }
        } else {
            // Ctrl, Alt or Shift alone: not after Ctrl+C and the like
            let alone = self.last == e.id();
            fire = list.iter().position(|h| h.up && (alone || !matches!(h.key.vk, 0x10..=0x12)) && h.prefix.is_none() && h.key.matches(&e) && h.mods_match(mods) && live(h));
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
    fn names() {
        for (s, vk) in [("1", 0x31), ("a", 0x41), ("F12", 0x7B), ("f24", 0x87), ("xbutton1", 5), ("Numpad7", 0x67), ("NumpadAdd", 0x6B), ("Esc", 0x1B), ("vkE7", 0xE7), ("vk0x41", 0x41), ("^!Tab", 9), ("+^F1", 0x70), ("~*Space", 0x20)] {
            assert_eq!(hk(s).key.vk, vk, "{s}");
        }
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
    fn exact_wins_and_menu_mask() {
        let l = [hk("*1"), hk("^1"), hk("XButton1 & 2 up")];
        let mut e = Engine::default();
        assert_eq!(e.on_event(&l, ev(0x31, true, 0), LCTRL, |_| true).fire, Some(1));
        assert_eq!(e.on_event(&l, ev(0x31, true, 0), LALT, |_| true).fire, Some(0));
        e.on_event(&l, ev(5, true, 0), 0, |_| true);
        assert_eq!(e.on_event(&l, ev(0x32, true, 0), 0, |_| true).fire, Some(2));
        for (s, mask) in [("LWin & 1", true), ("Alt & 1", true), ("!1", true), ("Ctrl & 1", false), ("^+1", false)] {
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
