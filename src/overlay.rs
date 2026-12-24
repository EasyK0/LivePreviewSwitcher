//! Text on top of a thumbnail: character name, solar system, DPS and other figures.
use crate::canvas::swapped;
use crate::win::wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

/// Pixels of this colour are see-through.
pub const KEY: COLORREF = 0x0001_0104;
const STRIP: COLORREF = 0x0012_0E0C;
const SMALL: COLORREF = 0x00BE_B6B0;

#[derive(Clone, Default, PartialEq)]
pub struct Text {
    pub name: String,
    pub system: String,
    pub dps: String,
    pub types: String,
    pub event: String,
    /// Large figures and the small ones next to them, one line each.
    pub figures: Vec<(String, String)>,
    /// On a dark strip at the bottom, above a border of this width. None = as lines in the picture.
    pub strip: Option<i32>,
    pub system_color: Option<u32>, // 0xRRGGBB
    pub fit: bool,
    pub font: String,
    pub size: i32,
    pub color: COLORREF,
    pub margin: (i32, i32),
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
/// The text of a window on one that is `by` times as large.
pub fn enlarge(from: HWND, to: HWND, by: f64) {
    if let Some(t) = TEXTS.with_borrow(|t| t.get(&from).cloned()) {
        let times = |n: i32| (n as f64 * by).round() as i32;
        set(to, Text { size: times(t.size), margin: (times(t.margin.0), times(t.margin.1)), ..t });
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
        unsafe extern "system" fn found(_: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, any: LPARAM) -> i32 {
            // SAFETY: the pointer passed below
            unsafe { *(any as *mut bool) = true };
            0
        }
        let mut f: LOGFONTW = std::mem::zeroed();
        f.lfCharSet = DEFAULT_CHARSET;
        // a name takes at most 31 characters
        for (to, c) in f.lfFaceName[..31].iter_mut().zip(name.encode_utf16()) {
            *to = c;
        }
        let mut any = false;
        // Windows knows a font by its English and by its local name
        EnumFontFamiliesExW(dc, &f, Some(found), &mut any as *mut _ as LPARAM, 0);
        if any && !name.is_empty() { name } else { "MS Shell Dlg" }.to_string()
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
unsafe fn draw(dc: HDC, text: &str, font_name: &str, style: (i32, i32), mut r: RECT, format: DRAW_TEXT_FORMAT) {
    unsafe { draw_or_measure(dc, text, font_name, style, &mut r, format) };
}
unsafe fn draw_or_measure(dc: HDC, text: &str, font_name: &str, (pt, weight): (i32, i32), r: &mut RECT, format: DRAW_TEXT_FORMAT) {
    if text.is_empty() {
        return; // DrawTextW reads the text pointer even for 0 characters
    }
    unsafe {
        let f = font(dc, font_name, pt, weight);
        let old = SelectObject(dc, f);
        let text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(dc, text.as_ptr(), text.len() as i32, r, format | DT_NOPREFIX);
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
        // the other lines are above the strip
        let h = t.strip.map_or(h, |border| h - strip(dc, &std::mem::take(&mut t.figures), &t.font, (w, h), border));
        let system_color = t.system_color.map(swapped);
        if !t.fit {
            lines(dc, &t, w, h, system_color.unwrap_or(t.color));
        } else {
            // white text sized to the thumbnail: name at the top, system at the bottom, DPS in the middle
            SetTextColor(dc, 0xFFFFFF);
            let pad = ((w as f64 * 0.04).round() as i32).max(2);
            let avail = w - 2 * pad;
            let y0 = ((h as f64 * 0.02).round() as i32).max(1);
            let line = |y, height| RECT { left: pad, top: y, right: pad + avail, bottom: y + height + 2 };
            let slot = (h as f64 * 0.28).round() as i32;
            let (pt, nh) = fit(dc, &t.name, &t.font, avail, slot);
            draw(dc, &t.name, &t.font, (pt, 700), line(y0, nh), DT_CENTER | DT_SINGLELINE);
            let (pt, sh) = fit(dc, &t.system, &t.font, avail, slot);
            SetTextColor(dc, system_color.unwrap_or(0xFFFFFF));
            draw(dc, &t.system, &t.font, (pt, 700), line(h - y0 - sh - 2, sh), DT_CENTER | DT_SINGLELINE);
            SetTextColor(dc, 0xFFFFFF);
            // an alert, or the DPS with the damage types below
            let room = (h - 2 * (y0 + slot + 2)).max(8);
            if !t.figures.is_empty() {
                let dps = [&t.dps, &t.types].map(|d| if t.event.is_empty() { d.clone() } else { String::new() });
                let all: Vec<String> = [t.event.clone()].into_iter().chain(dps).filter(|l| !l.is_empty()).chain(t.figures.iter().map(joined)).collect();
                let each = room / all.len() as i32;
                let sizes: Vec<(i32, i32)> = all.iter().map(|l| fit(dc, l, &t.font, avail, each)).collect();
                let (pt, lh) = sizes.into_iter().min().unwrap_or_default();
                let top = (h - lh * all.len() as i32) / 2;
                for (i, l) in all.iter().enumerate() {
                    draw(dc, l, &t.font, (pt, 700), line(top + lh * i as i32, lh), DT_CENTER | DT_SINGLELINE);
                }
                return finish(hwnd, &ps, screen, dc, (bmp, old), (w, rc.bottom));
            }
            let types = if t.event.is_empty() { t.types.as_str() } else { "" };
            let (text, widest) = match (t.event.as_str(), t.dps.contains('|')) {
                ("", true) => (&t.dps, "DPS: In: 88888 | Out: 88888"),
                ("", false) => (&t.dps, "DPS: Out: 88888"),
                (e, _) => (&t.event, e),
            };
            let (pt, dh) = fit(dc, widest, &t.font, avail, if types.is_empty() { room } else { room * 3 / 5 });
            let (pt2, th) = if types.is_empty() { (pt, 0) } else { fit(dc, types, &t.font, avail, room - dh) };
            draw(dc, text, &t.font, (pt, 700), line((h - dh - th) / 2, dh), DT_CENTER | DT_SINGLELINE);
            draw(dc, types, &t.font, (pt2, 700), line((h - dh - th) / 2 + dh, th), DT_CENTER | DT_SINGLELINE);
        }
        finish(hwnd, &ps, screen, dc, (bmp, old), (w, rc.bottom));
    }
}
/// A large figure with the small one in one line.
fn joined((large, small): &(String, String)) -> String {
    match (large.as_str(), small.as_str()) {
        ("", one) | (one, "") => one.to_string(),
        _ => format!("{large}  ({small})"),
    }
}
/// Draws the figures on a dark strip at the bottom. Returns its height.
unsafe fn strip(dc: HDC, figures: &[(String, String)], font: &str, (w, h): (i32, i32), border: i32) -> i32 {
    let n = figures.len() as i32;
    if n == 0 {
        return 0;
    }
    let line = ((h as f64 * 0.09).round() as i32).max(12).min(h / 2 / n);
    let border = border.min(h / 12);
    let pad = ((w as f64 * 0.025).round() as i32).max(border + 2);
    unsafe {
        let (top, brush) = (h - n * line - 1 - border, CreateSolidBrush(STRIP));
        FillRect(dc, &RECT { left: 0, top, right: w, bottom: h }, brush);
        DeleteObject(brush);
        let sizes = figures.iter().map(|(large, small)| fit(dc, &format!("{large}   {small}"), font, w - 2 * pad, line).0);
        let pt = sizes.min().unwrap_or(6);
        for (i, (large, small)) in figures.iter().enumerate() {
            let y = top + 1 + i as i32 * line;
            let r = RECT { left: pad, top: y, right: w - pad, bottom: y + line };
            SetTextColor(dc, 0xFFFFFF);
            draw(dc, large, font, (pt, 600), r, DT_SINGLELINE | DT_VCENTER);
            SetTextColor(dc, SMALL);
            draw(dc, small, font, (pt, 600), r, DT_SINGLELINE | DT_VCENTER | DT_RIGHT);
        }
        h - top
    }
}
unsafe fn finish(hwnd: HWND, ps: &PAINTSTRUCT, screen: HDC, dc: HDC, (bmp, old): (HBITMAP, HGDIOBJ), (w, h): (i32, i32)) {
    unsafe {
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        EndPaint(hwnd, ps);
    }
}
/// Text in the size and colour of the settings: the name at the top, the other lines at the bottom as far as
/// there is room for them.
unsafe fn lines(dc: HDC, t: &Text, w: i32, h: i32, system_color: COLORREF) {
    unsafe {
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        let (mx, my) = ((t.margin.0 * dpi / 96).min(w / 2), (t.margin.1 * dpi / 96).min(h / 2));
        let (wide_as, room) = (w - 2 * mx, h - 2 * my);
        let size = |text: &str, pt: i32| {
            let f = font(dc, &t.font, pt, 500);
            let old = SelectObject(dc, f);
            let units: Vec<u16> = text.encode_utf16().collect();
            let mut s = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, units.as_ptr(), units.len() as i32, &mut s);
            SelectObject(dc, old);
            DeleteObject(f);
            s
        };
        SetTextColor(dc, t.color);
        let height = size("Mg", t.size).cy.max(1);
        // the name first, in as many lines as it needs
        let mut need = RECT { left: 0, top: 0, right: wide_as.max(1), bottom: 0 };
        draw_or_measure(dc, &t.name, &t.font, (t.size, 500), &mut need, DT_WORDBREAK | DT_CALCRECT);
        let name_height = if t.name.is_empty() { 0 } else { need.bottom.min(room) };
        let mut left = room - name_height;
        // a line gets smaller before it is left out
        let shrink = |text: &str, smallest: i32, left: i32| {
            let mut pt = t.size;
            loop {
                let s = size(text, pt);
                if s.cx <= wide_as && s.cy <= left {
                    return Some((pt, s.cy));
                }
                if pt <= smallest.min(t.size) {
                    return None;
                }
                pt -= 1;
            }
        };
        // an alert comes before the rest
        let cut = (left >= height).then_some((t.size, height));
        let event_at = if t.event.is_empty() { None } else { shrink(&t.event, 6, left).or(cut) };
        left -= event_at.map_or(0, |e| e.1);
        let mut dps = t.dps.clone();
        let mut dps_at = if dps.is_empty() { None } else { shrink(&dps, 9, left) };
        if dps_at.is_none() && !dps.is_empty() {
            dps = short(&dps);
            dps_at = shrink(&dps, 6, left);
        }
        left -= dps_at.map_or(0, |d| d.1);
        let system_fits = !t.system.is_empty() && left >= height;
        left -= if system_fits { height } else { 0 };
        let types_at = if dps_at.is_none() || t.types.is_empty() { None } else { shrink(&t.types, 6, left) };
        left -= types_at.map_or(0, |d| d.1);
        let mut figures: Vec<_> = t.figures.iter().map(joined).filter_map(|f| {
            let at = shrink(&f, 6, left)?;
            left -= at.1;
            Some((f, at))
        }).collect();
        let mut y = h - my;
        let mut bottom = |text: &str, at: Option<(i32, i32)>, color: COLORREF| {
            if let Some((pt, line)) = at {
                y -= line;
                SetTextColor(dc, color);
                draw(dc, text, &t.font, (pt, 500), RECT { left: mx, top: y, right: w - mx, bottom: y + line }, DT_SINGLELINE | DT_END_ELLIPSIS);
            }
        };
        if system_fits {
            bottom(&t.system, Some((t.size, height)), system_color);
        }
        bottom(&t.event, event_at, t.color);
        while let Some((f, at)) = figures.pop() {
            bottom(&f, Some(at), t.color);
        }
        bottom(&t.types, types_at, t.color);
        bottom(&dps, dps_at, t.color);
        SetTextColor(dc, t.color);
        draw(dc, &t.name, &t.font, (t.size, 500), RECT { left: mx, top: my, right: w - mx, bottom: my + name_height }, DT_WORDBREAK);
    }
}
/// "DPS: In: 1234 | Out: 5" for narrow thumbnails: "In: 1.2k Out: 5".
fn short(dps: &str) -> String {
    let number = |w: &str| match w.parse::<f64>() {
        Ok(n) if n >= 1e9 => format!("{:.1}b", n / 1e9),
        Ok(n) if n >= 1e6 => format!("{:.1}m", n / 1e6),
        Ok(n) if n >= 1e3 => format!("{:.1}k", n / 1e3),
        _ => w.to_string(),
    };
    dps.split(' ').filter(|w| !matches!(*w, "DPS:" | "|")).map(number).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_font() {
        use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};
        for (name, used) in [("Arial", "Arial"), ("segoe ui", "segoe ui"), ("No Such Font", "MS Shell Dlg"), ("", "MS Shell Dlg")] {
            // SAFETY: a memory DC of our own
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                assert_eq!(super::installed(dc, name), used);
                DeleteDC(dc);
            }
        }
    }
    #[test]
    fn short_dps() {
        assert_eq!(super::short("DPS: In: 1234 | Out: 5"), "In: 1.2k Out: 5");
        assert_eq!(super::short("DPS: Out: 2500000"), "Out: 2.5m");
    }
}
