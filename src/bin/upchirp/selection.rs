use super::*;
use windows::Win32::Graphics::Dwm::*;

fn contains(r: RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}

fn intersect(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

pub fn valid(r: RECT, desktop: RECT, screens: &[Image]) -> bool {
    intersect(r, desktop) == Some(r) && screens.iter().any(|s| intersect(r, s.bounds).is_some())
}

// Preserve the grab offset. Tiny selections keep a central move target.
fn edge(p: i32, lo: i32, hi: i32) -> Option<i32> {
    // A one- or two-pixel span has no room for handles inside it.
    let outside = i32::from(hi - lo < 3);
    if p < lo.saturating_sub(outside) || p >= hi.saturating_add(outside) {
        return None;
    }
    let margin = ((hi - lo - 1) / 2).min(5);
    Some(if p < lo + margin {
        -1
    } else if p >= hi - margin {
        1
    } else {
        0
    })
}

fn adjust(lo: i32, hi: i32, delta: i32, side: i32, min: i32, max: i32) -> (i32, i32) {
    match side {
        -1 => (lo.saturating_add(delta).clamp(min, hi - 1), hi),
        1 => (lo, hi.saturating_add(delta).clamp(lo + 1, max)),
        _ => {
            let d = delta.clamp(min - lo, max - hi);
            (lo + d, hi + d)
        }
    }
}

fn change(r: RECT, d: RECT, dx: i32, dy: i32, (x, y): (i32, i32)) -> RECT {
    let moving = x == 0 && y == 0;
    let (left, right) = adjust(
        r.left,
        r.right,
        if moving || x != 0 { dx } else { 0 },
        x,
        d.left,
        d.right,
    );
    let (top, bottom) = adjust(
        r.top,
        r.bottom,
        if moving || y != 0 { dy } else { 0 },
        y,
        d.top,
        d.bottom,
    );
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub struct Drag {
    start: POINT,
    pub previous: Option<RECT>,
    sides: Option<(i32, i32)>,
}

impl Drag {
    pub fn begin(start: POINT, previous: Option<RECT>, force_new: bool) -> Self {
        let sides = previous.filter(|_| !force_new).and_then(|r| {
            Some((
                edge(start.x, r.left, r.right)?,
                edge(start.y, r.top, r.bottom)?,
            ))
        });
        Self {
            start,
            previous,
            sides,
        }
    }
    pub fn at(&self, p: POINT, d: RECT) -> Option<RECT> {
        let a = self.start;
        if let (Some(r), Some(sides)) = (self.previous, self.sides) {
            return Some(change(
                r,
                d,
                p.x.saturating_sub(a.x),
                p.y.saturating_sub(a.y),
                sides,
            ));
        }
        intersect(
            RECT {
                left: a.x.min(p.x),
                top: a.y.min(p.y),
                right: a.x.max(p.x).saturating_add(1),
                bottom: a.y.max(p.y).saturating_add(1),
            },
            d,
        )
    }
}

pub fn nudge(r: RECT, d: RECT, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<RECT> {
    let (dx, dy) = match key {
        VK_LEFT => (-1, 0),
        VK_RIGHT => (1, 0),
        VK_UP => (0, -1),
        VK_DOWN => (0, 1),
        _ => return None,
    };
    let side = if ctrl {
        -1
    } else if shift {
        1
    } else {
        0
    };
    Some(change(
        r,
        d,
        dx,
        dy,
        (
            if dx != 0 { side } else { 0 },
            if dy != 0 { side } else { 0 },
        ),
    ))
}

pub fn select_all(selected: Option<RECT>, p: POINT, d: RECT, screens: &[Image]) -> Option<RECT> {
    let current = screens.iter().find(|s| contains(s.bounds, p))?.bounds;
    Some(if selected == Some(current) {
        d
    } else {
        current
    })
}

pub(super) fn excluded(hwnd: HWND, overlay: HWND, rack: HWND) -> bool {
    hwnd == overlay || hwnd == rack
}

// Keep the Z order and visible frame geometry of the frozen desktop. Never
// query moving live windows while hovering over a still frame.
pub fn windows(overlay: HWND, rack: HWND, desktop: RECT) -> Vec<RECT> {
    struct Search {
        overlay: HWND,
        rack: HWND,
        desktop: RECT,
        frames: Vec<RECT>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
        unsafe {
            let search = &mut *(param.0 as *mut Search);
            if excluded(hwnd, search.overlay, search.rack)
                || hwnd == GetShellWindow()
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
            {
                return true.into();
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() || intersect(r, search.desktop).is_none() {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            );
            if cloaked != 0 {
                return true.into();
            }
            let mut frame = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut frame as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            )
            .is_ok()
            {
                r = frame;
            }
            if let Some(r) = intersect(r, search.desktop) {
                search.frames.push(r);
            }
            true.into()
        }
    }
    let mut search = Search {
        overlay,
        rack,
        desktop,
        frames: Vec::new(),
    };
    unsafe {
        if EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize)).is_err() {
            return Vec::new();
        }
    }
    search.frames
}

impl Shot {
    pub fn window_at(&self, p: POINT) -> Option<RECT> {
        if !self.screens.iter().any(|s| contains(s.bounds, p)) {
            return None;
        }
        self.windows.iter().copied().find(|&r| contains(r, p))
    }
    fn can_pick(&self) -> bool {
        #[cfg(feature = "annotate")]
        if self.editor.is_some() {
            return false;
        }
        #[cfg(feature = "ocr")]
        if self.review.is_some() {
            return false;
        }
        self.drag.is_none() && self.pressed.is_none()
    }
    pub fn pick(&mut self, hwnd: HWND, p: POINT) {
        if !self.can_pick() {
            return;
        }
        self.selected = self.window_at(p);
        self.picking = self.selected.is_some();
        self.view.ui.sample_pointer(p, &self.screens);
        self.phase(hwnd, Phase::Settled);
        self.hover();
    }
    pub fn alt_key(&mut self, msg: &MSG, plain: impl FnOnce() -> bool) -> bool {
        let down = matches!(msg.message, WM_SYSKEYDOWN | WM_KEYDOWN);
        if (down || matches!(msg.message, WM_SYSKEYUP | WM_KEYUP))
            && matches!(
                VIRTUAL_KEY(msg.wParam.0 as u16),
                VK_MENU | VK_LMENU | VK_RMENU
            )
        {
            if down {
                if msg.lParam.0 & (1 << 30) == 0 {
                    self.alt = self.can_pick() && plain();
                }
            } else if std::mem::take(&mut self.alt) && self.can_pick() && plain() {
                if self.picking {
                    self.picking = false;
                    self.selected = None;
                    self.phase(msg.hwnd, Phase::Settled);
                } else {
                    self.pick(msg.hwnd, msg.pt);
                }
            }
            return true;
        }
        if down
            || matches!(
                msg.message,
                WM_LBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_MBUTTONDOWN
                    | WM_XBUTTONDOWN
                    | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
                    | WM_HOTKEY
                    | LOST
                    | WM_IME_STARTCOMPOSITION
            )
        {
            self.alt = false;
        }
        false
    }
}
