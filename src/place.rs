//! Where thumbnails go on their own.
use crate::settings::Rect4;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

/// left, top, right, bottom
pub type Screen = (i32, i32, i32, i32);

fn screen_of(m: HMONITOR) -> Option<Screen> {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: i is valid for writing
    (unsafe { GetMonitorInfoW(m, &mut i) } != 0).then_some((i.rcMonitor.left, i.rcMonitor.top, i.rcMonitor.right, i.rcMonitor.bottom))
}
/// Width of a taskbar at the left and height of one at the top of the screen of a window.
pub fn bars(h: HWND) -> (i32, i32) {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: i is valid for writing
    unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut i) };
    (i.rcWork.left - i.rcMonitor.left, i.rcWork.top - i.rcMonitor.top)
}
/// The screen at a point, or the nearest one.
pub fn monitor_at(x: i32, y: i32) -> Screen {
    // SAFETY: plain call
    screen_of(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }).unwrap_or((0, 0, 1920, 1080))
}
pub fn monitors() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: the pointer passed below
        unsafe { (*(list as *mut Vec<Screen>)).extend(screen_of(m)) };
        1
    }
    let mut list: Vec<Screen> = vec![];
    // SAFETY: the list lives until the call returns
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), &mut list as *mut _ as LPARAM) };
    list
}
pub fn overlap(a: &Rect4, b: &Rect4) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// A thumbnail enlarged around its middle, as far as the screen has room for it.
pub fn enlarged((x, y, w, h): Rect4, percent: i32, (l, t, r, b): Screen) -> Rect4 {
    let by = (percent as f64 / 100.0).min((r - l) as f64 / w as f64).min((b - t) as f64 / h as f64);
    let (new_w, new_h) = ((w as f64 * by).round() as i32, (h as f64 * by).round() as i32);
    ((x + (w - new_w) / 2).min(r - new_w).max(l), (y + (h - new_h) / 2).min(b - new_h).max(t), new_w, new_h)
}
/// Places side by side, beginning at the start position of the settings.
pub struct Grid {
    pub first: Rect4,
    pub screen: Screen,
    /// 1-4 = row by row, 5-8 = column by column, to all four sides.
    pub direction: i32,
    /// 0 = size of a thumbnail.
    pub step: (i32, i32),
}
impl Grid {
    /// To which side the places go on.
    fn sides(&self) -> (i32, i32) {
        (if matches!(self.direction, 3 | 4 | 6 | 8) { -1 } else { 1 }, if matches!(self.direction, 2 | 4 | 7 | 8) { -1 } else { 1 })
    }
    /// For sorting thumbnails like the places they are at.
    pub fn order(&self, r: Rect4) -> (i32, i32) {
        let (x, y) = (r.0 * self.sides().0, r.1 * self.sides().1);
        if self.direction <= 4 { (y, x) } else { (x, y) }
    }
    /// The place after `last`. None = the screen is full.
    pub fn next(&self, last: Option<(i32, i32)>) -> Option<(i32, i32)> {
        let (l, t, r, b) = self.screen;
        let (w, h) = (self.first.2, self.first.3);
        let start = (self.first.0.min(r - w).max(l), self.first.1.min(b - h).max(t));
        let Some((mut x, mut y)) = last else { return Some(start) };
        let size = |step: i32, size: i32| if step == 0 { size } else { step };
        let dx = size(self.step.0, w) * self.sides().0;
        let dy = size(self.step.1, h) * self.sides().1;
        let (fits_x, fits_y) = (|x: i32| x >= l && x + w <= r, |y: i32| y >= t && y + h <= b);
        if self.direction <= 4 {
            x += dx;
            if !fits_x(x) {
                (x, y) = (start.0, y + dy);
            }
            fits_y(y).then_some((x, y))
        } else {
            y += dy;
            if !fits_y(y) {
                (x, y) = (x + dx, start.1);
            }
            fits_x(x).then_some((x, y))
        }
    }
    /// The first place that is free.
    pub fn free(&self, taken: &[Rect4]) -> Option<(i32, i32)> {
        let mut spot = self.next(None);
        while let Some((x, y)) = spot {
            if !taken.iter().any(|t| overlap(&(x, y, self.first.2, self.first.3), t)) {
                break;
            }
            spot = self.next(spot);
        }
        spot
    }
    /// The first free place, then one anywhere on the screens.
    pub fn free_anywhere(&self, taken: &[Rect4], screens: &[Screen]) -> Option<(i32, i32)> {
        let whole = |s: &Screen| Grid { first: (s.0, s.1, self.first.2, self.first.3), screen: *s, direction: 1, ..*self }.free(taken);
        self.free(taken).or_else(|| [self.screen].iter().chain(screens).find_map(whole))
    }
}

