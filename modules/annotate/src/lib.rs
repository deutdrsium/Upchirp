use windows::Win32::Foundation::E_INVALIDARG;
pub use windows::Win32::Foundation::{POINT, RECT};
use windows::core::Result;
mod render;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: Rgb,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub at: POINT,
    /// Normalized to 0..=1. Mouse samples use None (full width).
    pub pressure: Option<f32>,
}

/// Physical pixels relative to the selection. Right and bottom are exclusive.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Rectangle(RECT, Stroke),
    Ellipse(RECT, Stroke),
    Line(POINT, POINT, Stroke),
    Arrow(POINT, POINT, Stroke),
    Pen(Vec<Sample>, Stroke),
    Highlight(Vec<POINT>, Stroke),
    Text {
        bounds: RECT,
        text: String,
        size: f32,
        color: Rgb,
    },
    Redact(RECT, Rgb),
    /// Cosmetic pixelation only. Use Redact for secrets.
    Mosaic(RECT, u16),
}

fn valid_rect(r: RECT) -> bool {
    r.right > r.left && r.bottom > r.top
}

impl Mark {
    fn valid(&self) -> bool {
        use Mark::*;
        let width = |n: f32| n.is_finite() && n > 0.;
        match self {
            Rectangle(r, s) | Ellipse(r, s) => valid_rect(*r) && width(s.width),
            Line(_, _, s) | Arrow(_, _, s) => width(s.width),
            Pen(p, s) => {
                !p.is_empty()
                    && width(s.width)
                    && p.iter()
                        .all(|v| v.pressure.is_none_or(|n| (0.0..=1.0).contains(&n)))
            }
            Highlight(p, s) => !p.is_empty() && width(s.width),
            Text {
                bounds, size, text, ..
            } => valid_rect(*bounds) && width(*size) && !text.is_empty(),
            Redact(r, _) => valid_rect(*r),
            Mosaic(r, n) => valid_rect(*r) && *n >= 2,
        }
    }

    pub fn translated(&self, dx: i32, dy: i32) -> Result<Self> {
        use Mark::*;
        let mut mark = self.clone();
        let shift = |x: &mut i32, y: &mut i32| -> Result<()> {
            *x = x.checked_add(dx).ok_or(E_INVALIDARG)?;
            *y = y.checked_add(dy).ok_or(E_INVALIDARG)?;
            Ok(())
        };
        match &mut mark {
            Rectangle(r, _)
            | Ellipse(r, _)
            | Text { bounds: r, .. }
            | Redact(r, _)
            | Mosaic(r, _) => {
                shift(&mut r.left, &mut r.top)?;
                shift(&mut r.right, &mut r.bottom)?;
            }
            Line(a, b, _) | Arrow(a, b, _) => {
                shift(&mut a.x, &mut a.y)?;
                shift(&mut b.x, &mut b.y)?;
            }
            Pen(p, _) => {
                for v in p {
                    shift(&mut v.at.x, &mut v.at.y)?;
                }
            }
            Highlight(p, _) => {
                for v in p {
                    shift(&mut v.x, &mut v.y)?;
                }
            }
        }
        Ok(mark)
    }
}

enum Change {
    Insert(usize, Mark),
    Replace(usize, Mark),
    Delete(usize),
}

impl Change {
    fn apply(self, marks: &mut Vec<Mark>) -> Self {
        match self {
            Self::Insert(i, m) => {
                marks.insert(i, m);
                Self::Delete(i)
            }
            Self::Delete(i) => Self::Insert(i, marks.remove(i)),
            Self::Replace(i, m) => Self::Replace(i, std::mem::replace(&mut marks[i], m)),
        }
    }
}

pub struct Document {
    bounds: RECT,
    source: Vec<u8>,
    marks: Vec<Mark>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    cache: Option<render::Cache>,
}

