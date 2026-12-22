//! Text on top of a thumbnail: character name, solar system and DPS.
use crate::win::wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

/// Pixels of this colour are see-through.
pub const KEY: COLORREF = 0x0001_0104;

#[derive(Clone, Default, PartialEq)]
pub struct Text {
    pub name: String,
    pub system: String,
    pub dps: String,
    pub font: String,
    pub size: i32,           // High only
    pub color: COLORREF,     // High only
    pub margin: (i32, i32),  // High only
}
thread_local! {
    /// Kept outside the program state: painting can happen inside other window calls.
    static TEXTS: RefCell<HashMap<HWND, Text>> = RefCell::default();
}
/// Repaints only when the text really changed.
pub fn set(hwnd: HWND, text: Text) {
    if TEXTS.with_borrow_mut(|t| t.insert(hwnd, text.clone())) != Some(text) {
        // SAFETY: only marks the window for painting
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}
pub fn remove(hwnd: HWND) {
    TEXTS.with_borrow_mut(|t| t.remove(&hwnd));
}

unsafe fn font(dc: HDC, name: &str, pt: i32, weight: i32) -> HFONT {
    unsafe {
        let height = -((pt * GetDeviceCaps(dc, LOGPIXELSY as i32)) as f64 / 72.0).round() as i32;
        CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 6, 0, wide(name).as_ptr())
    }
}
/// The font itself, or the system's dialog font when it is not installed.
unsafe fn installed(dc: HDC, name: &str) -> String {
    unsafe {
        let f = font(dc, name, 10, 400);
        let old = SelectObject(dc, f);
        let mut buf = [0u16; 64];
        let n = GetTextFaceW(dc, buf.len() as i32, buf.as_mut_ptr());
        SelectObject(dc, old);
        DeleteObject(f);
        let face = String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize]);
        if face.eq_ignore_ascii_case(name) { name } else { "MS Shell Dlg" }.to_string()
    }
}
unsafe fn measure(dc: HDC, text: &[u16], name: &str, pt: i32) -> SIZE {
    unsafe {
        let f = font(dc, name, pt, 700);
        let old = SelectObject(dc, f);
        let mut s = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut s);
        SelectObject(dc, old);
        DeleteObject(f);
        s
    }
}
/// Largest font size at which the text fits, and its height in pixels.
unsafe fn fit(dc: HDC, text: &str, name: &str, max_w: i32, max_h: i32) -> (i32, i32) {
    let text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() || max_w < 4 {
        return (6, 0);
    }
    unsafe {
        let big = measure(dc, &text, name, 100);
        let mut pt = (100 * max_w / big.cx.max(1)).min(100 * max_h / big.cy.max(1)).max(4);
        let mut m = measure(dc, &text, name, pt);
        for _ in 0..6 {
            if m.cx <= max_w || pt <= 4 {
                break;
            }
            pt -= 1;
            m = measure(dc, &text, name, pt);
        }
        (pt, m.cy)
    }
}
unsafe fn draw(dc: HDC, text: &str, font_name: &str, (pt, weight): (i32, i32), mut r: RECT, format: DRAW_TEXT_FORMAT) {
    if text.is_empty() {
        return; // DrawTextW reads the text pointer even for 0 characters
    }
    unsafe {
        let f = font(dc, font_name, pt, weight);
        let old = SelectObject(dc, f);
        let text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut r, format | DT_NOPREFIX);
        SelectObject(dc, old);
        DeleteObject(f);
    }
}

pub unsafe fn paint(hwnd: HWND) {
    let mut t = TEXTS.with_borrow(|t| t.get(&hwnd).cloned()).unwrap_or_default();
    unsafe {
        let mut ps = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right, rc.bottom);
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w.max(1), h.max(1));
        let old = SelectObject(dc, bmp);
        let brush = CreateSolidBrush(KEY);
        FillRect(dc, &rc, brush);
        DeleteObject(brush);
        SetBkMode(dc, TRANSPARENT as i32);
        t.font = installed(dc, &t.font);
        if cfg!(feature = "systems") {
            // white text sized to the thumbnail: name at the top, system at the bottom, DPS in the middle
            SetTextColor(dc, 0xFFFFFF);
            let pad = ((w as f64 * 0.04).round() as i32).max(2);
            let avail = w - 2 * pad;
            let y0 = ((h as f64 * 0.02).round() as i32).max(1);
            let line = |y, height| RECT { left: pad, top: y, right: pad + avail, bottom: y + height + 2 };
            if cfg!(feature = "dps") {
                let slot = (h as f64 * 0.28).round() as i32;
                let (pt, nh) = fit(dc, &t.name, &t.font, avail, slot);
                draw(dc, &t.name, &t.font, (pt, 700), line(y0, nh), DT_CENTER | DT_SINGLELINE);
                let (pt, sh) = fit(dc, &t.system, &t.font, avail, slot);
                draw(dc, &t.system, &t.font, (pt, 700), line(h - y0 - sh - 2, sh), DT_CENTER | DT_SINGLELINE);
                let (pt, dh) = fit(dc, "88888 DPS", &t.font, avail, (h - 2 * (y0 + slot + 2)).max(8));
                draw(dc, &t.dps, &t.font, (pt, 700), line((h - dh) / 2, dh), DT_CENTER | DT_SINGLELINE);
            } else {
                let slot = (h as f64 * 0.30).round() as i32;
                let (pt, nh) = fit(dc, &t.name, &t.font, avail, slot);
                draw(dc, &t.name, &t.font, (pt, 700), line(y0, nh), DT_CENTER | DT_SINGLELINE);
                let (pt, sh) = fit(dc, &t.system, &t.font, avail, (h - 2 * (y0 + slot + 2)).max(8));
                draw(dc, &t.system, &t.font, (pt, 700), line((h - sh) / 2, sh), DT_CENTER | DT_SINGLELINE);
            }
        } else {
            SetTextColor(dc, t.color);
            let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
            let r = RECT { left: t.margin.0 * dpi / 96, top: t.margin.1 * dpi / 96, right: w, bottom: h };
            draw(dc, &t.name, &t.font, (t.size, 500), r, DT_WORDBREAK);
        }
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}