/// Is the middle of this place under another thumbnail?
pub fn covered(r: Rect4, taken: &[Rect4]) -> bool {
    taken.iter().any(|o| overlap(&(r.0 + r.2 / 2, r.1 + r.3 / 2, 1, 1), o))
}
/// New position for a thumbnail that is not completely on the screens.
pub fn recover(r: Rect4, screens: &[Screen]) -> Option<(i32, i32)> {
    // what is left of the thumbnail after cutting away every screen
    let mut rest = vec![(r.0, r.1, r.0 + r.2, r.1 + r.3)];
    for s in screens {
        let mut cut = vec![];
        for p in rest {
            let (l, t, r, b) = (p.0.max(s.0), p.1.max(s.1), p.2.min(s.2), p.3.min(s.3));
            if l >= r || t >= b {
                cut.push(p);
                continue;
            }
            cut.extend([(p.0, p.1, p.2, t), (p.0, b, p.2, p.3), (p.0, t, l, b), (r, t, p.2, b)].into_iter().filter(|c| c.0 < c.2 && c.1 < c.3));
        }
        rest = cut;
    }
    if rest.is_empty() {
        return None;
    }
    let spot = |s: &Screen| (r.0.min(s.2 - r.2).max(s.0), r.1.min(s.3 - r.3).max(s.1));
    let far = |s: &Screen| {
        let (x, y) = spot(s);
        // a screen it fits on comes first
        (r.2 > s.2 - s.0 || r.3 > s.3 - s.1, ((x - r.0) as i64).pow(2) + ((y - r.1) as i64).pow(2))
    };
    screens.iter().min_by_key(|s| far(s)).map(spot).filter(|p| *p != (r.0, r.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid() {
        let g = |direction, step| Grid { first: (0, 0, 100, 50), screen: (0, 0, 300, 100), direction, step };
        let all = |g: &Grid| std::iter::successors(g.next(None), |p| g.next(Some(*p))).collect::<Vec<_>>();
        assert_eq!(all(&g(1, (0, 0))), [(0, 0), (100, 0), (200, 0), (0, 50), (100, 50), (200, 50)]);
        assert_eq!(all(&g(5, (150, 0))), [(0, 0), (0, 50), (150, 0), (150, 50)]);
        let end = Grid { first: (999, 999, 100, 50), ..g(4, (0, 0)) };
        assert_eq!(all(&end), [(200, 50), (100, 50), (0, 50), (200, 0), (100, 0), (0, 0)]);
        assert_eq!(all(&Grid { direction: 8, ..end })[..3], [(200, 50), (200, 0), (100, 50)]);
        for (direction, first, second, third) in [(2, (0, 50), (100, 50), (0, 0)), (3, (200, 0), (100, 0), (200, 50)), (6, (200, 0), (200, 50), (100, 0)), (7, (0, 50), (0, 0), (100, 50))] {
            let list = all(&Grid { first: (first.0, first.1, 100, 50), ..g(direction, (0, 0)) });
            assert_eq!((list[0], list[1], list.contains(&third)), (first, second, true), "{direction}");
            assert_eq!(list[if direction < 5 { 3 } else { 2 }], third, "{direction}");
        }
        assert_eq!(g(1, (0, 0)).free(&[(10, 10, 100, 10), (250, 0, 10, 10)]), Some((0, 50)));
        assert_eq!(g(1, (0, 0)).free(&[(0, 0, 300, 100)]), None);
        // the last row only, then the rest of the screen, then the other one
        let (low, screens) = (Grid { first: (100, 50, 100, 50), ..g(1, (0, 0)) }, [(0, 0, 300, 100), (300, 0, 400, 50)]);
        let mut taken = vec![];
        while let Some((x, y)) = low.free_anywhere(&taken, &screens) {
            taken.push((x, y, 100, 50));
        }
        assert_eq!(taken.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(100, 50), (200, 50), (0, 0), (100, 0), (200, 0), (0, 50), (300, 0)]);
        // larger than the screen: one place, no endless loop
        assert_eq!(all(&Grid { first: (5, 5, 900, 900), ..g(1, (0, 0)) }), [(0, 0)]);
    }
    #[test]
    fn under_the_mouse() {
        let screen = (0, 0, 1000, 600);
        assert_eq!(enlarged((400, 200, 200, 100), 200, screen), (300, 150, 400, 200));
        assert_eq!(enlarged((0, 500, 200, 100), 200, screen), (0, 400, 400, 200), "stays on the screen");
        assert_eq!(enlarged((800, 0, 200, 100), 600, screen), (0, 0, 1000, 500), "as large as the screen");
        assert_eq!(enlarged((-900, 0, 100, 100), 300, (-1000, 0, 0, 600)), (-1000, 0, 300, 300));
    }
    #[test]
    fn off_screen() {
        let two = [(0, 0, 100, 100), (100, 0, 200, 80)];
        assert_eq!(recover((60, 10, 80, 50), &two), None, "over both screens");
        assert_eq!(recover((60, 50, 80, 40), &two), Some((20, 50)), "corner below the second screen");
        assert_eq!(recover((-500, 20, 30, 30), &two), Some((0, 20)));
        assert_eq!(recover((190, 0, 30, 30), &two), Some((170, 0)));
        assert_eq!(recover((-5, 0, 150, 90), &[(0, 0, 100, 100)]), Some((0, 0)));
        assert_eq!(recover((0, 0, 9, 9), &[]), None);
        assert_eq!(recover((100_000, 0, 9, 9), &two), Some((recover((5_000, 0, 9, 9), &two).unwrap().0, 0)), "very far away");
    }
}
