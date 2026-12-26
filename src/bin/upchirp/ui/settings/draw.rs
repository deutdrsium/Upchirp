use super::Action::*;
use super::Feature::*;
use super::*;
use super::{Action, Layout, State};

impl Design {
    fn dark(&self) -> bool {
        self.outline > 0.
    }
    fn sub(&self) -> u32 {
        if self.dark() { 0x8fa3ab } else { 0x5c7079 }
    }
    fn nav(&self) -> u32 {
        if self.dark() { 0x24373f } else { 0xe6edef }
    }
    fn error(&self) -> u32 {
        if self.dark() { 0xff9986 } else { 0xb03320 }
    }
}

pub struct Painter {
    rt: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    dw: IDWriteFactory,
    label: IDWriteTextFormat,
    logo: IDWriteTextFormat,
    small: IDWriteTextFormat,
    icons: Vec<ID2D1PathGeometry>,
    stroke: ID2D1StrokeStyle,
    body: ID2D1PathGeometry,
    wing: ID2D1PathGeometry,
    shadows: RefCell<Option<(Theme, shadow::Shadows)>>,
}
fn bird(f: &ID2D1Factory, wing: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let p = |x, y| {
            let mut p = D2D1_ELLIPSE::default().point;
            p.X = x;
            p.Y = y;
            p
        };
        let g = f.CreatePathGeometry()?;
        let s = g.Open()?;
        let curve = |a, b, c, d, x, y| {
            s.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: p(a, b),
                point2: p(c, d),
                point3: p(x, y),
            })
        };
        if wing {
            s.BeginFigure(p(9., 20.), D2D1_FIGURE_BEGIN_FILLED);
            curve(12., 13., 19., 11.5, 26., 14.5);
            curve(22.5, 20., 16., 22., 9., 20.);
        } else {
            s.BeginFigure(p(1., 25.5), D2D1_FIGURE_BEGIN_FILLED);
            s.AddLine(p(9.5, 18.));
            curve(11., 10.5, 17., 7., 23.5, 7.2);
            curve(25.5, 3.3, 32., 2.8, 34.3, 7.);
            s.AddLine(p(39., 9.2));
            s.AddLine(p(34.2, 10.6));
            curve(34., 18.5, 27.5, 23.8, 18.5, 23.);
            curve(12.5, 22.6, 9., 22.5, 1., 25.5);
        }
        s.EndFigure(D2D1_FIGURE_END_CLOSED);
        s.Close()?;
        Ok(g)
    }
}
impl Painter {
    pub fn new(rt: &ID2D1RenderTarget) -> Result<Self> {
        unsafe {
            let f = rt.GetFactory()?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |name: PCWSTR, size, weight| -> Result<IDWriteTextFormat> {
                let fmt = dw.CreateTextFormat(
                    name,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(fmt)
            };
            let t = Design::new(Theme::Light);
            Ok(Self {
                rt: rt.clone(),
                brush: rt.CreateSolidColorBrush(&Default::default(), None)?,
                label: font(w!("DengXian"), 14., DWRITE_FONT_WEIGHT_NORMAL)?,
                logo: font(w!("DengXian"), 15., DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                small: font(w!("Segoe UI"), t.small, DWRITE_FONT_WEIGHT_NORMAL)?,
                dw,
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
                body: bird(&f, false)?,
                wing: bird(&f, true)?,
                shadows: RefCell::default(),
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
            })
        };
        &self.brush
    }
    fn fill(&self, r: Rect, radius: f32, c: u32, a: f32) {
        unsafe {
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                },
                self.color(c, a),
            )
        }
    }
    fn border(&self, r: Rect, radius: f32, c: u32, w: f32) {
        unsafe {
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                },
                self.color(c, 1.),
                w,
                None,
            )
        }
    }
    fn text(
        &self,
        text: &str,
        font: &IDWriteTextFormat,
        r: Rect,
        c: u32,
        a: f32,
        align: DWRITE_TEXT_ALIGNMENT,
    ) {
        unsafe {
            font.SetTextAlignment(align).unwrap();
            self.rt.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                font,
                &r,
                self.color(c, a),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub(super) fn measure(&self, text: &str) -> Result<f32> {
        unsafe {
            let l = self.dw.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &self.small,
                32768.,
                24.,
            )?;
            let mut m = Default::default();
            l.GetMetrics(&mut m)?;
            Ok(m.width)
        }
    }
    pub(super) fn fit(&self, value: &str, width: f32) -> Result<String> {
        if self.measure(value)? <= width {
            return Ok(value.to_owned());
        }
        let chars: Vec<_> = value.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        let mut best = String::from("…");
        while lo + 1 < hi {
            let n = (lo + hi) / 2;
            let mut text: String = chars[..n / 2].iter().collect();
            text.push('…');
            text.extend(&chars[chars.len() - n.div_ceil(2)..]);
            if self.measure(&text)? <= width {
                lo = n;
                best = text
            } else {
                hi = n
            }
        }
        Ok(best)
    }
    fn symbol(&self, x: f32, y: f32, k: f32, draw: impl FnOnce()) {
        unsafe {
            let mut old = Default::default();
            self.rt.GetTransform(&mut old);
            let mut m = old;
            m.M31 += x * m.M11;
            m.M32 += y * m.M22;
            m.M11 *= k;
            m.M22 *= k;
            self.rt.SetTransform(&m);
            draw();
            self.rt.SetTransform(&old);
        }
    }
    fn bird(&self, t: &Design, x: f32, y: f32, k: f32) {
        self.symbol(x, y, k, || unsafe {
            let c = if t.dark() { 0xe4ecee } else { t.ink };
            self.fill(rect(18.85, 22., 1.3, 6.), 0., c, 1.);
            self.fill(rect(22.85, 22., 1.3, 6.), 0., c, 1.);
            self.rt.FillGeometry(&self.body, self.color(c, 1.), None);
            self.rt
                .FillGeometry(&self.wing, self.color(t.active, 1.), None);
            self.fill(
                rect(29.45, 6.65, 2.3, 2.3),
                1.15,
                if t.dark() { t.panel } else { t.white },
                1.,
            );
        })
    }
    pub fn draw(&self, s: &State, l: &Layout) -> Result<()> {
        unsafe {
            let t = Design::new(s.theme);
            let mut old = Default::default();
            self.rt.GetTransform(&mut old);
            let mut m = old;
            m.M11 = l.scale;
            m.M22 = l.scale;
            self.rt.SetTransform(&m);
            let result = self.paint(s, l, &t);
            self.rt.SetTransform(&old);
            result
        }
    }
    fn paint(&self, s: &State, l: &Layout, t: &Design) -> Result<()> {
        let mut cache = self.shadows.borrow_mut();
        if matches!(s.page, Page::Appearance | Page::Menu)
            && cache.as_ref().map(|v| v.0) != Some(s.theme)
        {
            *cache = Some((s.theme, shadow::Shadows::new(&self.rt, t, 1.)?));
        }
        let label = |name: &str, y: f32| {
            self.text(
                name,
                &self.label,
                rect(150., y - 14., 80., 28.),
                t.ink,
                1.,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )
        };
        let line = |y: f32| self.fill(rect(150., y - 1., 358., 1.), 0., t.line, 1.);
        if s.page == Page::Menu {
            let mut r = l.panel;
            r.top += t.shadow_y;
            r.bottom += t.shadow_y;
            cache.as_ref().unwrap().1.panel.draw(&self.rt, r, 1.);
            if t.dark() {
                self.border(l.panel, t.radius, t.line, t.outline)
            }
            self.fill(l.panel, t.radius, t.panel, 1.);
            self.fill(l.separator.unwrap(), 0., t.line, 1.);
        } else {
            self.fill(l.panel, 0., t.panel, 1.);
            self.fill(rect(127., 0., 1., 268.), 0., t.line, 1.);
            self.bird(t, 16., 15.5, 0.6);
            self.text(
                "啁啾",
                &self.logo,
                rect(48., 14., 64., 21.),
                t.ink,
                1.,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
        }
        match s.page {
            Page::Features => {
                for (f, [mouse, key, bad]) in FEATURES.into_iter().zip(&l.chips) {
                    let y = 34. + 48. * f as usize as f32;
                    let live = s.installed(f);
                    if f != Annotate {
                        line(y + 24.)
                    }
                    self.text(
                        f.label(),
                        &self.label,
                        rect(150., y - 14., 40., 28.),
                        t.ink,
                        if live { 1. } else { t.disabled },
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                    if !live || f == Capture {
                        self.text(
                            if live { "必需" } else { "未安装" },
                            &self.small,
                            rect(
                                if live { 474. } else { 466. },
                                y - 12.,
                                if live { 34. } else { 42. },
                                24.,
                            ),
                            t.sub(),
                            1.,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                    }
                    for chip in [mouse, key, bad] {
                        if chip.text.is_empty() {
                            continue;
                        }
                        let r = chip.area;
                        let failed = r == bad.area;
                        let error = failed || (live && s.conflict == Some(f) && r == key.area);
                        let recording = live && s.recording == Some(f) && r == key.area;
                        let quiet = (f == Capture && r == key.area && !mouse.text.is_empty())
                            || s.modules[f as usize] == Module::Off;
                        let c = if error {
                            t.error()
                        } else if recording {
                            t.accent
                        } else if quiet && bad.text.is_empty() {
                            t.sub()
                        } else {
                            t.ink
                        };
                        if r != mouse.area && live {
                            self.interaction(s, Record(f), r, t);
                            if s.focus == Some(Record(f)) {
                                self.border(
                                    inset(r, if r.bottom - r.top == 20. { 1. } else { -2. }),
                                    5.,
                                    t.accent,
                                    1.5,
                                );
                            }
                        }
                        self.border(
                            inset(r, 0.5),
                            5.,
                            if error || recording { c } else { t.line },
                            1.,
                        );
                        self.text(
                            &chip.text,
                            &self.small,
                            r,
                            c,
                            if live { 1. } else { t.disabled },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                        if failed {
                            let y = (r.top + r.bottom) / 2.;
                            self.fill(
                                rect(r.left + 3., y - 0.5, r.right - r.left - 6., 1.),
                                0.,
                                c,
                                0.55,
                            );
                            self.text(
                                "已被占用",
                                &self.small,
                                rect(r.right + 6., y - 12., 50., 24.),
                                c,
                                1.,
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                            );
                        }
                    }
                }
            }
            Page::Appearance => {
                label("主题", 34.);
                line(58.);
                label("框选样式", 114.);
                line(170.);
                label("动画", 194.);
                self.fill(rect(292., 20., 216., 28.), 5., t.hover, 1.);
            }
            Page::General => {
                label("开机启动", 34.);
                line(58.);
                label("保存位置", 82.);
                self.text(
                    &self.fit(&s.path, 220.)?,
                    &self.small,
                    rect(218., 68., 220., 28.),
                    t.sub(),
                    1.,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
            }
            Page::About => {
                self.bird(t, 299., 40., 1.5);
                self.text(
                    "啁啾 Upchirp",
                    &self.logo,
                    rect(150., 94., 358., 24.),
                    t.ink,
                    1.,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
                for (text, y) in [(s.version.as_str(), 122.), ("AGPL-3.0", 144.)] {
                    self.text(
                        text,
                        &self.small,
                        rect(150., y, 358., 20.),
                        t.sub(),
                        1.,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                }
            }
            Page::Menu => {}
        }
        for &(a, r) in &l.buttons {
            if !matches!(
                a,
                Record(_) | Run(_) | Settings | Exit | Toggle(_) | Startup | Animation
            ) {
                self.interaction(s, a, r, t);
            }
            match a {
                Navigate(page) => {
                    let selected = s.page == page;
                    if selected {
                        self.fill(r, 5., t.nav(), 1.)
                    }
                    self.text(
                        NAV[page as usize].1,
                        &self.label,
                        Rect {
                            left: r.left + 9.,
                            ..r
                        },
                        if !selected {
                            t.sub()
                        } else if t.dark() {
                            t.white
                        } else {
                            t.ink
                        },
                        1.,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                }
                Toggle(_) | Animation | Startup => self.switch(s, a, r, t),
                SetTheme(theme) => {
                    if theme == s.preference {
                        self.fill(inset(r, 2.), 4., t.panel, 1.);
                        self.border(inset(r, 1.5), 4., t.line, 1.)
                    }
                    self.text(
                        THEMES.iter().find(|v| v.0 == theme).unwrap().1,
                        &self.label,
                        r,
                        t.ink,
                        1.,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                }
                SetStyle(style) => {
                    let selected = s.style == style;
                    self.border(
                        inset(r, 0.5),
                        5.,
                        if selected { t.accent } else { t.line },
                        if selected { 2. } else { 1. },
                    );
                    let scene = rect(r.left + 6., r.top + 6., 92., 46.);
                    self.fill(scene, 3., t.nav(), 1.);
                    let frame = inset(scene, 11.);
                    self.fill(scene, 3., t.ink, 0.24);
                    self.fill(
                        frame,
                        if style == Style::Glow { 5. } else { 0. },
                        t.nav(),
                        1.,
                    );
                    if style == Style::Glow {
                        unsafe {
                            self.rt
                                .PushAxisAlignedClip(&scene, D2D1_ANTIALIAS_MODE_ALIASED)
                        };
                        cache.as_ref().unwrap().1.rest.draw(&self.rt, frame, 1.);
                        unsafe { self.rt.PopAxisAlignedClip() };
                        self.border(frame, 5., t.white, 1.5);
                    } else {
                        self.border(frame, 0., t.plain, 1.);
                        for x in [frame.left, frame.left + 35., frame.right] {
                            for y in [frame.top, frame.top + 12., frame.bottom] {
                                if x != frame.left + 35. || y != frame.top + 12. {
                                    self.fill(rect(x - 2., y - 2., 4., 4.), 0., t.plain, 1.)
                                }
                            }
                        }
                    }
                    self.text(
                        if style == Style::Glow {
                            "柔光"
                        } else {
                            "素线"
                        },
                        &self.label,
                        Rect {
                            top: scene.bottom,
                            ..r
                        },
                        t.ink,
                        1.,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                }
                ChangePath | Source => {
                    self.border(inset(r, 0.5), 5., t.line, 1.);
                    self.text(
                        if a == Source { "源代码" } else { "更改" },
                        &self.label,
                        r,
                        t.ink,
                        1.,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                }
                Run(_) | Settings | Exit => self.menu_item(s, a, r, t)?,
                Record(_) => {}
            }
            if s.focus == Some(a) && !matches!(a, Record(_)) {
                self.border(
                    inset(r, if s.page == Page::Menu { 1. } else { -2. }),
                    6.,
                    if s.page == Page::Menu {
                        t.active_ink
                    } else {
                        t.accent
                    },
                    1.5,
                );
            }
        }
        Ok(())
    }
    fn interaction(&self, s: &State, a: Action, r: Rect, t: &Design) {
        if s.pressed == Some(a) {
            self.fill(r, 5., t.nav(), 1.)
        } else if s.hover == Some(a) {
            self.fill(r, 5., t.hover, 1.)
        }
    }
    fn switch(&self, s: &State, a: Action, r: Rect, t: &Design) {
        let on = match a {
            Toggle(f) => s.modules[f as usize] == Module::On,
            Startup => s.startup,
            _ => s.animation,
        };
        let p = match s.transition {
            Some((action, x)) if action == a => ease(x, 0.2, 0.8, 0.2, 1.),
            _ => 1.,
        };
        let k = if on { p } else { 1. - p };
        let track = if on {
            t.accent
        } else if t.dark() {
            0x3a4e57
        } else {
            0xc4d0d4
        };
        let knob = if !t.dark() {
            t.white
        } else if on {
            t.panel
        } else {
            0xa9bbc2
        };
        self.fill(r, 9., track, 1.);
        if s.hover == Some(a) || s.pressed == Some(a) {
            self.border(inset(r, -1.), 10., t.sub(), 1.);
        }
        let d = if s.pressed == Some(a) { 2. } else { 0. };
        self.fill(
            rect(r.left + 3. + (16. - d) * k, r.top + 3., 12. + d, 12.),
            6.,
            knob,
            1.,
        );
    }
    fn menu_item(&self, s: &State, a: Action, r: Rect, t: &Design) -> Result<()> {
        let hot = s.pressed.or(s.hover).or(s.focus) == Some(a);
        if hot {
            self.fill(r, 5., t.active, 1.);
            if s.pressed == Some(a) {
                self.fill(r, 5., t.black, 0.08)
            }
        }
        let c = if hot { t.active_ink } else { t.ink };
        let name = match a {
            Run(f) => {
                self.symbol(r.left + 9., r.top + 7., t.icon / 20., || unsafe {
                    if f == Capture {
                        let p = D2D1_ELLIPSE::default().point;
                        let line = |x, y, u, v| {
                            let mut a = p;
                            let mut b = p;
                            a.X = x;
                            a.Y = y;
                            b.X = u;
                            b.Y = v;
                            self.rt
                                .DrawLine(a, b, self.color(c, 1.), t.weight, &self.stroke)
                        };
                        line(6., 2., 6., 14.);
                        line(6., 14., 18., 14.);
                        line(2., 6., 14., 6.);
                        line(14., 6., 14., 18.);
                    } else {
                        let icon = match f {
                            Ocr => super::super::Action::Ocr,
                            Pin => super::super::Action::Pin,
                            _ => Hang,
                        };
                        self.rt.DrawGeometry(
                            &self.icons[ACTIONS.iter().position(|&i| i == icon).unwrap()],
                            self.color(c, 1.),
                            t.weight,
                            &self.stroke,
                        );
                    }
                });
                let name = if f != Rope {
                    f.label()
                } else if s.rope_down {
                    "收起绳子"
                } else {
                    "放下绳子"
                };
                let w = if f == Rope { 72. } else { 100. };
                let key = self.fit(&compact(&s.shortcuts[f as usize].active), w)?;
                self.text(
                    &key,
                    &self.small,
                    Rect {
                        right: r.right - 9.,
                        ..r
                    },
                    if hot { c } else { t.sub() },
                    1.,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
                name
            }
            Settings => "设置",
            _ => "退出",
        };
        self.text(
            name,
            &self.label,
            Rect {
                left: r.left + 37.,
                ..r
            },
            c,
            1.,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        Ok(())
    }
}
fn inset(r: Rect, d: f32) -> Rect {
    Rect {
        left: r.left + d,
        right: r.right - d,
        top: r.top + d,
        bottom: r.bottom - d,
    }
}
