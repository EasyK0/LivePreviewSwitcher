//! The settings window. Control numbers: hundreds = page, e.g. 703 is on page 7.
use crate::app;
use crate::settings::{Settings, clean_title, convert_to_hex, text};
use crate::shared::SETTINGS_WINDOW;
use crate::win::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_ETCHEDHORZ, SS_NOPREFIX};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "EVE-X-Preview - Settings";
const GLOBAL: i32 = 1;
const PROFILE: i32 = 2;
/// Pages of the "Profile Settings:" list, from page 3 on.
const SECTIONS: [&str; 6] = ["Client Settings", "Custom Colors", "Hotkey Groups", "Hotkeys", "Thumbnail Settings", "Thumbnail Visibility"];
const LABEL: i32 = 99;
const FRAME: i32 = 98;

// not 1 and 2: Enter and Esc would press them
const BTN_GLOBAL: i32 = 3;
const BTN_PROFILE: i32 = 4;
const SCOPE: i32 = 102;
const SNAP_ON: i32 = 110;
const SNAP_OFF: i32 = 111;
const PROFILE_LIST: i32 = 201;
const PROFILE_DELETE: i32 = 202;
const PROFILE_NEW: i32 = 203;
const SECTION_LIST: i32 = 204;
const DONT_MINIMIZE: i32 = 303;
const COLOR_LISTS: [(i32, &str); 4] = [(402, "CharNames"), (403, "Bordercolor"), (404, "TextColor"), (405, "IABordercolor")];
const GROUP_LIST: i32 = 501;
const GROUP_DELETE: i32 = 502;
const GROUP_NEW: i32 = 503;
const GROUP_NAMES: i32 = 504;
const GROUP_FORWARDS: i32 = 505;
const GROUP_BACKWARDS: i32 = 506;
const KEY_NAMES: i32 = 601;
const KEY_KEYS: i32 = 602;
const ALL_BORDERS: i32 = 712;
const INACTIVE_WIDTH: i32 = 713;
const INACTIVE_COLOR: i32 = 714;
const HIDDEN_LIST: i32 = 801;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Switch,
    Text,
    Color,
}
/// Simple fields: control, setting, kind, needs a restart of the thumbnails.
const FIELDS: &[(i32, &[&str], Kind, bool)] = {
    use Kind::*;
    &[
        (101, &["g", "Suspend_Hotkeys_Hotkey"], Text, true),
        (103, &["g", "ThumbnailBackgroundColor"], Color, true),
        (104, &["g", "ThumbnailStartLocation", "x"], Text, false),
        (105, &["g", "ThumbnailStartLocation", "y"], Text, false),
        (106, &["g", "ThumbnailStartLocation", "width"], Text, false),
        (107, &["g", "ThumbnailStartLocation", "height"], Text, false),
        (108, &["g", "ThumbnailMinimumSize", "width"], Text, false),
        (109, &["g", "ThumbnailMinimumSize", "height"], Text, false),
        (112, &["g", "ThumbnailSnap_Distance"], Text, false),
        (113, &["g", "Minimize_Delay"], Text, false),
        (301, &["p", "Client Settings", "MinimizeInactiveClients"], Switch, false),
        (302, &["p", "Client Settings", "AlwaysMaximize"], Switch, false),
        (401, &["p", "Custom Colors", "cColorActive"], Switch, true),
        (701, &["p", "Thumbnail Settings", "ShowThumbnailTextOverlay"], Switch, true),
        (702, &["p", "Thumbnail Settings", "ThumbnailTextColor"], Color, true),
        (703, &["p", "Thumbnail Settings", "ThumbnailTextSize"], Text, true),
        (704, &["p", "Thumbnail Settings", "ThumbnailTextFont"], Text, true),
        (705, &["p", "Thumbnail Settings", "ThumbnailTextMargins", "x"], Text, true),
        (706, &["p", "Thumbnail Settings", "ThumbnailTextMargins", "y"], Text, true),
        (707, &["p", "Thumbnail Settings", "ClientHighligtColor"], Color, true),
        (708, &["p", "Thumbnail Settings", "ClientHighligtBorderthickness"], Text, true),
        (709, &["p", "Thumbnail Settings", "ShowClientHighlightBorder"], Switch, true),
        (710, &["p", "Thumbnail Settings", "HideThumbnailsOnLostFocus"], Switch, true),
        (711, &["p", "Thumbnail Settings", "ThumbnailOpacity"], Text, true),
        (715, &["p", "Thumbnail Settings", "ShowThumbnailsAlwaysOnTop"], Switch, true),
        (ALL_BORDERS, &["p", "Thumbnail Settings", "ShowAllColoredBorders"], Switch, true),
        (INACTIVE_WIDTH, &["p", "Thumbnail Settings", "InactiveClientBorderthickness"], Text, true),
        (INACTIVE_COLOR, &["p", "Thumbnail Settings", "InactiveClientBorderColor"], Color, true),
    ]
};

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// The program itself is changing the controls: their change messages are not user input.
    static LOADING: Cell<bool> = const { Cell::new(false) };
    static RESTART: Cell<bool> = const { Cell::new(false) };
    /// Shown page: GLOBAL or PROFILE.
    static PAGE: Cell<i32> = const { Cell::new(GLOBAL) };
    /// Control to return to when the window becomes active again.
    static FOCUS: Cell<HWND> = const { Cell::new(null_mut()) };
    static ANSWER: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn ctl(id: i32) -> HWND {
    // SAFETY: a missing control gives a null handle
    unsafe { GetDlgItem(WINDOW.get(), id) }
}
fn send(id: i32, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: callers pass pointers that live until the call returns
    unsafe { SendMessageW(ctl(id), msg, w, l) }
}
fn get(id: i32) -> String {
    window_text(ctl(id)).replace('\r', "")
}
fn put(id: i32, text: &str) {
    // SAFETY: the text lives until the call returns
    unsafe { SetWindowTextW(ctl(id), wide(&text.replace('\n', "\r\n")).as_ptr()) };
}
fn enable(id: i32, on: bool) {
    // SAFETY: our own control
    unsafe { EnableWindow(ctl(id), on as i32) };
}
fn check(id: i32, on: bool) {
    send(id, BM_SETCHECK, on as usize, 0);
}
fn checked(id: i32) -> bool {
    send(id, BM_GETCHECK, 0, 0) == 1
}
fn fill_list(id: i32, items: &[String], selected: Option<&str>) {
    send(id, CB_RESETCONTENT, 0, 0);
    for i in items {
        send(id, CB_ADDSTRING, 0, wide(i).as_ptr() as isize);
    }
    let n = selected.and_then(|s| items.iter().position(|i| i == s));
    send(id, CB_SETCURSEL, n.unwrap_or(usize::MAX), 0);
}
fn ask(text: &str, flags: u32) -> i32 {
    message(WINDOW.get(), text, flags)
}
fn settings() -> Settings {
    app::with(|a| a.settings.clone()).expect("no program call is active while the settings window handles input")
}
fn store(path: &[&str], value: Value) {
    app::with(|a| {
        a.settings.set(path, value);
        a.changed();
    });
}
fn lines(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim().to_string()).collect()
}
/// "1: Name" lines for the custom colour lists.
fn numbered(list: &[String]) -> String {
    list.iter().enumerate().map(|(i, v)| format!("{}: {v}", i + 1)).collect::<Vec<_>>().join("\n")
}
fn group() -> Option<String> {
    let name = get(GROUP_LIST);
    (!name.is_empty()).then_some(name)
}

