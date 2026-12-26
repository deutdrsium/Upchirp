use super::*;
use upchirp_annotate::{Document, Mark, Rgb, Sample, Stroke};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

#[cfg(test)]
pub(super) mod tests;

pub const CHARACTER: u32 = WM_APP + 6;
const TOOLS: [Action; 9] = [
    Action::Rectangle,
    Action::Oval,
    Action::Line,
    Action::Arrow,
    Action::Pen,
    Action::Text,
    Action::Highlight,
    Action::Redact,
    Action::Mosaic,
];
fn tool_key(action: Action) -> Option<VIRTUAL_KEY> {
    TOOLS
        .iter()
        .position(|&a| a == action)
        .map(|i| VIRTUAL_KEY(VK_1.0 + i as u16))
}

pub struct Editor {
    doc: Document,
    tool: VIRTUAL_KEY,
    ink: Rgb,
    width: usize,
    selected: Option<usize>,
    anchor: Option<POINT>,
    draft: Option<(usize, Mark)>,
    surrogate: Option<u16>,
}

pub fn final_image(editor: Option<&Editor>, screens: &[Image], bounds: RECT) -> Result<Image> {
    let Some(e) = editor else {
        return selected_pixels(screens, bounds);
    };
    if cancelled() || e.doc.bounds() != bounds || e.busy() {
        return Err(E_ABORT.into());
    }
    let pixels = e.doc.export()?;
    if cancelled() {
        return Err(E_ABORT.into());
    }
    Ok(Image { bounds, pixels })
}

fn tool(key: VIRTUAL_KEY) -> bool {
    (VK_0.0..=VK_9.0).contains(&key.0)
}
fn area(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x) + 1,
        bottom: a.y.max(b.y) + 1,
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn hit(mark: &Mark, p: POINT) -> bool {
    let distance = |a: POINT, b: POINT| {
        let (x, y) = ((b.x - a.x) as f32, (b.y - a.y) as f32);
        let (u, v) = ((p.x - a.x) as f32, (p.y - a.y) as f32);
        let t = ((x * u + y * v) / (x * x + y * y).max(1.)).clamp(0., 1.);
        (x * t - u).hypot(y * t - v)
    };
    match mark {
        Mark::Rectangle(r, _)
        | Mark::Ellipse(r, _)
        | Mark::Redact(r, _)
        | Mark::Mosaic(r, _)
        | Mark::Text { bounds: r, .. } => contains(*r, p),
        Mark::Line(a, b, _) | Mark::Arrow(a, b, _) => distance(*a, *b) < 7.,
        Mark::Pen(path, s) => {
            let mut last = None;
            for v in path {
                let radius = s.width * v.pressure.unwrap_or(1.).max(0.05) / 2.;
                if distance(v.at, v.at) < radius + 0.5
                    || last.is_some_and(|(at, old)| distance(at, v.at) < (old + radius) / 2. + 0.5)
                {
                    return true;
                }
                last = Some((v.at, radius));
            }
            false
        }
        Mark::Highlight(path, s) => {
            let radius = s.width / 2. + 0.5;
            match path.as_slice() {
                [a] => distance(*a, *a) < radius,
                _ => path
                    .windows(2)
                    .any(|pair| distance(pair[0], pair[1]) < radius),
            }
        }
    }
}

