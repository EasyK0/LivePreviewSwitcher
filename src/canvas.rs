//! A picture in memory to draw a window in: smooth rounded boxes and text. For the settings window.
use crate::win::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

pub type Box4 = (i32, i32, i32, i32); // x, y, width, height

pub fn inside((x, y, w, h): Box4, p: (i32, i32)) -> bool {
    p.0 >= x && p.0 < x + w && p.1 >= y && p.1 < y + h
}
/// Smooth part of a pixel at distance `d` from the edge.
fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}
pub fn blend(under: u32, over: u32, a: f32) -> u32 {
    let part = |shift: u32| {
        let (u, o) = ((under >> shift & 0xFF) as f32, (over >> shift & 0xFF) as f32);
        ((u + (o - u) * a).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// 0xRRGGBB of a Windows color, and the other way round.
pub fn swapped(c: u32) -> u32 {
    (c & 0xFF) << 16 | c & 0xFF00 | c >> 16
}

pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u32,
    w: i32,
    h: i32,
    clip: Box4,
}
impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        let (w, h) = (w.max(1), h.max(1));
        // SAFETY: a 32-bit bitmap of our own; everything is freed in `drop`
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..info.bmiHeader };
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                return None;
            }
            let dc = CreateCompatibleDC(null_mut());
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Canvas { dc, bitmap, old, pixels: pixels as *mut u32, w, h, clip: (0, 0, w, h) })
        }
    }
    /// Everything drawn from now on stays inside this box.
    pub fn clip(&mut self, (x, y, w, h): Box4) {
        let (l, t, r, b) = (x.max(0), y.max(0), (x + w).min(self.w), (y + h).min(self.h));
        self.clip = (l, t, (r - l).max(0), (b - t).max(0));
        // SAFETY: the region is copied
        unsafe {
            let region = CreateRectRgn(l, t, r.max(l), b.max(t));
            SelectClipRgn(self.dc, region);
            DeleteObject(region);
        }
    }
    /// A box with round corners, a filling and a line of some width around it (both 0xRRGGBB).
    pub fn rounded(&mut self, (x, y, w, h): Box4, radius: f32, fill: Option<u32>, line: Option<(u32, f32)>) {
        let (l, t) = (x.max(self.clip.0), y.max(self.clip.1));
        let (r, b) = ((x + w).min(self.clip.0 + self.clip.2), (y + h).min(self.clip.1 + self.clip.3));
        let (half_w, half_h) = (w as f32 / 2.0, h as f32 / 2.0);
        let radius = radius.min(half_w).min(half_h);
        let edge = radius.max(line.map_or(0.0, |l| l.1)).ceil() as i32 + 1;
        // SAFETY: text that is still waiting is drawn first; all pixels are inside the picture
        unsafe {
            GdiFlush();
            for py in t..b {
                let middle = py >= y + edge && py < y + h - edge;
                for px in l..r {
                    let p = &mut *self.pixels.add((py * self.w + px) as usize);
                    if middle && px >= x + edge && px < x + w - edge {
                        if let Some(f) = fill {
                            *p = f;
                        }
                        continue;
                    }
                    let dx = ((px - x) as f32 + 0.5 - half_w).abs() - half_w + radius;
                    let dy = ((py - y) as f32 + 0.5 - half_h).abs() - half_h + radius;
                    let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                    match (fill, line) {
                        (Some(f), Some((c, width))) => *p = blend(blend(*p, c, cover(d)), f, cover(d + width)),
                        (Some(f), None) => *p = blend(*p, f, cover(d)),
                        (None, Some((c, width))) => *p = blend(*p, c, cover(d) - cover(d + width)),
                        _ => {}
                    }
                }
            }
        }
    }
    pub fn fill(&mut self, r: Box4, color: u32) {
        self.rounded(r, 0.0, Some(color), None);
    }
    pub fn text(&mut self, text: &str, (x, y, w, h): Box4, font: HFONT, color: u32, format: DRAW_TEXT_FORMAT) {
        let mut r = RECT { left: x, top: y, right: x + w, bottom: y + h };
        // SAFETY: the text lives until the call returns
        unsafe {
            SelectObject(self.dc, font);
            SetTextColor(self.dc, swapped(color));
            DrawTextW(self.dc, wide(text).as_ptr(), -1, &mut r, format | DT_NOPREFIX);
        }
    }
    pub fn show(&self, to: HDC) {
        // SAFETY: valid contexts
        unsafe {
            SelectClipRgn(self.dc, null_mut());
            BitBlt(to, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// Width and height of a text that may use `width` pixels.
pub fn measure(text: &str, font: HFONT, width: i32) -> (i32, i32) {
    if text.is_empty() {
        return (0, 0);
    }
    let mut r = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    // SAFETY: the screen DC is released again, the text lives until the call returns
    unsafe {
        let dc = GetDC(null_mut());
        let old = SelectObject(dc, font);
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(dc, old);
        ReleaseDC(null_mut(), dc);
    }
    (r.right, r.bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_box() {
        let mut c = Canvas::new(40, 40).unwrap();
        let at = |c: &Canvas, x: i32, y: i32| unsafe { *c.pixels.add((y * 40 + x) as usize) };
        c.fill((0, 0, 40, 40), 0xFFFFFF);
        c.rounded((10, 10, 20, 20), 6.0, Some(0x00FF00), Some((0xFF0000, 1.0)));
        assert_eq!((at(&c, 10, 10), at(&c, 9, 20), at(&c, 10, 20), at(&c, 11, 20), at(&c, 20, 20)), (0xFFFFFF, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x00FF00));
        c.clip((0, 0, 15, 15));
        c.fill((-5, -5, 100, 100), 0x0000FF);
        assert_eq!((at(&c, 0, 0), at(&c, 14, 14), at(&c, 15, 14)), (0x0000FF, 0x0000FF, 0x00FF00));
    }
}
