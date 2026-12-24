//! A made-up game window for tests. Run it from a copy named exefile.exe (testgame.exe in the end-to-end tests):
//!   exefile.exe <window title> <number> [log file]
//! The log file gets every key, mouse button and system command that reaches the window.
#![windows_subsystem = "windows"]
use std::io::Write;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const HANG: u32 = WM_APP + 1;
const NAP: u32 = WM_APP + 2;
static TIRED: AtomicU32 = AtomicU32::new(0);
static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let kind = match m {
        WM_KEYDOWN => "down",
        WM_KEYUP => "up",
        // Windows sends these while it thinks that Alt is held
        WM_SYSKEYDOWN => "alt-down",
        WM_SYSKEYUP => "alt-up",
        WM_HOTKEY => "hotkey",
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => "mouse",
        WM_SYSCOMMAND => "command",
        _ => "",
    };
    if !kind.is_empty()
        && let Some(f) = LOG.lock().unwrap().as_mut()
    {
        let _ = writeln!(f, "{kind} {w:X}");
    }
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = std::mem::zeroed();
                let dc = BeginPaint(h, &mut ps);
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                let mut title = [0u16; 200];
                let n = GetWindowTextW(h, title.as_mut_ptr(), 200);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0xFFFFFF);
                DrawTextW(dc, title.as_ptr(), n, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                EndPaint(h, &ps);
                0
            }
            WM_SETTEXT => {
                InvalidateRect(h, null(), 1);
                DefWindowProcW(h, m, w, l)
            }
            // hangs for a while
            HANG => {
                Sleep(w as u32);
                0
            }
            // hangs right after its next answer
            NAP => {
                TIRED.store(w as u32, Relaxed);
                0
            }
            WM_NULL if TIRED.load(Relaxed) > 0 => {
                ReplyMessage(0);
                Sleep(TIRED.swap(0, Relaxed));
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: i32 = args[2].parse().unwrap();
    if let Some(p) = args.get(3) {
        *LOG.lock().unwrap() = Some(std::fs::File::create(p).unwrap());
    }
    unsafe {
        let class = windows_sys::w!("trinityWindow");
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(null()),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush([0x412A1B, 0x331B2D, 0x2B3313, 0x14263A][n as usize % 4]),
            lpszMenuName: null(),
            lpszClassName: class,
        });
        let h = CreateWindowExW(0, class, wide(&args[1]).as_ptr(), WS_OVERLAPPEDWINDOW, 300 + n * 20, 360 + n * 10, 800, 450, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        ShowWindow(h, SW_SHOWNOACTIVATE);
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}
