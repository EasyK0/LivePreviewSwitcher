//! Small helpers around the Windows API.
use crate::settings::Rect4;
use std::ptr::{null, null_mut};
use std::sync::LazyLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn message(owner: HWND, text: &str, flags: u32) -> i32 {
    // SAFETY: both strings live until the call returns
    unsafe { MessageBoxW(owner, wide(text).as_ptr(), wide("EVE-X-Preview").as_ptr(), flags | MB_SETFOREGROUND) }
}
/// Lets the user pick a file. None = cancelled. `filter`: pairs of name and pattern, each with a zero behind it.
pub fn pick_file(owner: HWND, filter: &str, title: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut file = [0u16; 1024];
    let (filter, title) = (wide(filter), wide(title));
    // SAFETY: the structure and all texts live until the call returns, the buffer is as long as stated
    unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = file.as_mut_ptr();
        o.nMaxFile = file.len() as u32;
        o.lpstrTitle = title.as_ptr();
        o.Flags = OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR | OFN_EXPLORER;
        if GetOpenFileNameW(&mut o) == 0 {
            return None;
        }
    }
    let len = file.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&file[..len]).into())
}
pub fn pick_folder(owner: HWND) -> Option<String> {
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
    use windows_sys::Win32::UI::Shell::*;
    let mut path = [0u16; 1024];
    // SAFETY: the structure and the texts live until the calls return; the returned list is freed
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut b: BROWSEINFOW = std::mem::zeroed();
        b.hwndOwner = owner;
        b.lpszTitle = windows_sys::w!("Choose a folder");
        b.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let id = SHBrowseForFolderW(&b);
        if id.is_null() {
            return None;
        }
        let ok = SHGetPathFromIDListEx(id, path.as_mut_ptr(), path.len() as u32, GPFIDL_DEFAULT) != 0;
        CoTaskMemFree(id as _);
        if !ok {
            return None;
        }
    }
    let len = path.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&path[..len]))
}
pub fn window_text(h: HWND) -> String {
    // SAFETY: the buffer is as long as stated
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(h).max(0) as usize + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}
pub fn window_rect(h: HWND) -> Rect4 {
    let mut r = RECT::default();
    // SAFETY: r is valid for writing
    unsafe { GetWindowRect(h, &mut r) };
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}
/// Moves a window without activating it or changing the stacking order.
pub fn place(h: HWND, r: Rect4) {
    // SAFETY: plain call, a bad handle only fails
    unsafe { SetWindowPos(h, null_mut(), r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER) };
}
pub fn show(h: HWND, visible: bool) {
    // SAFETY: as above
    unsafe { ShowWindow(h, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
}
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: p is valid for writing
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}
/// Where on the screen a mouse message with this `lParam` came from. The mouse can have moved on when the program was busy.
pub fn mouse_of(h: HWND, l: isize) -> (i32, i32) {
    let mut p = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
    // SAFETY: p is valid for writing
    unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(h, &mut p) };
    (p.x, p.y)
}
/// The window in front. When a program hangs, Windows puts a picture of its window in its place; then the real one counts.
pub fn front() -> HWND {
    type Real = unsafe extern "system" fn(HWND) -> HWND;
    static REAL: LazyLock<Option<Real>> = LazyLock::new(|| {
        // SAFETY: the function has this signature in every Windows since Vista; it is looked up because it is not documented
        unsafe { std::mem::transmute(GetProcAddress(GetModuleHandleW(windows_sys::w!("user32.dll")), windows_sys::s!("HungWindowFromGhostWindow"))) }
    });
    // SAFETY: state queries
    unsafe {
        let fg = GetForegroundWindow();
        REAL.map(|real| real(fg)).filter(|h| !h.is_null()).unwrap_or(fg)
    }
}
/// The file name of the game. The end-to-end tests have another one, or Windows would take their windows for a game.
pub fn game_exe() -> &'static str {
    if cfg!(debug_assertions) && std::env::var_os("LPS_TEST_LOGS").is_some() { "testgame.exe" } else { "exefile.exe" }
}
/// Does the window belong to the game? None = Windows did not tell.
pub fn is_game(h: HWND) -> Option<bool> {
    exe_name(h).map(|n| n == game_exe())
}
pub fn is_desktop(h: HWND) -> bool {
    let mut name = [0; 16];
    // SAFETY: the buffer lives until the call returns
    let n = unsafe { GetClassNameW(h, name.as_mut_ptr(), name.len() as i32) };
    ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&name[..n as usize]).as_str())
}
pub fn process_of(h: HWND) -> u32 {
    let mut id = 0;
    // SAFETY: the number lives until the call returns
    unsafe { GetWindowThreadProcessId(h, &mut id) };
    id
}
/// Computing time so far in 100 ns and memory in bytes of a process.
pub fn usage(process: u32) -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    // SAFETY: the handle is closed, everything is as large as stated
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if p.is_null() {
            return None;
        }
        let (mut unused, mut kernel, mut user) = ([FILETIME::default(); 2], FILETIME::default(), FILETIME::default());
        let mut memory = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..std::mem::zeroed() };
        let [start, end] = &mut unused;
        let ok = GetProcessTimes(p, start, end, &mut kernel, &mut user) != 0 && K32GetProcessMemoryInfo(p, &mut memory, memory.cb) != 0;
        CloseHandle(p);
        let time = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        ok.then(|| (time(kernel) + time(user), memory.WorkingSetSize as u64))
    }
}
/// File name of the program a window belongs to, in small letters.
fn exe_name(h: HWND) -> Option<String> {
    // SAFETY: the process handle is closed, the buffer is as long as stated
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_of(h));
        if p.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(p);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]).to_lowercase()).and_then(|p| p.rsplit('\\').next().map(String::from))
    }
}
/// Visible windows with a title of all other programs, from top to bottom: window, exe name, title.
pub fn program_windows() -> Vec<(HWND, String, String)> {
    unsafe extern "system" fn add(h: HWND, list: LPARAM) -> i32 {
        // SAFETY: the pointer passed below; state queries
        unsafe {
            if IsWindowVisible(h) != 0 && process_of(h) != GetCurrentProcessId() && GetWindowTextLengthW(h) > 0 {
                (*(list as *mut Vec<HWND>)).push(h);
            }
        }
        1
    }
    let mut list: Vec<HWND> = vec![];
    // SAFETY: the list lives until the call returns
    unsafe { EnumWindows(Some(add), &mut list as *mut _ as LPARAM) };
    list.into_iter().filter_map(|h| Some((h, exe_name(h)?, window_text(h)))).collect()
}
/// A PC that is switched off answers after 20 seconds only, too long for the main thread.
pub fn on_network(path: &str) -> bool {
    // SAFETY: the text ends with a zero
    unsafe { windows_sys::Win32::UI::Shell::PathIsNetworkPathW(wide(path).as_ptr()) != 0 }
}
/// The folder somebody entered, or `sub` in it when that is there: `EVE\logs` counts too.
pub fn entered_dir(folder: &str, sub: &str) -> std::path::PathBuf {
    let (own, inside) = (std::path::PathBuf::from(folder), std::path::Path::new(folder).join(sub));
    if inside.is_dir() { inside } else { own }
}
/// `sub` in the EVE logs folder, in Documents or, when that was moved, in the user folder.
pub fn logs_dir(sub: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    // the end-to-end tests bring their own logs
    if cfg!(debug_assertions)
        && let Some(d) = std::env::var_os("LPS_TEST_LOGS")
    {
        return Some(PathBuf::from(d).join(sub)).filter(|d| d.is_dir());
    }
    // SAFETY: the returned text is copied and then freed
    let documents = unsafe {
        let mut p = null_mut();
        let ok = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut p) == 0;
        let path = ok.then(|| {
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p as _);
        path
    };
    let home = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"));
    documents.into_iter().chain(home).map(|d| d.join("EVE").join("logs").join(sub)).find(|d| d.is_dir())
}
pub type WndProc = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;
pub fn register_class(name: &str, f: WndProc, background: windows_sys::Win32::Graphics::Gdi::HBRUSH) {
    let name = wide(name);
    // SAFETY: Windows copies the structure and the name
    unsafe {
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(f),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: LoadIconW(instance, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: background,
            lpszMenuName: null(),
            lpszClassName: name.as_ptr(),
        });
    }
}
