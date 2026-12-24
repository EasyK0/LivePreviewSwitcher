//! Low-level keyboard and mouse hooks on a thread of their own, so a busy main thread never delays input.
//! Only the kinds of hook that some hotkey needs are installed.
use crate::hotkeys::{Engine, Event, WHEEL_DOWN, WHEEL_LEFT, WHEEL_RIGHT, WHEEL_UP};
use crate::shared::{APP_HOTKEY, HOTKEYS, live, lock, post};
use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, keybd_event};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Marks the program's own vkE8 presses.
pub const OWN_INPUT: usize = 0x4C50_5357;
/// Marks a key release that is only meant for Windows itself, see `keyboard`.
const OWN_RELEASE: usize = 0x4C50_5358;
/// Scan codes of keys that nobody has pressed: the left Ctrl that Windows adds to AltGr, and the Shift keys it
/// lets go for a moment for the number pad.
const NOT_PRESSED: [u32; 3] = [0x21D, 0x22A, 0x236];
static THREAD: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::default();
    static NOTCH: RefCell<Notch> = RefCell::default();
}

/// A smooth wheel or a touchpad sends one notch in small parts. The first part counts as the press,
/// the others go the same way.
#[derive(Default)]
struct Notch {
    vk: u16,
    sum: i32,
    time: u32,
    swallowed: bool,
}
impl Notch {
    /// True = the notch goes on, false = a new one.
    fn goes_on(&mut self, vk: u16, size: i32, time: u32) -> bool {
        let same = vk == self.vk && time.wrapping_sub(self.time) < 300 && self.sum + size <= WHEEL_DELTA as i32;
        self.sum = if same { self.sum + size } else { size };
        (self.vk, self.time) = (vk, time);
        same
    }
}