impl Document {
    /// Pass the actual desktop intersection returned by capture, with tight top-down BGRX.
    pub fn new(bounds: RECT, source: Vec<u8>) -> Result<Self> {
        let bytes = u64::from(bounds.right.abs_diff(bounds.left))
            * u64::from(bounds.bottom.abs_diff(bounds.top));
        if !valid_rect(bounds)
            || bytes > u64::from(u32::MAX) / 4
            || bytes * 4 != source.len() as u64
        {
            return Err(E_INVALIDARG.into());
        }
        Ok(Self {
            bounds,
            source,
            marks: vec![],
            undo: vec![],
            redo: vec![],
            cache: None,
        })
    }

    pub fn bounds(&self) -> RECT {
        self.bounds
    }
    pub fn to_local(&self, desktop: POINT) -> Result<POINT> {
        Ok(POINT {
            x: desktop
                .x
                .checked_sub(self.bounds.left)
                .ok_or(E_INVALIDARG)?,
            y: desktop.y.checked_sub(self.bounds.top).ok_or(E_INVALIDARG)?,
        })
    }
    pub fn to_desktop(&self, local: POINT) -> Result<POINT> {
        Ok(POINT {
            x: local.x.checked_add(self.bounds.left).ok_or(E_INVALIDARG)?,
            y: local.y.checked_add(self.bounds.top).ok_or(E_INVALIDARG)?,
        })
    }
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }
    fn commit(&mut self, change: Change) {
        self.cache = None;
        self.undo.push(change.apply(&mut self.marks));
        self.redo.clear();
    }
    /// Indices are positions in marks(), and can change on delete or history traversal.
    pub fn add(&mut self, mark: Mark) -> Result<usize> {
        if !mark.valid() {
            return Err(E_INVALIDARG.into());
        }
        let i = self.marks.len();
        self.commit(Change::Insert(i, mark));
        Ok(i)
    }
    pub fn replace(&mut self, i: usize, mark: Mark) -> Result<()> {
        if i >= self.marks.len() || !mark.valid() {
            return Err(E_INVALIDARG.into());
        }
        if self.marks[i] != mark {
            self.commit(Change::Replace(i, mark));
        }
        Ok(())
    }
    pub fn move_by(&mut self, i: usize, dx: i32, dy: i32) -> Result<()> {
        self.replace(
            i,
            self.marks.get(i).ok_or(E_INVALIDARG)?.translated(dx, dy)?,
        )
    }
    pub fn delete(&mut self, i: usize) -> Result<()> {
        if i >= self.marks.len() {
            return Err(E_INVALIDARG.into());
        }
        self.commit(Change::Delete(i));
        Ok(())
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn undo(&mut self) -> bool {
        let Some(c) = self.undo.pop() else {
            return false;
        };
        self.cache = None;
        self.redo.push(c.apply(&mut self.marks));
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(c) = self.redo.pop() else {
            return false;
        };
        self.cache = None;
        self.undo.push(c.apply(&mut self.marks));
        true
    }
    /// Native-size BGRX for display. A pending mark can be previewed without recording history.
    pub fn preview(&self, pending: Option<&Mark>) -> Result<Vec<u8>> {
        if pending.is_some_and(|m| !m.valid()) {
            return Err(E_INVALIDARG.into());
        }
        render::flatten(self, self.marks.iter().chain(pending))
    }
    /// Preview a drag or edit in place, preserving order and undo history until replace().
    pub fn preview_replace(&self, i: usize, pending: &Mark) -> Result<Vec<u8>> {
        if i >= self.marks.len() || !pending.valid() {
            return Err(E_INVALIDARG.into());
        }
        render::flatten(
            self,
            self.marks.iter().enumerate().map(
                |(index, mark)| {
                    if index == i { pending } else { mark }
                },
            ),
        )
    }
    /// Flat, opaque BGRX. Mosaic affects the background, then vectors draw in order,
    /// then solid redactions cover everything within their bounds.
    pub fn export(&self) -> Result<Vec<u8>> {
        self.preview(None)
    }
}
