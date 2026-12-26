use super::*;
use std::cell::RefCell;
use windows::Win32::Graphics::DirectWrite::*;
mod icons;
mod paint;
pub(crate) mod settings;
mod shadow;
#[cfg(test)]
mod tests;
pub(super) use paint::Painter;

type Rect = D2D_RECT_F;
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn contains(r: Rect, p: POINT) -> bool {
    let (x, y) = (p.x as f32, p.y as f32);
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Glow,
    Plain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Dragging,
    Settling(Duration),
    Settled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Rectangle,
    Oval,
    Line,
    Arrow,
    Pen,
    Highlight,
    Text,
    Number,
    Mosaic,
    Redact,
    Undo,
    Ocr,
    Pin,
    Hang,
    Save,
    Cancel,
    Copy,
    Width(usize),
    Color(usize),
}
use Action::*;
pub const ACTIONS: [Action; 17] = [
    Action::Rectangle,
    Oval,
    Line,
    Arrow,
    Pen,
    Highlight,
    Text,
    Number,
    Mosaic,
    Redact,
    Undo,
    Ocr,
    Pin,
    Hang,
    Save,
    Cancel,
    Copy,
];
impl Action {
    pub fn label(self) -> String {
        match self {
            Width(i) => format!("粗细 {}", i + 1),
            Color(i) => format!("颜色 {}", i + 1),
            _ => [
                "矩形",
                "椭圆",
                "直线",
                "箭头",
                "画笔",
                "荧光笔",
                "文字",
                "序号",
                "马赛克",
                "遮挡",
                "撤销",
                "取字",
                "贴图",
                "挂到绳上",
                "保存",
                "取消",
                "复制",
            ][ACTIONS.iter().position(|a| *a == self).unwrap()]
            .into(),
        }
    }
}
pub struct State {
    pub style: Style,
    pub theme: Theme,
    pub phase: Phase,
    pub hover: Option<Action>,
    pub active: Option<Action>,
    pub available: Vec<Action>,
    pub disabled: Vec<Action>,
    pub width: usize,
    pub color: usize,
    #[cfg(feature = "annotate")]
    pub choices: [(usize, usize); 10],
    pub pointer: POINT,
    pub rgb: Option<u32>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            style: Style::Glow,
            theme: Theme::Light,
            phase: Phase::Settled,
            hover: None,
            active: None,
            available: ACTIONS.to_vec(),
            disabled: vec![],
            width: 1,
            color: 0,
            #[cfg(feature = "annotate")]
            choices: {
                let mut v = [(1, 0); 10];
                v[7].1 = 1;
                v[8].1 = 4;
                v
            },
            pointer: POINT::default(),
            rgb: None,
        }
    }
}