fn mods() -> u8 {
    [0xA2, 0xA3, 0xA4, 0xA5, 0xA0, 0xA1, 0x5B, 0x5C]
        .iter()
        .enumerate()
        // SAFETY: plain state query
        .fold(0, |m, (i, vk)| m | ((unsafe { GetAsyncKeyState(*vk) } < 0) as u8) << i)
}
/// True = the event must not reach other programs.
fn handle(e: Event) -> bool {
    let list = Arc::clone(&lock(&HOTKEYS));
    let (out, held) = ENGINE.with_borrow_mut(|en| (en.on_event(&list, e, mods(), live), en.held));
    if let Some(i) = out.fire
        && !list[i].pending.swap(true, Relaxed)
    {
        post(APP_HOTKEY, i | (held as usize) << 16, Arc::as_ptr(&list) as isize);
    }
    out.swallow
}
unsafe extern "system" fn keyboard(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 {
        // SAFETY: Windows passes a KBDLLHOOKSTRUCT
        let k = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        if k.dwExtraInfo == OWN_RELEASE {
            return 1;
        }
        if k.dwExtraInfo != OWN_INPUT && !NOT_PRESSED.contains(&k.scanCode) {
            let sc = (k.scanCode as u16 & 0xFF) | ((k.flags & LLKHF_EXTENDED != 0) as u16 * 0x100);
            let down = matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if handle(Event { vk: k.vkCode as u16, sc, down, time: k.time }) {
                let (vk, held) = (k.vkCode as u8, unsafe { GetAsyncKeyState(k.vkCode as i32) } < 0);
                if down && !held && matches!(vk, 0xA0..=0xA5 | 0x5B | 0x5C) {
                    // Windows can go on treating the next keys as Alt+key although it never got the Alt key.
                    // AutoHotkey found that a release puts this right; it goes no further than this hook.
                    let ext = if sc & 0x100 != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
                    unsafe { keybd_event(vk, k.scanCode as u8, KEYEVENTF_KEYUP | ext, OWN_RELEASE) };
                }
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
unsafe extern "system" fn mouse(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 && w as u32 != WM_MOUSEMOVE {
        // SAFETY: Windows passes a MSLLHOOKSTRUCT
        let m = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
        let high = (m.mouseData >> 16) as i16;
        let x = if high == 1 { 5 } else { 6 };
        let key = match w as u32 {
            WM_LBUTTONDOWN => Some((1, true)),
            WM_LBUTTONUP => Some((1, false)),
            WM_RBUTTONDOWN => Some((2, true)),
            WM_RBUTTONUP => Some((2, false)),
            WM_MBUTTONDOWN => Some((4, true)),
            WM_MBUTTONUP => Some((4, false)),
            WM_XBUTTONDOWN => Some((x, true)),
            WM_XBUTTONUP => Some((x, false)),
            WM_MOUSEWHEEL => Some((if high > 0 { WHEEL_UP } else { WHEEL_DOWN }, true)),
            WM_MOUSEHWHEEL => Some((if high > 0 { WHEEL_RIGHT } else { WHEEL_LEFT }, true)),
            _ => None,
        };
        let wheel = matches!(w as u32, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
        if let Some((vk, down)) = key {
            let part = wheel && NOTCH.with_borrow_mut(|n| n.goes_on(vk, i32::from(high).abs(), m.time));
            let swallow = if part { NOTCH.with_borrow(|n| n.swallowed) } else { handle(Event { vk, sc: 0, down, time: m.time }) };
            if wheel {
                NOTCH.with_borrow_mut(|n| n.swallowed = swallow);
            }
            if swallow {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}

/// Call after changing `HOTKEYS`.
pub fn list_changed() {
    let id = THREAD.load(Relaxed);
    if id != 0 {
        // SAFETY: a message to our own thread
        unsafe { PostThreadMessageW(id, WM_APP, 0, 0) };
    }
}
pub fn start() {
    std::thread::spawn(|| unsafe {
        let mut msg = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE); // creates the message queue
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let (mut kb, mut ms): (HHOOK, HHOOK) = (null_mut(), null_mut());
        PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0);
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message != WM_APP {
                continue;
            }
            let list = Arc::clone(&lock(&HOTKEYS));
            ENGINE.with_borrow_mut(Engine::list_changed);
            let keys = || list.iter().flat_map(|h| std::iter::once(h.key).chain(h.prefix));
            let set = |hook: &mut HHOOK, want: bool, kind, f| {
                let want = want || ENGINE.with_borrow(|e| e.waits_for(kind == WH_MOUSE_LL));
                if want && hook.is_null() {
                    *hook = SetWindowsHookExW(kind, Some(f), GetModuleHandleW(std::ptr::null()), 0);
                } else if !want && !hook.is_null() {
                    UnhookWindowsHookEx(*hook);
                    *hook = null_mut();
                }
            };
            set(&mut kb, keys().any(|k| !k.is_mouse()), WH_KEYBOARD_LL, keyboard);
            set(&mut ms, keys().any(|k| k.is_mouse()) || list.iter().any(|h| h.is_modifier_alone()), WH_MOUSE_LL, mouse);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Notch, WHEEL_DOWN, WHEEL_UP};

    #[test]
    fn one_press_for_each_notch() {
        let presses = |parts: &[(u16, i32, u32)]| {
            let mut n = Notch::default();
            parts.iter().filter(|p| !n.goes_on(p.0, p.1, p.2)).count()
        };
        let smooth: Vec<_> = (0..24).map(|i| (WHEEL_DOWN, 15, 1000 + i * 8)).collect();
        assert_eq!(presses(&smooth), 3);
        assert_eq!(presses(&[(WHEEL_DOWN, 120, 5), (WHEEL_DOWN, 120, 6), (WHEEL_DOWN, 240, 7), (WHEEL_DOWN, 120, 8)]), 4);
        // another direction, and a pause
        assert_eq!(presses(&[(WHEEL_DOWN, 30, 5), (WHEEL_UP, 30, 6), (WHEEL_UP, 30, 7), (WHEEL_UP, 30, 400)]), 3);
    }
}