pub fn open() {
    let h = WINDOW.get();
    if !h.is_null() {
        // SAFETY: our own window
        unsafe {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
        return;
    }
    register_class("LpsSettings", window_proc, (COLOR_BTNFACE + 1) as usize as HBRUSH);
    // SAFETY: a new window of this thread
    unsafe {
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let h = CreateWindowExW(WS_EX_CONTROLPARENT, windows_sys::w!("LpsSettings"), wide(TITLE).as_ptr(), style, 0, 0, 100, 100, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        WINDOW.set(h);
        SETTINGS_WINDOW.store(h as isize, Relaxed);
        LOADING.set(true);
        build(h);
        LOADING.set(false);
        RESTART.set(false);
        FOCUS.set(null_mut());
        load();
        show_page(GLOBAL, true);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
    }
}
pub fn close() {
    let h = WINDOW.get();
    if !h.is_null() {
        // SAFETY: our own window
        unsafe { DestroyWindow(h) };
    }
}
pub fn is_dialog_message(msg: &MSG) -> bool {
    let h = WINDOW.get();
    // SAFETY: valid message and window
    unsafe {
        // Esc in a list with several lines would close the whole window
        let list = || GetParent(msg.hwnd) == h && SendMessageW(msg.hwnd, WM_GETDLGCODE, 0, 0) & DLGC_WANTALLKEYS as isize != 0;
        !h.is_null() && (msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize && list() || IsDialogMessageW(h, msg) != 0)
    }
}

fn dpi() -> i32 {
    // SAFETY: the screen DC is released again
    unsafe {
        let dc = GetDC(null_mut());
        let d = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(null_mut(), dc);
        d
    }
}
fn gui_font(pt: i32, weight: i32) -> HFONT {
    // SAFETY: plain call; the few fonts live as long as the program
    unsafe { CreateFontW(-(pt * dpi() + 36) / 72, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 0, 0, windows_sys::w!("MS Shell Dlg")) }
}
fn new_control(parent: HWND, class: &str, text: &str, style: u32, (x, y, w, h): Rect, id: i32, font: HFONT) -> HWND {
    let s = |v: i32| (v * dpi() + 48) / 96;
    let edge = if class == "EDIT" || class == "SysListView32" { WS_EX_CLIENTEDGE } else { 0 };
    // SAFETY: strings live until the call returns
    unsafe {
        let c = CreateWindowExW(edge, wide(class).as_ptr(), wide(text).as_ptr(), WS_CHILD | style, s(x), s(y), s(w), s(h), parent, id as usize as HMENU, GetModuleHandleW(null()), null());
        SendMessageW(c, WM_SETFONT, font as usize, 0);
        c
    }
}
type Rect = (i32, i32, i32, i32);

thread_local!(static FONTS: [HFONT; 2] = [gui_font(10, 400), gui_font(10, 700)]);

fn build(parent: HWND) {
    let [normal, bold] = FONTS.with(|f| *f);
    let add = |class: &str, text: &str, style: u32, r: Rect, id: i32| new_control(parent, class, text, style, r, id, normal);
    let label = |page: i32, x, y, text: &str| _ = add("STATIC", text, SS_NOPREFIX, (x, y, text.len() as i32 * 8 + 10, 18), page * 100 + LABEL);
    let edit = |id, x, y, w| _ = add("EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, (x, y, w, 24), id);
    let memo = |id, r| _ = add("EDIT", "", WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL | ES_WANTRETURN) as u32, r, id);
    let switch = |id, x, y, text: &str| _ = add("BUTTON", text, WS_TABSTOP | BS_AUTOCHECKBOX as u32, (x, y, 80, 18), id);
    let button = |id, x, y, text: &str| _ = add("BUTTON", text, WS_TABSTOP, (x, y, 60, 26), id);
    let list = |id, x, y, w| _ = add("COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, (x, y, w, 300), id);
    let frame = |page: i32, w, h| _ = add("BUTTON", "", BS_GROUPBOX as u32, (20, 80, w, h), page * 100 + FRAME);
    let rule = |x, y, w| _ = add("STATIC", "", SS_ETCHEDHORZ, (x, y, w, 2), 299);

    for (id, x, text) in [(BTN_GLOBAL, 140, "Global Settings"), (BTN_PROFILE, 300, "Profile Settings")] {
        new_control(parent, "BUTTON", text, WS_VISIBLE | WS_TABSTOP, (x, 20, 120, 40), id, bold);
    }

    let row = |i: i32| 100 + 31 * i;
    for (i, t) in ["Suspend Hotkeys - Hotkey:", "Hotkey activation Scope:", "Thumbnail Background Color:", "Thumbnail Default Location:", "Thumbnail Minimum Size:", "Thumbnail Snap:", "Thumbnail Snap Distance:", "Minimize EVE Window Delay:"].iter().enumerate() {
        label(1, 35, row(i as i32), t);
    }
    edit(101, 265, row(0) - 3, 150);
    list(SCOPE, 265, row(1) - 4, 180);
    edit(103, 265, row(2) - 6, 120);
    label(1, 395, row(2), "Hex or RGB");
    for (id, x, t) in [(104, 267, "x:"), (105, 329, "y:"), (106, 391, "w:"), (107, 456, "h:")] {
        label(1, x, row(3), t);
        edit(id, x + 15, row(3) - 3, 40);
    }
    label(1, 267, row(4), "width:");
    edit(108, 306, row(4) - 3, 40);
    label(1, 354, row(4), "height:");
    edit(109, 398, row(4) - 3, 40);
    add("BUTTON", "On", WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON as u32, (267, row(5), 45, 18), SNAP_ON);
    add("BUTTON", "Off", BS_AUTORADIOBUTTON as u32, (317, row(5), 45, 18), SNAP_OFF);
    label(1, 267, row(6), "pixel:");
    edit(112, 304, row(6) - 3, 40);
    label(1, 267, row(7), "Milliseconds:");
    edit(113, 348, row(7) - 3, 40);
    frame(1, 500, 280);

    label(2, 58, 95, "Select Profile:");
    list(PROFILE_LIST, 28, 113, 200);
    button(PROFILE_DELETE, 388, 111, "Delete");
    button(PROFILE_NEW, 453, 111, "New");
    rule(43, 145, 460);
    label(2, 233, 151, "Profile Settings:");
    list(SECTION_LIST, 193, 172, 180);
    rule(150, 203, 260);

    let row = |i: i32| 220 + 31 * i;
    for (i, t) in ["Minimize Inactive Clients:", "Always Maximize Clients:", "Dont Minimize Clients:"].iter().enumerate() {
        label(3, 35, row(i as i32), t);
    }
    switch(301, 265, row(0), "On/Off");
    switch(302, 265, row(1), "On/Off");
    memo(DONT_MINIMIZE, (265, row(2), 220, 180));
    frame(3, 500, 400);

    label(4, 45, 220, "Custom Colors Active - On/Off");
    switch(401, 245, 220, " ON / Off");
    for (x, t) in [(35, "Character Name:"), (190, "Active Border Color:"), (325, "Text Color:"), (450, "Inactive Border Color:")] {
        label(4, x, 260, t);
    }
    for ((id, _), (x, w)) in COLOR_LISTS.iter().zip([(30, 150), (190, 120), (320, 120), (450, 120)]) {
        memo(*id, (x, 280, w, 250));
    }
    frame(4, 565, 480);

    label(5, 58, 210, "Select Group:");
    list(GROUP_LIST, 28, 228, 180);
    button(GROUP_DELETE, 390, 227, "Delete");
    button(GROUP_NEW, 455, 227, "New");
    memo(GROUP_NAMES, (28, 275, 250, 225));
    label(5, 320, 295, "Forwards Hotkey:");
    edit(GROUP_FORWARDS, 320, 315, 150);
    label(5, 320, 365, "Backwards Hotkey:");
    edit(GROUP_BACKWARDS, 320, 385, 150);
    frame(5, 500, 440);

    label(6, 115, 210, "Character Name:");
    memo(KEY_NAMES, (85, 230, 180, 350));
    label(6, 325, 210, "Hotkeys:");
    memo(KEY_KEYS, (275, 230, 180, 350));
    frame(6, 500, 530);

    for (i, t) in [
        "Show Thumbnail Text Overlay:",
        "Thumbnail Text Color:",
        "Thumbnail Text Size:",
        "Thumbnail Text Font:",
        "Thumbnail Text Margins:",
        "Client Highligt Color:",
        "Client Highligt Border Thickness:",
        "Show Client Highlight Border:",
        "Hide Thumbnails On Lost Focus:",
        "Thumbnail Opacity:",
        "Show Thumbnails AlwaysOnTop:",
        "Show All Borders:",
        "Inactive Client Border Thickness:",
        "Inactive Client Border Color:",
    ]
    .iter()
    .enumerate()
    {
        label(7, 35, row(i as i32), t);
    }
    switch(701, 265, row(0), "On/Off");
    edit(702, 265, row(1) - 3, 120);
    label(7, 390, row(1), "Hex or RGB");
    edit(703, 265, row(2) - 3, 30);
    edit(704, 265, row(3) - 3, 120);
    label(7, 265, row(4), "width px:");
    edit(705, 323, row(4) - 3, 40);
    label(7, 370, row(4), "height px:");
    edit(706, 430, row(4) - 3, 40);
    edit(707, 265, row(5) - 3, 120);
    label(7, 390, row(5), "Hex or RGB");
    label(7, 265, row(6), "px:");
    edit(708, 290, row(6) - 3, 30);
    switch(709, 265, row(7), "On/Off");
    switch(710, 265, row(8), "On/Off");
    label(7, 265, row(9), "%");
    edit(711, 283, row(9) - 3, 40);
    switch(715, 265, row(10), "On/Off");
    switch(ALL_BORDERS, 265, row(11), "On/Off");
    label(7, 265, row(12), "px:");
    edit(INACTIVE_WIDTH, 290, row(12) - 3, 30);
    edit(INACTIVE_COLOR, 265, row(13) - 3, 120);
    label(7, 390, row(13), "Hex or RGB");
    frame(7, 500, 580);

    label(8, 160, 210, "Select any Client to hide the Thumbnail");
    let h = add("SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SINGLESEL | LVS_NOSORTHEADER, (175, 240, 210, 420), HIDDEN_LIST);
    // SAFETY: the column text lives until the call returns
    unsafe {
        SendMessageW(h, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, LVS_EX_CHECKBOXES as isize);
        let mut name = wide("Client Name");
        let mut c: LVCOLUMNW = std::mem::zeroed();
        c.mask = LVCF_TEXT | LVCF_WIDTH;
        c.cx = 180 * dpi() / 96;
        c.pszText = name.as_mut_ptr();
        SendMessageW(h, LVM_INSERTCOLUMNW, 0, &c as *const _ as isize);
    }
    frame(8, 500, 610);

    fill_list(SCOPE, &["Global".into(), "If an EVE window is Active".into()], None);
    fill_list(SECTION_LIST, &SECTIONS.map(String::from), Some(SECTIONS[0]));
}

/// Fills all controls from the settings.
fn load() {
    let s = settings();
    LOADING.set(true);
    let on = |v: &Value| !matches!(text(v).as_str(), "" | "0" | "false");
    for (id, path, kind, _) in FIELDS {
        match kind {
            Kind::Switch => check(*id, on(s.get(path))),
            Kind::Text => put(*id, &text(s.get(path))),
            Kind::Color => put(*id, &convert_to_hex(&text(s.get(path)))),
        }
    }
    send(SCOPE, CB_SETCURSEL, !on(s.get(&["g", "Global_Hotkeys"])) as usize, 0);
    let snap = on(s.get(&["g", "ThumbnailSnap"]));
    check(SNAP_ON, snap);
    check(SNAP_OFF, !snap);
    fill_list(PROFILE_LIST, &s.profiles(), Some(&s.profile()));
    put(DONT_MINIMIZE, &s.list(&["p", "Client Settings", "Dont_Minimize_Clients"]).join("\n"));
    for (id, key) in COLOR_LISTS {
        put(id, &numbered(&s.list(&["p", "Custom Colors", "cColors", key])));
    }
    fill_list(GROUP_LIST, &s.keys(&["p", "Hotkey Groups"]), None);
    let keys = s.hotkeys();
    put(KEY_NAMES, &keys.iter().map(|k| k.0.as_str()).collect::<Vec<_>>().join("\n"));
    put(KEY_KEYS, &keys.iter().map(|k| k.1.as_str()).collect::<Vec<_>>().join("\n"));
    load_hidden(&s);
    // the Default profile cannot be changed
    let editable = s.profile() != "Default";
    each_control(|h, id| {
        if id >= 300 {
            // SAFETY: our own control
            unsafe { EnableWindow(h, editable as i32) };
        }
    });
    load_group();
    let borders = editable && checked(ALL_BORDERS);
    enable(INACTIVE_WIDTH, borders);
    enable(INACTIVE_COLOR, borders);
    LOADING.set(false);
}
fn load_hidden(s: &Settings) {
    let hidden = s.keys(&["p", "Thumbnail Visibility"]);
    send(HIDDEN_LIST, LVM_DELETEALLITEMS, 0, 0);
    // logged-in characters first, then hidden ones that are offline
    let mut names = app::with(|a| a.names()).unwrap_or_default();
    names.sort();
    names.extend(hidden.iter().filter(|h| !names.contains(h)).cloned().collect::<Vec<_>>());
    for (i, name) in names.iter().enumerate() {
        let mut w = wide(name);
        // SAFETY: the structures and the text live until the calls return
        unsafe {
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.iItem = i as i32;
            it.pszText = w.as_mut_ptr();
            send(HIDDEN_LIST, LVM_INSERTITEMW, 0, &it as *const _ as isize);
            it.stateMask = LVIS_STATEIMAGEMASK;
            it.state = (1 + hidden.contains(name) as u32) << 12;
            send(HIDDEN_LIST, LVM_SETITEMSTATE, i, &it as *const _ as isize);
        }
    }
}
fn load_group() {
    let g = group();
    if let Some(g) = &g {
        let s = settings();
        put(GROUP_NAMES, &s.list(&["p", "Hotkey Groups", g, "Characters"]).join("\n"));
        put(GROUP_FORWARDS, &text(s.get(&["p", "Hotkey Groups", g, "ForwardsHotkey"])));
        put(GROUP_BACKWARDS, &text(s.get(&["p", "Hotkey Groups", g, "BackwardsHotkey"])));
    }
    for id in [GROUP_NAMES, GROUP_FORWARDS, GROUP_BACKWARDS] {
        if g.is_none() {
            put(id, "");
        }
        enable(id, g.is_some());
    }
}

fn each_control(f: impl Fn(HWND, i32)) {
    // SAFETY: walks the child windows of our own window
    unsafe {
        let mut h = GetWindow(WINDOW.get(), GW_CHILD);
        while !h.is_null() {
            f(h, GetDlgCtrlID(h));
            h = GetWindow(h, GW_HWNDNEXT);
        }
    }
}
/// Shows one page and fits the window to it.
fn show_page(page: i32, center: bool) {
    PAGE.set(page);
    let section = send(SECTION_LIST, CB_GETCURSEL, 0, 0) as i32 + 3;
    let size = Cell::new((0, 0));
    let parent = WINDOW.get();
    each_control(|h, id| {
        let p = id / 100;
        let visible = p == 0 || p == page || page == PROFILE && p == section;
        // SAFETY: our own windows, valid pointers
        unsafe {
            ShowWindow(h, if visible { SW_SHOWNA } else { SW_HIDE });
            if visible && id % 100 == FRAME {
                let mut r = RECT::default();
                GetWindowRect(h, &mut r);
                MapWindowPoints(null_mut(), parent, &mut r as *mut RECT as *mut POINT, 2);
                let (w, h) = size.get();
                size.set((r.right.max(w), r.bottom.max(h)));
            }
        }
    });
    let (w, h) = size.get();
    let d = dpi();
    // SAFETY: our own window, valid pointers
    unsafe {
        let mut r = RECT { left: 0, top: 0, right: w + 25 * d / 96, bottom: h + 20 * d / 96 };
        AdjustWindowRectEx(&mut r, GetWindowLongPtrW(parent, GWL_STYLE) as u32, 0, 0);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (mut x, mut y, ..) = window_rect(parent);
        let mut area = RECT::default();
        if center {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as _, 0);
            x = (area.left + area.right - w) / 2;
            y = ((area.top + area.bottom - h) / 2).max(area.top);
        }
        SetWindowPos(parent, null_mut(), x, y, w, h, SWP_NOZORDER);
        InvalidateRect(parent, null(), 1);
    }
}

/// A control was used. `code` is its notification.
fn command(id: i32, code: u32) {
    let restart = |on: bool| RESTART.set(RESTART.get() || on);
    let changed = code == EN_CHANGE;
    let clicked = code == BN_CLICKED;
    let selected = code == CBN_SELCHANGE;
    if let Some((_, path, kind, needs)) = FIELDS.iter().find(|f| f.0 == id) {
        match kind {
            Kind::Switch if clicked => store(path, (checked(id) as i32).into()),
            Kind::Text if changed => store(path, get(id).trim().into()),
            Kind::Color if changed => store(path, convert_to_hex(get(id).trim()).into()),
            _ => return,
        }
        if id == ALL_BORDERS {
            enable(INACTIVE_WIDTH, checked(id));
            enable(INACTIVE_COLOR, checked(id));
        }
        return restart(*needs);
    }
    match id {
        BTN_GLOBAL if clicked => show_page(GLOBAL, false),
        BTN_PROFILE if clicked => {
            show_page(PROFILE, false);
            if settings().profiles().len() == 1 {
                ask("You need to create a profile first to change these settings (button \"New\").", MB_ICONINFORMATION);
            }
        }
        SCOPE if selected => {
            store(&["g", "Global_Hotkeys"], ((send(SCOPE, CB_GETCURSEL, 0, 0) == 0) as i32).into());
        }
        SNAP_ON | SNAP_OFF if clicked => store(&["g", "ThumbnailSnap"], ((id == SNAP_ON) as i32).into()),
        PROFILE_LIST if selected => {
            let name = get(PROFILE_LIST);
            store(&["g", "LastUsedProfile"], name.into());
            restart(true);
            load();
        }
        PROFILE_DELETE if clicked => {
            let name = get(PROFILE_LIST);
            if name == "Default" {
                ask("You cannot delete the default settings", MB_ICONINFORMATION);
                return;
            }
            app::with(|a| {
                a.settings.delete_profile(&name);
                a.changed();
            });
            restart(true);
            load();
        }
        PROFILE_NEW if clicked => new_profile(),
        SECTION_LIST if selected => show_page(PROFILE, false),
        DONT_MINIMIZE if changed => {
            let names: Vec<String> = get(id).split(['\n', ',']).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
            store(&["p", "Client Settings", "Dont_Minimize_Clients"], json!(names));
        }
        GROUP_LIST if selected => {
            LOADING.set(true);
            load_group();
            LOADING.set(false);
        }
        GROUP_DELETE if clicked => {
            if let Some(g) = group() {
                app::with(|a| {
                    a.settings.remove(&["p", "Hotkey Groups"], &g);
                    a.changed();
                });
                restart(true);
                load();
            }
        }
        GROUP_NEW if clicked => {
            let Some(name) = prompt("Create New Group", "Enter a Groupname") else { return };
            if settings().keys(&["p", "Hotkey Groups"]).contains(&name) {
                ask("A group with this name already exists", MB_ICONINFORMATION);
                return;
            }
            store(&["p", "Hotkey Groups", &name], json!({"Characters": [], "ForwardsHotkey": "", "BackwardsHotkey": ""}));
            restart(true);
            LOADING.set(true);
            fill_list(GROUP_LIST, &settings().keys(&["p", "Hotkey Groups"]), Some(&name));
            load_group();
            LOADING.set(false);
        }
        GROUP_NAMES | GROUP_FORWARDS | GROUP_BACKWARDS if changed => {
            let Some(g) = group() else { return };
            let (key, value) = match id {
                GROUP_NAMES => ("Characters", json!(lines(&get(id)).into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>())),
                GROUP_FORWARDS => ("ForwardsHotkey", get(id).trim().into()),
                _ => ("BackwardsHotkey", get(id).trim().into()),
            };
            store(&["p", "Hotkey Groups", &g, key], value);
            restart(true);
        }
        KEY_NAMES | KEY_KEYS if changed => {
            let keys = lines(&get(KEY_KEYS));
            let list: Vec<Value> = lines(&get(KEY_NAMES)).iter().enumerate().filter(|(_, n)| !n.is_empty()).map(|(i, n)| json!({ n.as_str(): keys.get(i).map_or("", String::as_str) })).collect();
            store(&["p", "Hotkeys"], Value::Array(list));
            restart(true);
        }
        _ => {
            if let Some((_, key)) = COLOR_LISTS.iter().find(|(c, _)| changed && *c == id) {
                color_list_changed(id, key);
                restart(true);
            }
        }
    }
}
/// The lists are shown with line numbers; new lines get theirs as soon as they appear.
fn color_list_changed(id: i32, key: &str) {
    let path = ["p", "Custom Colors", "cColors", key];
    let before = settings().list(&path).len();
    let mut list: Vec<String> = lines(&get(id))
        .iter()
        .map(|l| {
            let v = l.rsplit_once(':').map_or(l.as_str(), |(_, v)| v).trim();
            if key == "CharNames" { clean_title(v).to_string() } else { convert_to_hex(v) }
        })
        .collect();
    if get(id).ends_with('\n') {
        list.push(String::new());
    }
    store(&path, json!(list));
    if list.len() > before {
        let line = send(id, EM_LINEFROMCHAR, usize::MAX, 0);
        LOADING.set(true);
        put(id, &numbered(&list));
        LOADING.set(false);
        let start = send(id, EM_LINEINDEX, line as usize, 0);
        let end = start + send(id, EM_LINELENGTH, start as usize, 0);
        send(id, EM_SETSEL, end as usize, end);
        send(id, EM_SCROLLCARET, 0, 0);
    }
}
fn new_profile() {
    let Some(name) = prompt("Create New Profile", "Enter a Profile Name") else { return };
    let s = settings();
    if s.profiles().contains(&name) {
        ask("A profile with this name already exists", MB_ICONINFORMATION);
        return;
    }
    let copy = (s.profile() != "Default" || s.default_changed())
        && match ask("Do you want to use the current settings for the new profile?", MB_YESNO | MB_ICONQUESTION) {
            IDYES => true,
            IDNO => false,
            _ => return, // the settings window was closed meanwhile
        };
    app::with(|a| {
        a.settings.add_profile(&name, copy);
        a.changed();
    });
    RESTART.set(true);
    load();
}
fn hidden_changed(l: isize) {
    // SAFETY: Windows passes an NMLISTVIEW with LVN_ITEMCHANGED
    let n = unsafe { &*(l as *const NMLISTVIEW) };
    let state = |s: u32| s & LVIS_STATEIMAGEMASK;
    if n.uChanged & LVIF_STATE == 0 || state(n.uNewState) == state(n.uOldState) || state(n.uNewState) == 0 {
        return;
    }
    let mut buf = [0u16; 128];
    // SAFETY: the structure and the buffer live until the call returns
    let len = unsafe {
        let mut it: LVITEMW = std::mem::zeroed();
        it.pszText = buf.as_mut_ptr();
        it.cchTextMax = buf.len() as i32;
        send(HIDDEN_LIST, LVM_GETITEMTEXTW, n.iItem as usize, &it as *const _ as isize)
    };
    let name = String::from_utf16_lossy(&buf[..len as usize]);
    let hide = state(n.uNewState) == 2 << 12;
    app::with(|a| {
        if hide {
            a.settings.set(&["p", "Thumbnail Visibility", &name], 1.into());
        } else {
            a.settings.remove(&["p", "Thumbnail Visibility"], &name);
        }
        a.changed();
    });
    RESTART.set(true);
}

unsafe extern "system" fn window_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_COMMAND if l != 0 && !LOADING.get() => command((w & 0xFFFF) as i32, (w >> 16) as u32),
        WM_NOTIFY if !LOADING.get() => {
            // SAFETY: Windows passes an NMHDR
            let n = unsafe { &*(l as *const NMHDR) };
            if n.idFrom == HIDDEN_LIST as usize && n.code == LVN_ITEMCHANGED {
                hidden_changed(l);
            }
        }
        WM_ACTIVATE if w & 0xFFFF == WA_INACTIVE as usize => FOCUS.set(unsafe { GetFocus() }),
        // Tab in a list with several lines
        // SAFETY: our own controls
        WM_NEXTDLGCTL => _ = unsafe { SetFocus(if l & 0xFFFF != 0 { w as HWND } else { GetNextDlgTabItem(h, GetFocus(), (w != 0) as i32) }) },
        // SAFETY: a control that is gone only makes the call fail
        WM_SETFOCUS => unsafe {
            let last = FOCUS.get();
            SetFocus(if last.is_null() { GetNextDlgTabItem(h, null_mut(), 0) } else { last });
        },
        WM_DESTROY => {
            LOADING.set(true);
            WINDOW.set(null_mut());
            SETTINGS_WINDOW.store(0, Relaxed);
            if RESTART.replace(false) {
                app::with(|a| a.rebuild());
            }
        }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}

/// Small window asking for a name. None = cancelled or empty.
fn prompt(title: &str, text: &str) -> Option<String> {
    register_class("LpsPrompt", prompt_proc, (COLOR_BTNFACE + 1) as usize as HBRUSH);
    let owner = WINDOW.get();
    let [font, _] = FONTS.with(|f| *f);
    let s = |v: i32| v * dpi() / 96;
    ANSWER.set(None);
    // SAFETY: windows of this thread; the loop ends when the window is gone
    unsafe {
        let (x, y, w, _) = window_rect(owner);
        let mut r = RECT { left: 0, top: 0, right: s(260), bottom: s(110) };
        AdjustWindowRectEx(&mut r, WS_POPUP | WS_CAPTION, 0, WS_EX_DLGMODALFRAME);
        let (pw, ph) = (r.right - r.left, r.bottom - r.top);
        let h = CreateWindowExW(WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT, windows_sys::w!("LpsPrompt"), wide(title).as_ptr(), WS_POPUP | WS_CAPTION | WS_SYSMENU, x + (w - pw) / 2, y + s(120), pw, ph, owner, null_mut(), GetModuleHandleW(null()), null());
        new_control(h, "STATIC", text, WS_VISIBLE, (15, 12, 230, 18), 99, font);
        let edit = new_control(h, "EDIT", "", WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32, (15, 34, 230, 24), 10, font);
        new_control(h, "BUTTON", "OK", WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32, (75, 70, 80, 26), IDOK, font);
        new_control(h, "BUTTON", "Cancel", WS_VISIBLE | WS_TABSTOP, (165, 70, 80, 26), IDCANCEL, font);
        EnableWindow(owner, 0);
        ShowWindow(h, SW_SHOW);
        SetFocus(edit);
        let mut msg = std::mem::zeroed();
        while IsWindow(h) != 0 {
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                PostQuitMessage(0);
                return None;
            }
            if IsDialogMessageW(h, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    ANSWER.take().map(|a| a.trim().to_string()).filter(|a| !a.is_empty())
}
unsafe extern "system" fn prompt_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        let close = || {
            // the owner first, or Windows would activate another program
            EnableWindow(GetWindow(h, GW_OWNER), 1);
            DestroyWindow(h);
        };
        match m {
            WM_COMMAND if (w & 0xFFFF) as i32 == IDOK => {
                ANSWER.set(Some(window_text(GetDlgItem(h, 10))));
                close();
            }
            WM_COMMAND if (w & 0xFFFF) as i32 == IDCANCEL => close(),
            WM_CLOSE => close(),
            WM_SETFOCUS => _ = SetFocus(GetDlgItem(h, 10)),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    0
}