impl Editor {
    fn new(image: Image, tool: VIRTUAL_KEY) -> Result<Self> {
        Ok(Self {
            doc: Document::new(image.bounds, image.pixels)?,
            tool,
            ink: Rgb(0, 0, 0),
            width: 1,
            selected: None,
            anchor: None,
            draft: None,
            surrogate: None,
        })
    }
    fn sync(&mut self, ui: &mut view::ui::State, option: Option<Action>) {
        let i = (self.tool.0 - VK_0.0) as usize;
        ui.active = i.checked_sub(1).map(|n| TOOLS[n]);
        let (width, color) = &mut ui.choices[i];
        match option {
            Some(Action::Width(n)) if n < 3 && self.tool != VK_8 => *width = n,
            Some(Action::Color(n)) if n < 6 && self.tool != VK_9 => *color = n,
            _ => {}
        }
        ui.width = *width;
        ui.color = *color;
        let [b, g, r, _] = ui.palette()[ui.color].to_le_bytes();
        self.ink = Rgb(r, g, b);
        self.width = ui.width;
        ui.disabled.clear();
        if !self.doc.can_undo() {
            ui.disabled.push(Action::Undo);
        }
    }
    pub fn draw(
        &mut self,
        t: &ID2D1RenderTarget,
        desktop: RECT,
        selection: Option<RECT>,
    ) -> Result<()> {
        let b = self.doc.bounds();
        if Some(b) != selection {
            return Err(E_ABORT.into());
        }
        let origin = POINT {
            x: b.left - desktop.left,
            y: b.top - desktop.top,
        };
        self.doc.draw_preview(
            t,
            origin,
            self.draft
                .as_ref()
                .filter(|(_, m)| !matches!(m,Mark::Text{text,..} if text.is_empty()))
                .map(|(i, m)| (*i, m)),
        )
    }
    pub fn busy(&self) -> bool {
        self.anchor.is_some() || self.draft.is_some()
    }
    fn text(&self) -> bool {
        matches!(self.draft, Some((_, Mark::Text { .. }))) && self.anchor.is_none()
    }
    fn character(&mut self, unit: u16) {
        let Some((_, Mark::Text { text, .. })) = &mut self.draft else {
            return;
        };
        if (0xd800..=0xdbff).contains(&unit) {
            self.surrogate = Some(unit);
            return;
        }
        for ch in char::decode_utf16(self.surrogate.take().into_iter().chain([unit])).flatten() {
            if !ch.is_control() {
                text.push(ch);
            }
        }
    }
    fn discard(&mut self) {
        self.anchor = None;
        self.draft = None;
        self.surrogate = None;
    }
    fn commit(&mut self) -> Result<()> {
        self.anchor = None;
        self.surrogate = None;
        if let Some((i, m)) = self.draft.take() {
            if matches!(&m,Mark::Text{text,..} if text.is_empty()) {
                return Ok(());
            }
            if i == self.doc.marks().len() {
                self.doc.add(m)?;
            } else {
                self.doc.replace(i, m)?;
            }
            self.selected = Some(i);
        }
        Ok(())
    }
    fn begin(&mut self, desktop: POINT) -> Result<()> {
        if !contains(self.doc.bounds(), desktop) {
            return Ok(());
        }
        let p = self.doc.to_local(desktop)?;
        if self.tool == VK_0 {
            // flatten paints mosaics, then vectors, then opaque redactions.
            // max_by_key keeps the last hit within each group.
            self.selected = self
                .doc
                .marks()
                .iter()
                .enumerate()
                .filter(|(_, m)| hit(m, p))
                .max_by_key(|(_, m)| match m {
                    Mark::Redact(..) => 2,
                    Mark::Mosaic(..) => 0,
                    _ => 1,
                })
                .map(|(i, _)| i);
            if self.selected.is_none() {
                return Ok(());
            }
        }
        self.anchor = Some(p);
        self.update(desktop)
    }
    fn update(&mut self, desktop: POINT) -> Result<()> {
        let Some(a) = self.anchor else { return Ok(()) };
        let p = self.doc.to_local(desktop)?;
        let r = area(a, p);
        let s = Stroke {
            width: [1., 3., 6.][self.width],
            color: self.ink,
        };
        let mut index = self.doc.marks().len();
        let m = match self.tool {
            VK_0 => {
                index = self.selected.ok_or(E_INVALIDARG)?;
                self.doc.marks()[index].translated(p.x - a.x, p.y - a.y)?
            }
            VK_1 => Mark::Rectangle(r, s),
            VK_2 => Mark::Ellipse(r, s),
            VK_3 => Mark::Line(a, p, s),
            VK_4 => Mark::Arrow(a, p, s),
            VK_5 => {
                let sample = Sample {
                    at: p,
                    pressure: None,
                };
                if let Some((_, Mark::Pen(v, _))) = &mut self.draft {
                    if v.last() != Some(&sample) {
                        v.push(sample);
                    }
                    return Ok(());
                }
                Mark::Pen(vec![sample], s)
            }
            VK_6 => {
                let b = self.doc.bounds();
                let bounds = if r.right - r.left < 4 || r.bottom - r.top < 4 {
                    RECT {
                        left: a.x,
                        top: a.y,
                        right: b.right - b.left,
                        bottom: b.bottom - b.top,
                    }
                } else {
                    r
                };
                Mark::Text {
                    bounds,
                    text: String::new(),
                    size: [16., 24., 36.][self.width],
                    color: self.ink,
                }
            }
            VK_7 => {
                if let Some((_, Mark::Highlight(v, _))) = &mut self.draft {
                    if v.last() != Some(&p) {
                        v.push(p);
                    }
                    return Ok(());
                }
                Mark::Highlight(
                    vec![p],
                    Stroke {
                        color: self.ink,
                        width: [9., 18., 30.][self.width],
                    },
                )
            }
            VK_8 => Mark::Redact(r, self.ink),
            VK_9 => Mark::Mosaic(r, [7, 14, 28][self.width]),
            _ => return Err(E_INVALIDARG.into()),
        };
        self.draft = Some((index, m));
        Ok(())
    }
    fn finish(&mut self, p: POINT) -> Result<()> {
        self.update(p)?;
        self.anchor = None;
        if self.tool != VK_6 {
            self.commit()?;
        }
        Ok(())
    }
    fn key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<bool> {
        if self.anchor.is_some() {
            if key == VK_ESCAPE {
                self.discard();
            }
            return Ok(true);
        }
        if self.text() {
            match key {
                VK_ESCAPE => self.discard(),
                VK_RETURN => self.commit()?,
                VK_BACK => {
                    if let Some((_, Mark::Text { text, .. })) = &mut self.draft {
                        text.pop();
                    }
                }
                _ => return Ok(false),
            }
            return Ok(true);
        }
        let n = self.doc.marks().len();
        match key {
            k if !ctrl && tool(k) => self.tool = k,
            VK_Z | VK_Y if ctrl => {
                if key == VK_Y || shift {
                    self.doc.redo();
                } else {
                    self.doc.undo();
                }
                self.selected = self.doc.marks().len().checked_sub(1);
            }
            VK_TAB if n > 0 => {
                self.tool = VK_0;
                self.selected = Some(
                    self.selected
                        .map_or(0, |i| (i + if shift { n - 1 } else { 1 }) % n),
                );
            }
            VK_DELETE => {
                if let Some(i) = self.selected.take() {
                    self.doc.delete(i)?;
                    self.selected = self.doc.marks().len().checked_sub(1);
                }
            }
            VK_F2 => {
                if let Some(i) = self.selected
                    && let Mark::Text { .. } = &self.doc.marks()[i]
                {
                    self.draft = Some((i, self.doc.marks()[i].clone()));
                }
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                if let Some(i) = self.selected {
                    let d = if shift { 10 } else { 1 };
                    let (x, y) = match key {
                        VK_LEFT => (-d, 0),
                        VK_RIGHT => (d, 0),
                        VK_UP => (0, -d),
                        _ => (0, d),
                    };
                    self.doc.move_by(i, x, y)?;
                }
            }
            VK_OEM_PLUS | VK_OEM_MINUS => {
                if let Some(i) = self.selected {
                    let d = if key == VK_OEM_PLUS { 1. } else { -1. };
                    let mut m = self.doc.marks()[i].clone();
                    match &mut m {
                        Mark::Text { size, .. } => *size = (*size + d).clamp(6., 256.),
                        Mark::Rectangle(_, s)
                        | Mark::Ellipse(_, s)
                        | Mark::Line(_, _, s)
                        | Mark::Arrow(_, _, s)
                        | Mark::Pen(_, s)
                        | Mark::Highlight(_, s) => s.width = (s.width + d).clamp(1., 128.),
                        Mark::Mosaic(_, v) => *v = (*v as f32 + d).clamp(2., 128.) as u16,
                        Mark::Redact(_, _) => (),
                    }
                    self.doc.replace(i, m)?;
                }
            }
            VK_ESCAPE if self.tool != VK_0 => self.tool = VK_0,
            VK_A | VK_R if ctrl => return Ok(n != 0),
            VK_W if !ctrl => return Ok(n != 0),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub fn handle(shot: &mut Shot, msg: &MSG, clicked: Option<Action>) -> Result<bool> {
    let state = &mut shot.editor;
    let Some(bounds) = shot.selected else {
        return Ok(false);
    };
    let hwnd = msg.hwnd;
    let key = clicked
        .and_then(tool_key)
        .unwrap_or(VIRTUAL_KEY(msg.wParam.0 as u16));
    let ctrl = msg.message == WM_KEYDOWN && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    if state.is_none()
        && (clicked.and_then(tool_key).is_some()
            || (msg.message == WM_KEYDOWN && !ctrl && tool(key)))
    {
        *state = Some(Editor::new(selected_pixels(&shot.screens, bounds)?, key)?);
    }
    let Some(e) = state else { return Ok(false) };
    let held = e.anchor.is_some();
    match msg.message {
        WM_LBUTTONUP if !held && clicked.is_some() => {
            if e.text() {
                e.commit()?;
            }
            match clicked.unwrap() {
                Action::Undo => {
                    e.key(VK_Z, true, false)?;
                }
                Action::Width(_) | Action::Color(_) => {}
                a if tool_key(a).is_some() => {
                    e.key(key, false, false)?;
                }
                _ => {
                    e.sync(&mut shot.view.ui, None);
                    return Ok(false);
                }
            }
        }
        WM_LBUTTONDOWN if !held => {
            if e.text() {
                e.commit()?;
            }
            e.begin(msg.pt)?;
            if e.anchor.is_some() {
                unsafe {
                    SetCapture(hwnd);
                }
            }
        }
        WM_MOUSEMOVE if held => e.update(msg.pt)?,
        WM_LBUTTONUP if held => e.finish(msg.pt)?,
        LOST if held && unsafe { GetCapture() } != hwnd => e.discard(),
        WM_KEYDOWN => {
            if msg.lParam.0 & (1 << 30) != 0 && matches!(key, VK_ESCAPE | VK_DELETE | VK_RETURN) {
                return Ok(true);
            }
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            if key == VK_ESCAPE && !held && !e.text() && e.doc.marks().is_empty() {
                *state = None;
                shot.view.ui.active = None;
                unsafe {
                    InvalidateRect(Some(hwnd), None, false).ok()?;
                }
                return Ok(true);
            }
            if !e.key(key, ctrl, shift)? {
                if e.text() {
                    unsafe {
                        let _ = TranslateMessage(msg);
                        DispatchMessageW(msg);
                    }
                    return Ok(true);
                }
                if e.doc.marks().is_empty()
                    && (matches!(key, VK_A | VK_R) && ctrl || key == VK_W && !ctrl)
                {
                    *state = None;
                    shot.view.ui.active = None;
                }
                return Ok(false);
            }
        }
        CHARACTER | WM_CHAR if e.text() => e.character(msg.wParam.0 as u16),
        WM_LBUTTONDOWN => return Ok(true),
        _ => return Ok(false),
    }
    if held && e.anchor.is_none() && unsafe { GetCapture() } == hwnd {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
    e.sync(&mut shot.view.ui, clicked);
    #[cfg(feature = "ocr")]
    {
        shot.review = None;
    }
    // WM_PAINT is coalesced, but every pen sample above is retained.
    unsafe {
        InvalidateRect(Some(hwnd), None, false).ok()?;
    }
    Ok(true)
}
