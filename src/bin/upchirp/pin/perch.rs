use super::*;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

#[path = "perch_card.rs"]
mod bitmap;
use bitmap::{card, shadow};

#[cfg(test)]
#[path = "perch_tests.rs"]
mod tests;

struct Theme {
    panel: u32,
    outline: Option<u32>,
    ink: u32,
    sub: u32,
    rope: u32,
    frame: u32,
    shadow: u32,
    body: u32,
    wing: u32,
    eye: u32,
    rope_width: f32,
    thread_width: f32,
    thread_x: f32,
    top: f32,
    width: f32,
    height: f32,
    border: f32,
    radius: f32,
    offset: f32,
    blur: f32,
    legs: f32,
    eye_radius: f32,
    bird: (f32, f32),
    origin: (f32, f32),
    mirror: f32,
    landing: (f32, f32, f32),
    lift: (f32, f32, f32),
    exit: (f32, f32),
    drop: f32,
}

const LIGHT: Theme = Theme {
    panel: 0xfbfcfc,
    outline: None,
    ink: 0x22343c,
    sub: 0x5c7079,
    rope: 0x4a5d65,
    frame: 0xffffff,
    shadow: 0x1b2f3838,
    body: 0x22343c,
    wing: 0xf2c230,
    eye: 0xffffff,
    rope_width: 1.6,
    thread_width: 1.,
    thread_x: 38.,
    top: 17.,
    width: 118.,
    height: 76.,
    border: 3.,
    radius: 3.,
    offset: 5.,
    blur: 16.,
    legs: 1.3,
    eye_radius: 1.15,
    bird: (40., 30.),
    origin: (21., 28.),
    mirror: 43.,
    landing: (120., -90., 16.),
    lift: (60., -34., -12.),
    exit: (190., -130.),
    drop: 26.,
};
const DARK: Theme = Theme {
    panel: 0x16242a,
    outline: Some(0x2a3c44),
    ink: 0xdde7ea,
    sub: 0x8fa3ab,
    rope: 0x9db0b8,
    frame: 0xdde7ea,
    shadow: 0x00000077,
    body: 0xe4ecee,
    eye: 0x16242a,
    offset: 6.,
    blur: 18.,
    ..LIGHT
};

fn color(rgb: u32) -> D2D1_COLOR_F {
    let [_, r, g, b] = rgb.to_be_bytes();
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    }
}

// Vector2 and Matrix3x2 come through the windows bindings transitively.
macro_rules! point {
    ($x:expr,$y:expr) => {{
        let mut p = D2D1_ELLIPSE::default().point;
        p.X = $x;
        p.Y = $y;
        p
    }};
}

fn transform(t: &ID2D1RenderTarget, x: f32, y: f32, angle: f32, facing: f32, center: (f32, f32)) {
    let (s, c) = angle.sin_cos();
    let mut m = D2D1_BRUSH_PROPERTIES::default().transform;
    m.M11 = c * facing;
    m.M12 = s * facing;
    m.M21 = -s;
    m.M22 = c;
    m.M31 = x - center.0 * m.M11 + center.1 * s;
    m.M32 = y - center.0 * m.M12 - center.1 * c;
    unsafe { t.SetTransform(&m) }
}

fn path(
    factory: &ID2D1Factory,
    start: (f32, f32),
    segments: impl FnOnce(&ID2D1GeometrySink),
) -> Result<ID2D1PathGeometry> {
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(point!(start.0, start.1), D2D1_FIGURE_BEGIN_FILLED);
        segments(&sink);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path)
    }
}

// Invert the CSS timing curve's x coordinate before sampling y.
fn ease(p: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if p <= 0. || p >= 1. {
        return p.clamp(0., 1.);
    }
    let cubic = |t: f32, a: f32, b: f32| 3. * t * (1. - t) * ((1. - t) * a + t * b) + t * t * t;
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        if cubic(mid, x1, x2) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic((lo + hi) * 0.5, y1, y2)
}

#[path = "perch_page.rs"]
mod page;

pub(in super::super) struct Rack {
    pub(super) page: Option<Page>,
    indicator: Option<page::Indicator>,
    theme: &'static Theme,
    factory: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    body: ID2D1PathGeometry,
    wing: ID2D1PathGeometry,
    shadow: ID2D1Bitmap,
    images: std::collections::HashMap<u64, ID2D1Bitmap>,
}

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};

