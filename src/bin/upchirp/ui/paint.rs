use super::*;
use shadow::Shadows;

pub(in super::super) struct Painter {
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    zoom: ID2D1BitmapBrush,
    cutout: ID2D1PathGeometry,
    icons: Vec<ID2D1PathGeometry>,
    stroke: ID2D1StrokeStyle,
    size: IDWriteTextFormat,
    chip: IDWriteTextFormat,
    small: IDWriteTextFormat,
    cache: RefCell<Vec<(Theme, u32, Shadows)>>,
}
fn round(rect: Rect, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}
fn expand(r: Rect, x: f32) -> Rect {
    Rect {
        left: r.left - x,
        top: r.top - x,
        right: r.right + x,
        bottom: r.bottom + x,
    }
}
impl Painter {
    pub fn new(target: &ID2D1RenderTarget) -> Result<Self> {
        unsafe {
            let f = target.GetFactory()?;
            let t = Design::new(Theme::Light);
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |size, bold| -> Result<IDWriteTextFormat> {
                let format = dw.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(format)
            };
            let zoom = target.CreateBitmapBrush(None, None, None)?;
            zoom.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
            Ok(Self {
                target: target.clone(),
                brush: target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                zoom,
                cutout: icons::cutout(&f)?,
                icons: icons::build(&f, &t)?,
                stroke: f.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.,
                        ..Default::default()
                    },
                    None,
                )?,
                size: font(t.font, true)?,
                chip: font(t.font, false)?,
                small: font(t.small, false)?,
                cache: RefCell::default(),
            })
        }
    }
    fn color(&self, c: u32, a: f32) -> &ID2D1SolidColorBrush {
        let channel = |n: u32| ((c >> n) & 255) as f32 / 255.;
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                r: channel(16),
                g: channel(8),
                b: channel(0),
                a,
            });
        }
        &self.brush
    }
    fn transform(&self, x: f32, y: f32, sx: f32, sy: f32) {
        unsafe {
            let mut m = Default::default();
            self.target.GetTransform(&mut m);
            m.M11 = sx;
            m.M22 = sy;
            m.M31 = x;
            m.M32 = y;
            self.target.SetTransform(&m)
        }
    }
    fn text(&self, value: &str, font: &IDWriteTextFormat, r: Rect, k: f32, c: u32, a: f32) {
        unsafe {
            let mut m = Default::default();
            self.target.GetTransform(&mut m);
            self.transform(m.M31 + r.left, m.M32 + r.top, k, k);
            self.target.DrawText(
                &value.encode_utf16().collect::<Vec<_>>(),
                font,
                &rect(0., 0., (r.right - r.left) / k, (r.bottom - r.top) / k),
                self.color(c, a),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.target.SetTransform(&m);
        }
    }
    pub fn dim(&self, state: &State, all: Rect, selection: Option<Rect>, dpi: u32) {
        let t = Design::new(state.theme);
        let c = if state.style == Style::Glow {
            t.dim
        } else {
            t.plain_dim
        };
        let brush = self.color(c >> 8, (c & 255) as f32 / 255.);
        unsafe {
            let Some(s) = selection else {
                self.target.FillRectangle(&all, brush);
                return;
            };
            for r in [
                Rect {
                    bottom: s.top,
                    ..all
                },
                Rect {
                    top: s.bottom,
                    ..all
                },
                Rect {
                    left: all.left,
                    right: s.left,
                    ..s
                },
                Rect {
                    left: s.right,
                    right: all.right,
                    ..s
                },
            ] {
                self.target.FillRectangle(&r, brush)
            }
            if state.style == Style::Glow {
                let radius = (t.radius * dpi as f32 / 96.)
                    .min((s.right - s.left).min(s.bottom - s.top) * 0.5);
                for (x, sx) in [(s.left, radius), (s.right, -radius)] {
                    for (y, sy) in [(s.top, radius), (s.bottom, -radius)] {
                        self.transform(x, y, sx, sy);
                        self.target.FillGeometry(&self.cutout, brush, None);
                    }
                }
                self.transform(0., 0., 1., 1.);
            }
        }
    }
    pub fn foreground(
        &self,
        state: &State,
        selection: RECT,
        bounds: RECT,
        dpi: u32,
        l: &Layout,
        images: &[(ID2D1Bitmap, Rect)],
    ) -> Result<()> {
        let t = Design::new(state.theme);
        let k = dpi as f32 / 96.;
        let mut cache = self.cache.borrow_mut();
        let shadows = match cache
            .iter()
            .find(|(theme, d, _)| (*theme, *d) == (state.theme, dpi))
        {
            Some((_, _, s)) => s,
            None => {
                cache.push((state.theme, dpi, Shadows::new(&self.target, &t, k)?));
                &cache.last().unwrap().2
            }
        };
        let s = local(selection, RECT::default());
        let size = format!(
            "{} × {}",
            selection.right - selection.left,
            selection.bottom - selection.top
        );
        self.transform(-bounds.left as f32, -bounds.top as f32, 1., 1.);
        if state.style == Style::Plain {
            self.plain(s, k, &t);
            if let Some(r) = l.chip {
                unsafe {
                    self.target
                        .FillRoundedRectangle(&round(r, t.chip_radius * k), self.color(t.chip, 1.))
                }
                self.text(&size, &self.chip, r, k, t.white, 1.);
            }
        } else {
            self.glow(state, s, k, &t, shadows);
        }
        if let Some(r) = l.magnifier {
            self.magnifier(state, r, k, &t, shadows, images, bounds, &size);
        }
        if let Some(r) = l.toolbar {
            self.tools(state, r, l, &t, shadows, &size);
        }
        self.transform(0., 0., 1., 1.);
        Ok(())
    }
    fn plain(&self, s: Rect, k: f32, t: &Design) {
        unsafe {
            self.target
                .DrawRectangle(&expand(s, k * 0.5), self.color(t.plain, 1.), k, None);
            let w = t.handle * k;
            for x in [s.left, (s.left + s.right) * 0.5, s.right] {
                for y in [s.top, (s.top + s.bottom) * 0.5, s.bottom] {
                    if x != s.left && x != s.right && y != s.top && y != s.bottom {
                        continue;
                    }
                    let r = rect(x - w / 2., y - w / 2., w, w);
                    self.target.FillRectangle(&r, self.color(t.plain, 1.));
                    self.target.DrawRectangle(
                        &r,
                        self.color(if t.plain == t.white { t.chip } else { t.white }, 1.),
                        k,
                        None,
                    );
                }
            }
        }
    }
    fn glow(&self, state: &State, s: Rect, k: f32, t: &Design, shadows: &Shadows) {
        unsafe {
            let rt = &self.target;
            let radius = t.radius * k;
            if state.phase != Phase::Dragging {
                let ms = match state.phase {
                    Phase::Settling(d) => d.as_secs_f32() * 1000.,
                    _ => f32::INFINITY,
                };
                let peak = t.bloom * 0.3;
                let (a, b) = if ms < peak {
                    (0., out(ms / peak))
                } else {
                    let a = out((ms - peak) / (t.bloom - peak));
                    (a, 1. - a)
                };
                shadows.rest.draw(rt, s, a);
                shadows.peak.draw(rt, s, b);
                if ms < t.flash {
                    let x = ms / t.flash;
                    let e = |x| ease(x, 0., 0., 0.58, 1.);
                    let flash = if x < 0.25 {
                        e(x * 4.)
                    } else {
                        1. - e((x - 0.25) / 0.75)
                    };
                    rt.FillRoundedRectangle(
                        &round(s, radius),
                        self.color(t.white, flash * t.flash_alpha),
                    );
                }
            }
            rt.DrawRoundedRectangle(
                &round(expand(s, k * 0.5), radius),
                self.color(t.black, t.frame_alpha * t.outer_alpha),
                t.hairline * k,
                None,
            );
            rt.DrawRoundedRectangle(
                &round(expand(s, k * 0.25), radius),
                self.color(t.white, t.frame_alpha),
                t.stroke * k,
                None,
            );
            if state.phase != Phase::Dragging && contains(s, state.pointer) && state.hover.is_none()
            {
                let mut m = Default::default();
                rt.GetTransform(&mut m);
                let scale =
                    k.min((s.right - s.left).min(s.bottom - s.top) / (2. * (t.radius + t.arm)));
                for (x, sx) in [(s.left, scale), (s.right, -scale)] {
                    for (y, sy) in [(s.top, scale), (s.bottom, -scale)] {
                        self.transform(m.M31 + x, m.M32 + y, sx, sy);
                        rt.DrawGeometry(
                            &self.icons[ACTIONS.len()],
                            self.color(t.black, t.frame_alpha * t.outer_alpha),
                            t.corner + 2. * t.unit,
                            &self.stroke,
                        );
                        rt.DrawGeometry(
                            &self.icons[ACTIONS.len()],
                            self.color(t.white, 1.),
                            t.corner,
                            &self.stroke,
                        );
                    }
                }
                rt.SetTransform(&m);
            }
        }
    }
    fn panel(&self, r: Rect, k: f32, radius: f32, t: &Design, shadows: &Shadows, a: f32) {
        unsafe {
            let y = t.shadow_y * k;
            shadows.panel.draw(
                &self.target,
                Rect {
                    top: r.top + y,
                    bottom: r.bottom + y,
                    ..r
                },
                a,
            );
            let panel = round(r, radius * k);
            if t.outline > 0. {
                self.target.DrawRoundedRectangle(
                    &panel,
                    self.color(t.line, a),
                    t.outline * k,
                    None,
                );
            }
            self.target
                .FillRoundedRectangle(&panel, self.color(t.panel, a));
        }
    }
    fn tools(&self, state: &State, r: Rect, l: &Layout, t: &Design, shadows: &Shadows, size: &str) {
        unsafe {
            let rt = &self.target;
            let k = l.scale;
            let a = l.opacity;
            self.panel(r, k, t.tool_radius, t, shadows, a);
            if let Some(o) = l.options {
                self.panel(o, k, t.small_radius, t, shadows, a);
            }
            if state.style == Style::Glow {
                let end = l
                    .separators
                    .first()
                    .map_or(r.right, |sep| sep.left - t.pad * k);
                self.text(
                    size,
                    &self.size,
                    Rect {
                        left: r.left + t.pad * k,
                        right: end,
                        ..r
                    },
                    k,
                    t.ink,
                    a,
                );
            }
            for sep in &l.separators {
                rt.FillRectangle(sep, self.color(t.line, a));
            }
            let mut m = Default::default();
            rt.GetTransform(&mut m);
            for &(action, b) in &l.buttons {
                let disabled = state.disabled.contains(&action);
                let active = state.active == Some(action);
                let hover = !disabled && state.hover == Some(action);
                let a = if disabled { a * t.disabled } else { a };
                let x = (b.left + b.right) * 0.5;
                let y = (b.top + b.bottom) * 0.5;
                let point = |x, y| {
                    let mut p = D2D1_ELLIPSE::default().point;
                    p.X = x;
                    p.Y = y;
                    p
                };
                let circle = |d: f32| D2D1_ELLIPSE {
                    point: point(x, y),
                    radiusX: d * k * 0.5,
                    radiusY: d * k * 0.5,
                };
                match action {
                    Width(i) => rt.FillEllipse(
                        &circle(t.dots[i]),
                        self.color(
                            t.ink,
                            if i == state.width || hover {
                                a
                            } else {
                                a * t.subtle
                            },
                        ),
                    ),
                    Color(i) => {
                        rt.FillEllipse(&circle(t.swatch), self.color(t.palette[i], a));
                        rt.DrawEllipse(
                            &circle(t.swatch - t.unit),
                            self.color(t.swatch_border, a / 3.),
                            k,
                            None,
                        );
                        if i == state.color || hover {
                            rt.DrawEllipse(
                                &circle(t.swatch + t.pad + t.ring),
                                self.color(t.ink, if i == state.color { a } else { a * t.subtle }),
                                t.ring * k,
                                None,
                            );
                        }
                    }
                    _ => {
                        if active || hover {
                            rt.FillRoundedRectangle(
                                &round(b, t.button_radius * k),
                                self.color(if active { t.active } else { t.hover }, a),
                            );
                        }
                        let c = if active {
                            t.active_ink
                        } else if action == Copy && !hover {
                            t.accent
                        } else {
                            t.ink
                        };
                        let scale = t.icon * k / 20.;
                        self.transform(
                            m.M31 + x - 10. * scale,
                            m.M32 + y - 10. * scale,
                            scale,
                            scale,
                        );
                        if action == Redact {
                            rt.FillRectangle(&rect(3., 7.5, 14., 5.), self.color(c, a));
                        }
                        if action == Oval || action == Number {
                            let (rx, ry) = if action == Oval { (7.5, 5.5) } else { (7., 7.) };
                            rt.DrawEllipse(
                                &D2D1_ELLIPSE {
                                    point: point(10., 10.),
                                    radiusX: rx,
                                    radiusY: ry,
                                },
                                self.color(c, a),
                                t.weight,
                                None,
                            );
                        }
                        let index = ACTIONS.iter().position(|v| *v == action).unwrap();
                        rt.DrawGeometry(
                            &self.icons[index],
                            self.color(c, a),
                            t.weight,
                            &self.stroke,
                        );
                        rt.SetTransform(&m);
                    }
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn magnifier(
        &self,
        state: &State,
        r: Rect,
        k: f32,
        t: &Design,
        shadows: &Shadows,
        images: &[(ID2D1Bitmap, Rect)],
        bounds: RECT,
        size: &str,
    ) {
        unsafe {
            self.panel(r, k, t.small_radius, t, shadows, 1.);
            let rt = &self.target;
            let cell = (r.right - r.left) / 15.;
            let x = r.left;
            let y = r.top;
            let bottom = y + 10. * cell;
            let px = (state.pointer.x - bounds.left) as f32;
            let py = (state.pointer.y - bounds.top) as f32;
            for (bitmap, b) in images {
                let ox = x + (b.left - px + 7.) * cell;
                let oy = y + (b.top - py + 5.) * cell;
                let clip = Rect {
                    left: x.max(ox),
                    top: y.max(oy),
                    right: r.right.min(ox + (b.right - b.left) * cell),
                    bottom: bottom.min(oy + (b.bottom - b.top) * cell),
                };
                if clip.left >= clip.right || clip.top >= clip.bottom {
                    continue;
                }
                let mut m = Default::default();
                rt.GetTransform(&mut m);
                m.M11 = cell;
                m.M22 = cell;
                m.M31 = ox;
                m.M32 = oy;
                self.zoom.SetBitmap(bitmap);
                self.zoom.SetTransform(&m);
                rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                rt.FillRoundedRectangle(&round(r, t.small_radius * k), &self.zoom);
                rt.PopAxisAlignedClip();
            }
            for (i, j, w, h) in [(8., 0., 7., 10.), (0., 6., 8., 4.)] {
                rt.PushAxisAlignedClip(
                    &rect(x + i * cell, y + j * cell, w * cell, h * cell),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                rt.FillRoundedRectangle(
                    &round(r, t.small_radius * k),
                    self.color(t.black, t.shade),
                );
                rt.PopAxisAlignedClip();
            }
            for (i, j, w, h) in [
                (0., 5., 7., 1.),
                (8., 5., 7., 1.),
                (7., 0., 1., 5.),
                (7., 6., 1., 4.),
            ] {
                rt.FillRectangle(
                    &rect(x + i * cell, y + j * cell, w * cell, h * cell),
                    self.color(t.crosshair, 0.4),
                );
            }
            let split = r.right - (t.mag_pad + t.mag_hex) * k;
            self.text(
                size,
                &self.small,
                Rect {
                    top: bottom,
                    left: r.left + t.mag_pad * k,
                    right: split - t.mag_space * k,
                    ..r
                },
                k,
                t.ink,
                1.,
            );
            if let Some(rgb) = state.rgb {
                self.text(
                    &format!("#{rgb:06X}"),
                    &self.small,
                    Rect {
                        top: bottom,
                        left: split,
                        right: r.right - t.mag_pad * k,
                        ..r
                    },
                    k,
                    t.ink,
                    1.,
                );
            }
        }
    }
}