// Dimensions in 96-DPI units, colors in RGB, durations in milliseconds.
struct Design {
    dim: u32,
    plain_dim: u32,
    ink: u32,
    panel: u32,
    line: u32,
    hover: u32,
    active: u32,
    accent: u32,
    glow: u32,
    white: u32,
    black: u32,
    plain: u32,
    chip: u32,
    palette: [u32; 6],
    shadow: u32,
    shadow_y: f32,
    frame_alpha: f32,
    shadow_blur: f32,
    swatch_border: u32,
    crosshair: u32,
    mag_hex: f32,
    mag_pad: f32,
    mag_space: f32,
    outline: f32,
    active_ink: u32,
    disabled: f32,
    subtle: f32,
    shade: f32,
    flash_alpha: f32,
    outer_alpha: f32,
    radius: f32,
    stroke: f32,
    hairline: f32,
    corner: f32,
    arm: f32,
    handle: f32,
    unit: f32,
    chip_radius: f32,
    chip_h: f32,
    chip_gap: f32,
    gap: f32,
    margin: f32,
    pad: f32,
    button: f32,
    icon: f32,
    weight: f32,
    tool_radius: f32,
    button_radius: f32,
    readout: f32,
    sep: f32,
    sep_pad: f32,
    option_h: f32,
    option_gap: f32,
    option_pad: f32,
    space: f32,
    dots: [f32; 3],
    swatch: f32,
    ring: f32,
    small_radius: f32,
    mag_w: f32,
    mag_h: f32,
    mag_gap: f32,
    font: f32,
    small: f32,
    slide: f32,
    delay: f32,
    fade: f32,
    travel: f32,
    bloom: f32,
    flash: f32,
    rest: [f32; 8],
    peak: [f32; 8],
}
impl Design {
    fn option_width(&self, tool: Action) -> f32 {
        let widths = self.dots.iter().sum::<f32>() + 2. * self.space;
        let colors = 6. * self.swatch + 5. * self.space;
        2. * self.option_pad
            + match tool {
                Redact => colors,
                Mosaic => widths,
                _ => widths + 2. * self.space + self.unit + self.pad + colors,
            }
    }
    fn new(theme: Theme) -> Self {
        let d = theme == Theme::Dark;
        Self {
            dim: if d { 0x04080a57 } else { 0x1820253d },
            plain_dim: if d { 0x8c } else { 0x66 },
            ink: if d { 0xdde7ea } else { 0x22343c },
            panel: if d { 0x16242a } else { 0xfbfcfc },
            line: if d { 0x2a3c44 } else { 0xdfe6e8 },
            hover: if d { 0x20323a } else { 0xeaf0f1 },
            active: 0xf2c230,
            accent: if d { 0xf2c230 } else { 0x2f5564 },
            glow: if d { 0xbed4de } else { 0xffffff },
            white: 0xffffff,
            black: 0,
            plain: if d { 0xffffff } else { 0x111111 },
            chip: 0x111111,
            palette: [0xd9482b, 0xe3a712, 0x3f8f63, 0x3b78b5, 0x26343b, 0xffffff],
            shadow: if d { 0x77 } else { 0x1b2f3833 },
            shadow_y: if d { 6. } else { 5. },
            frame_alpha: if d { 0.82 } else { 1. },
            shadow_blur: 18.,
            swatch_border: 0x888888,
            crosshair: 0x808080,
            mag_hex: 58.,
            mag_pad: 8.,
            mag_space: 6.,
            outline: if d { 2. } else { 0. },
            active_ink: if d { 0x16242a } else { 0x22343c },
            disabled: 0.35,
            subtle: 0.45,
            shade: 0.38,
            flash_alpha: 0.13,
            outer_alpha: 22. / 255.,
            radius: 8.,
            stroke: 1.5,
            hairline: 3.,
            corner: 3.5,
            arm: 9.,
            handle: 6.,
            unit: 1.,
            chip_radius: 2.,
            chip_h: 20.,
            chip_gap: 7.,
            gap: 14.,
            margin: 6.,
            pad: 4.,
            button: 30.,
            icon: 18.,
            weight: 1.6,
            tool_radius: 11.,
            button_radius: 7.,
            readout: 84.,
            sep: 9.,
            sep_pad: 7.,
            option_h: 28.,
            option_gap: 6.,
            option_pad: 10.,
            space: 9.,
            dots: [4., 7., 10.],
            swatch: 13.,
            ring: 1.5,
            small_radius: 9.,
            mag_w: 118.,
            mag_h: 25.,
            mag_gap: 16.,
            font: 13.,
            small: 12.,
            slide: 5.,
            delay: 100.,
            fade: 160.,
            travel: 220.,
            bloom: 620.,
            flash: 500.,
            rest: [1., 5., 26., 0.35, 0.6, 0.42, 1., 3.],
            peak: [1.5, 9., 46., 0.9, 0.85, 0.62, 2., 8.],
        }
    }
}
#[derive(Default)]
pub struct Layout {
    pub toolbar: Option<Rect>,
    pub options: Option<Rect>,
    pub magnifier: Option<Rect>,
    pub chip: Option<Rect>,
    pub buttons: Vec<(Action, Rect)>,
    pub separators: Vec<Rect>,
    scale: f32,
    opacity: f32,
}
impl Layout {
    pub fn hit_test(&self, p: POINT) -> Option<Action> {
        self.buttons
            .iter()
            .find(|(_, r)| contains(*r, p))
            .map(|(a, _)| *a)
    }
}
// CSS cubic-bezier, solving x(t) independently on each keyframe interval.
fn ease(x: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let curve = |t: f32, p: f32, q: f32| 3. * t * (1. - t) * ((1. - t) * p + t * q) + t * t * t;
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let t = (lo + hi) * 0.5;
        if curve(t, a, c) < x { lo = t } else { hi = t }
    }
    curve(lo, b, d)
}
fn out(x: f32) -> f32 {
    ease(x, 0.16, 1., 0.3, 1.)
}
impl State {
    pub fn duration(&self) -> Duration {
        let t = Design::new(self.theme);
        Duration::from_millis(if self.style == Style::Glow {
            t.bloom
        } else {
            t.delay + t.travel
        } as u64)
    }
    #[cfg(any(feature = "annotate", test))]
    pub fn palette(&self) -> [u32; 6] {
        Design::new(self.theme).palette
    }
    pub fn sample_pointer(&mut self, p: POINT, screens: &[Image]) {
        self.pointer = p;
        self.rgb = screens.iter().find_map(|s| {
            let b = s.bounds;
            if p.x < b.left || p.x >= b.right || p.y < b.top || p.y >= b.bottom {
                return None;
            }
            let i = 4 * ((p.y - b.top) * (b.right - b.left) + p.x - b.left) as usize;
            Some(u32::from_le_bytes(s.pixels[i..i + 4].try_into().unwrap()) & 0xffffff)
        });
    }
    pub fn layout(&self, selection: RECT, monitor: RECT, dpi: u32) -> Layout {
        let t = Design::new(self.theme);
        let s = local(selection, RECT::default());
        let m = local(monitor, RECT::default());
        let k = dpi as f32 / 96.;
        let mut l = Layout {
            scale: k,
            ..Default::default()
        };
        let clamp = |x: f32, min: f32, max: f32| x.clamp(min, max.max(min));
        let left = |x: f32, w: f32| clamp(x, m.left + t.margin * k, m.right - t.margin * k - w);
        let top = |y: f32, h: f32| clamp(y, m.top + t.margin * k, m.bottom - t.margin * k - h);
        let digits = (selection.right - selection.left).to_string().len()
            + (selection.bottom - selection.top).to_string().len();
        let readout = t.readout + (digits.saturating_sub(6) as f32) * t.font * 0.6;
        if self.style == Style::Plain && self.phase != Phase::Dragging {
            let w = (readout - t.pad * 2.) * k;
            let h = t.chip_h * k;
            let y = s.top - h - t.chip_gap * k;
            l.chip = Some(rect(
                left(s.left, w),
                top(if y < m.top { s.top + t.chip_gap * k } else { y }, h),
                w,
                h,
            ));
        }
        let ms = match self.phase {
            Phase::Dragging => {
                let (x, y) = (self.pointer.x as f32, self.pointer.y as f32);
                // Reserve tabular digits and the spaced multiplication sign at 12 units.
                let size = ((digits as f32 * 0.56 + 1.4) * t.small).ceil();
                let w = t.mag_w.max(2. * t.mag_pad + size + t.mag_space + t.mag_hex) * k;
                let h = w * 10. / 15. + t.mag_h * k;
                let above = y + t.gap * k + h > m.bottom - t.margin * k;
                let mx = if x + (t.mag_gap + t.margin) * k + w > m.right
                    || (above && x - w - t.mag_gap * k >= m.left)
                {
                    x - w - t.mag_gap * k
                } else {
                    x + t.mag_gap * k
                };
                let my = if above {
                    y - h - t.gap * k
                } else {
                    y + t.gap * k
                };
                l.magnifier = Some(rect(left(mx, w), top(my, h), w, h));
                return l;
            }
            Phase::Settling(time) => time.as_secs_f32() * 1000.,
            Phase::Settled => f32::INFINITY,
        };
        l.opacity = ease((ms - t.delay) / t.fade, 0.25, 0.1, 0.25, 1.);
        if l.opacity == 0. {
            return l;
        }
        let groups = [&ACTIONS[..10], &ACTIONS[10..15], &ACTIONS[15..]];
        let installed = |a: &&Action| self.available.contains(a);
        let count = |g: &[Action]| g.iter().filter(installed).count();
        let tool = self.active.filter(|a| {
            groups[0].contains(a) && self.available.contains(a) && !self.disabled.contains(a)
        });
        let option_width = tool.map_or(0., |a| t.option_width(a));
        let groups = groups.into_iter().filter(|g| count(g) > 0);
        let readout = if self.style == Style::Glow {
            readout
        } else {
            0.
        };
        let items = groups.clone().count() + usize::from(readout > 0.);
        if items == 0 {
            return l;
        }
        let width = 2. * t.pad
            + readout
            + (items - 1) as f32 * t.sep
            + groups.clone().map(count).sum::<usize>() as f32 * t.button;
        let k = k.min((m.right - m.left - 2. * t.margin * k) / width.max(option_width));
        l.scale = k;
        let w = width * k;
        let h = (t.button + 2. * t.pad) * k;
        let extra = if tool.is_some() {
            (t.option_gap + t.option_h) * k
        } else {
            0.
        };
        let x = left((s.left + s.right - w) * 0.5, w);
        let mut y = s.bottom + t.gap * k;
        if y + h + extra > m.bottom - t.margin * k {
            y = s.bottom - h - extra - t.option_pad * k;
        }
        y = top(
            y - t.slide * k * (1. - out((ms - t.delay) / t.travel)),
            h + extra,
        );
        l.toolbar = Some(rect(x, y, w, h));
        let mut bx = x + (t.pad + readout) * k;
        for g in groups {
            if readout > 0. || !l.buttons.is_empty() {
                l.separators.push(rect(
                    bx + t.pad * k,
                    y + (t.pad + t.sep_pad) * k,
                    t.unit * k,
                    (t.button - 2. * t.sep_pad) * k,
                ));
                bx += t.sep * k;
            }
            for &a in g.iter().filter(installed) {
                l.buttons
                    .push((a, rect(bx, y + t.pad * k, t.button * k, t.button * k)));
                bx += t.button * k;
            }
        }
        if let Some(tool) = tool {
            let ow = option_width * k;
            let mut ox = left(x + (w - ow) * 0.5, ow);
            let oy = y + h + t.option_gap * k;
            l.options = Some(rect(ox, oy, ow, t.option_h * k));
            ox += t.option_pad * k;
            if tool != Redact {
                for (i, d) in t.dots.iter().enumerate() {
                    l.buttons.push((
                        Width(i),
                        rect(
                            ox - t.space * k * 0.5,
                            oy,
                            (d + t.space) * k,
                            t.option_h * k,
                        ),
                    ));
                    ox += (d + t.space) * k;
                }
                if tool == Mosaic {
                    return l;
                }
                l.separators.push(rect(
                    ox + t.pad * k * 0.5,
                    oy + t.sep_pad * k,
                    t.unit * k,
                    t.gap * k,
                ));
                ox += (t.pad + t.unit + t.space) * k;
            }
            for i in 0..6 {
                l.buttons.push((
                    Color(i),
                    rect(
                        ox - t.space * k * 0.5,
                        oy,
                        (t.swatch + t.space) * k,
                        t.option_h * k,
                    ),
                ));
                ox += (t.swatch + t.space) * k;
            }
        }
        l
    }
    pub fn hit_test(&self, layout: &Layout, p: POINT) -> Option<Action> {
        layout.hit_test(p).filter(|a| !self.disabled.contains(a))
    }
}