impl Rack {
    pub(in super::super) fn on_indicator(&self, x: f32, y: f32) -> bool {
        self.indicator.as_ref().is_some_and(|i| {
            let r = i.bounds;
            (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
        })
    }

    pub(in super::super) fn new(dpi: u32, dark: bool) -> Result<Self> {
        let theme = if dark { &DARK } else { &LIGHT };
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: FORMAT,
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            })?;
            let brush = target.CreateSolidColorBrush(&color(theme.rope), None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    ..Default::default()
                },
                None,
            )?;
            let curve = |a, b, c, d, x, y| D2D1_BEZIER_SEGMENT {
                point1: point!(a, b),
                point2: point!(c, d),
                point3: point!(x, y),
            };
            let body = path(&factory, (1., 25.5), |s| {
                s.AddLine(point!(9.5, 18.));
                s.AddBezier(&curve(11., 10.5, 17., 7., 23.5, 7.2));
                s.AddBezier(&curve(25.5, 3.3, 32., 2.8, 34.3, 7.));
                s.AddLine(point!(39., 9.2));
                s.AddLine(point!(34.2, 10.6));
                s.AddBezier(&curve(34., 18.5, 27.5, 23.8, 18.5, 23.));
                s.AddBezier(&curve(12.5, 22.6, 9., 22.5, 1., 25.5));
            })?;
            let wing = path(&factory, (9., 20.), |s| {
                s.AddBezier(&curve(12., 13., 19., 11.5, 26., 14.5));
                s.AddBezier(&curve(22.5, 20., 16., 22., 9., 20.));
            })?;
            let shadow = shadow(
                &target,
                theme.width,
                theme.height,
                theme.blur,
                theme.shadow,
                dpi as f32,
            )?;
            Ok(Self {
                page: None,
                indicator: None,
                theme,
                factory,
                target,
                brush,
                round,
                body,
                wing,
                shadow,
                images: Default::default(),
            })
        }
    }

    pub(in super::super) fn draw<'a>(
        &mut self,
        dc: HDC,
        client: RECT,
        frame: &RackFrame,
        source: impl Fn(u64) -> Option<&'a Image>,
    ) -> Result<()> {
        unsafe {
            self.target.BindDC(dc, &client)?;
            self.prepare_indicator()?;
            let t = &self.target;
            self.images
                .retain(|id, _| frame.cards.iter().any(|c| c.id == *id));
            for pose in &frame.cards {
                if let std::collections::hash_map::Entry::Vacant(entry) = self.images.entry(pose.id)
                    && let Some(image) = source(pose.id)
                {
                    entry.insert(card(t, self.theme, &self.shadow, &self.brush, image)?);
                }
            }
            let rope = self.factory.CreatePathGeometry()?;
            let sink = rope.Open()?;
            if let Some((&(x, y), rest)) = frame.nodes.split_first() {
                sink.BeginFigure(point!(x as f32, y as f32), D2D1_FIGURE_BEGIN_HOLLOW);
                for &(x, y) in rest {
                    sink.AddLine(point!(x as f32, y as f32));
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            t.BeginDraw();
            t.Clear(None);
            let offset = frame.offset as f32;
            transform(t, 0., offset, 0., 1., (0., 0.));
            self.brush.SetColor(&color(self.theme.rope));
            t.DrawGeometry(&rope, &self.brush, self.theme.rope_width, &self.round);
            for pose in &frame.cards {
                self.draw_card(pose, offset);
            }
            if let Some(indicator) = &self.indicator {
                transform(t, 0., offset, 0., 1., (0., 0.));
                t.DrawBitmap(
                    &indicator.bitmap,
                    Some(&indicator.bounds),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                );
            }
            t.EndDraw(None, None)
        }
    }

    fn draw_card(&self, p: &CardPose, offset: f32) {
        let (t, b, h) = (&self.target, &self.brush, self.theme);
        let (x, y, progress) = (p.x as f32, p.y as f32 + offset, p.progress as f32);
        let dir = if p.id % 2 == 1 { -1. } else { 1. };
        let (dx, dy, tilt, fade) = match p.phase {
            Phase::Perched => (0., 0., 0., 0.),
            Phase::Landing => {
                let k = 1. - ease(progress, 0.16, 1., 0.3, 1.);
                let (x, y, a) = h.landing;
                (x * k, y * k, a * k, 0.)
            }
            Phase::Leaving => {
                let k = ease(progress, 0.3, 0., 0.6, 1.) * 2.;
                let mid = 1. - (k - 1.).abs();
                let end = (k - 1.).max(0.);
                let (x, y, a) = h.lift;
                (
                    dir * (mid * x + end * h.exit.0),
                    mid * y + end * h.exit.1,
                    dir * mid * a,
                    ease(progress * 620. / 240., 0.42, 0., 1., 1.),
                )
            }
        };
        unsafe {
            if fade < 1.
                && let Some(bitmap) = self.images.get(&p.id)
            {
                transform(t, x, y, p.angle as f32, 1., (0., -h.drop * fade));
                b.SetColor(&D2D1_COLOR_F {
                    a: 1. - fade,
                    ..color(h.rope)
                });
                for x in [-h.thread_x, h.thread_x] {
                    t.DrawLine(point!(0., 0.), point!(x, h.top), b, h.thread_width, None);
                }
                let pad = h.blur * 1.5;
                let right = h.width / 2. + pad;
                let top = h.top - pad + h.offset;
                let dst = D2D_RECT_F {
                    left: -right,
                    top,
                    right,
                    bottom: top + h.height + 2. * pad,
                };
                t.DrawBitmap(
                    bitmap,
                    Some(&dst),
                    1. - fade,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            let (cx, cy) = (h.bird.0 / 2., h.bird.1 / 2.);
            transform(
                t,
                x + dx + cx - h.origin.0,
                y + dy + cy - h.origin.1,
                tilt.to_radians(),
                dir,
                (if dir < 0. { h.mirror - cx } else { cx }, cy),
            );
            b.SetColor(&color(h.body));
            t.FillGeometry(&self.body, b, None);
            for (x, y) in [(19.5, 23.), (23.5, 22.3)] {
                t.DrawLine(point!(x, y), point!(x, 28.), b, h.legs, None);
            }
            b.SetColor(&color(h.wing));
            t.FillGeometry(&self.wing, b, None);
            b.SetColor(&color(h.eye));
            t.FillEllipse(
                &D2D1_ELLIPSE {
                    point: point!(30.6, 7.8),
                    radiusX: h.eye_radius,
                    radiusY: h.eye_radius,
                },
                b,
            );
        }
    }
}
