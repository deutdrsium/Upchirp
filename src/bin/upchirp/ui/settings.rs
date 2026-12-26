use super::*;
mod draw;
pub use draw::Painter;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Features,
    Appearance,
    General,
    About,
    Menu,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Capture,
    Ocr,
    Pin,
    Rope,
    Annotate,
}
use Feature::{Annotate, Capture, Ocr, Pin, Rope};
const FEATURES: [Feature; 5] = [Capture, Ocr, Pin, Rope, Annotate];
impl Feature {
    fn label(self) -> &'static str {
        ["截屏", "取字", "贴图", "挂绳", "标注"][self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    NotInstalled,
    Off,
    On,
}
#[derive(Clone, Debug, Default)]
pub enum Registration {
    #[default]
    Active,
    Fallback {
        wanted: String,
    },
}
#[derive(Clone, Debug, Default)]
pub struct Shortcut {
    pub active: String,
    pub registration: Registration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Navigate(Page),
    Record(Feature),
    Toggle(Feature),
    SetTheme(Option<Theme>),
    SetStyle(Style),
    Animation,
    Startup,
    ChangePath,
    Source,
    Run(Feature),
    Settings,
    Exit,
}
use self::Action::*;
pub struct State {
    pub page: Page,
    pub modules: [Module; 5],
    pub shortcuts: [Shortcut; 5],
    pub mouse: String,
    pub recording: Option<Feature>,
    pub conflict: Option<Feature>,
    pub theme: Theme,
    pub preference: Option<Theme>,
    pub style: Style,
    pub animation: bool,
    pub startup: bool,
    pub path: String,
    pub version: String,
    pub rope_down: bool,
    pub hover: Option<Action>,
    pub focus: Option<Action>,
    pub pressed: Option<Action>,
    pub transition: Option<(Action, f32)>,
    pub dpi: u32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            page: Page::Features,
            modules: [Module::On; 5],
            shortcuts: Default::default(),
            mouse: "Win + 鼠标左键".into(),
            recording: None,
            conflict: None,
            theme: Theme::Light,
            preference: None,
            style: Style::Glow,
            animation: true,
            startup: false,
            path: String::new(),
            version: String::new(),
            rope_down: false,
            hover: None,
            focus: None,
            pressed: None,
            transition: None,
            dpi: 96,
        }
    }
}
const MENU_X: f32 = 36.;
const MENU_Y: f32 = 30.;
fn pixels(w: f32, h: f32, dpi: u32) -> (u32, u32) {
    let k = dpi as f32 / 96.;
    ((w * k).round() as u32, (h * k).round() as u32)
}
pub fn client_size(dpi: u32) -> (u32, u32) {
    pixels(530., 268., dpi)
}
pub const SWITCH_DURATION: Duration = Duration::from_millis(160);
impl State {
    fn installed(&self, f: Feature) -> bool {
        f == Capture || self.modules[f as usize] != Module::NotInstalled
    }
    fn menu_items(&self) -> impl Iterator<Item = Feature> {
        FEATURES[..4].iter().copied().filter(|&f| self.installed(f))
    }
    fn menu_height(&self) -> f32 {
        21. + 32. * (self.menu_items().count() + 2) as f32
    }
    pub fn menu_size(&self) -> (u32, u32) {
        pixels(190. + 2. * MENU_X, self.menu_height() + 72., self.dpi)
    }
    fn key(&self, f: Feature) -> (&str, &str) {
        if self.installed(f) {
            if self.conflict == Some(f) {
                return ("已被占用", "");
            }
            if self.recording == Some(f) {
                return ("按下新快捷键", "");
            }
        }
        let key = &self.shortcuts[f as usize];
        (
            &key.active,
            match &key.registration {
                Registration::Active => "",
                Registration::Fallback { wanted } => wanted,
            },
        )
    }
}

pub struct Layout {
    pub buttons: Vec<(Action, Rect)>,
    pub panel: Rect,
    pub separator: Option<Rect>,
    scale: f32,
    chips: Vec<(Feature, Rect, Rect, Rect)>,
}
impl Layout {
    pub fn hit_test(&self, p: POINT) -> Option<Action> {
        let x = p.x as f32 / self.scale;
        let y = p.y as f32 / self.scale;
        self.buttons
            .iter()
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|b| b.0)
    }
    pub fn next_focus(&self, from: Option<Action>, reverse: bool) -> Action {
        let n = self.buttons.len();
        let i = self.buttons.iter().position(|b| Some(b.0) == from);
        self.buttons[if reverse {
            (i.unwrap_or(0) + n - 1) % n
        } else {
            i.map_or(0, |i| (i + 1) % n)
        }]
        .0
    }
}
const NAV: [(Page, &str); 4] = [
    (Page::Features, "功能"),
    (Page::Appearance, "外观"),
    (Page::General, "通用"),
    (Page::About, "关于"),
];
const THEMES: [(Option<Theme>, &str); 3] = [
    (None, "跟随系统"),
    (Some(Theme::Light), "浅色"),
    (Some(Theme::Dark), "深色"),
];
impl Painter {
    pub fn layout(&self, s: &State) -> Result<Layout> {
        let mut l = Layout {
            buttons: Vec::new(),
            panel: rect(0., 0., 530., 268.),
            separator: None,
            scale: s.dpi as f32 / 96.,
            chips: Vec::new(),
        };
        let b = &mut l.buttons;
        if s.page == Page::Menu {
            l.panel = rect(MENU_X, MENU_Y, 190., s.menu_height());
            let mut y = MENU_Y + 5.;
            for f in s.menu_items() {
                b.push((Run(f), rect(MENU_X + 5., y, 180., 32.)));
                y += 32.;
            }
            l.separator = Some(rect(MENU_X + 9., y + 5., 172., 1.));
            y += 11.;
            b.push((Settings, rect(MENU_X + 5., y, 180., 32.)));
            b.push((Exit, rect(MENU_X + 5., y + 32., 180., 32.)));
            return Ok(l);
        }
        for (i, (page, _)) in NAV.into_iter().enumerate() {
            b.push((Navigate(page), rect(10., 49. + 32. * i as f32, 107., 30.)));
        }
        match s.page {
            Page::Features => {
                for f in FEATURES {
                    let y = 34. + 48. * f as usize as f32;
                    let (active, wanted) = s.key(f);
                    let mouse = if f == Capture { s.mouse.as_str() } else { "" };
                    let compact = !mouse.is_empty() && !wanted.is_empty();
                    let width = |text: &str| -> Result<f32> {
                        Ok(if text.is_empty() {
                            0.
                        } else if compact {
                            (self.measure(text)?.ceil() + 8.).max(24.)
                        } else {
                            (self.measure(text)?.ceil() + 20.).max(34.)
                        })
                    };
                    let mut widths = [width(mouse)?, width(active)?, width(wanted)?];
                    let mut right = if s.installed(f) { 462. } else { 454. };
                    if !wanted.is_empty() {
                        right -= 54.;
                    }
                    let gaps =
                        widths.iter().filter(|&&w| w > 0.).count().saturating_sub(1) as f32 * 6.;
                    let available = right - 190. - gaps;
                    if widths.iter().sum::<f32>() > available {
                        let mut sorted = widths;
                        sorted.sort_by(f32::total_cmp);
                        let mut space = available;
                        for (i, w) in sorted.into_iter().enumerate() {
                            let cap = space / (3 - i) as f32;
                            if w >= cap {
                                widths = widths.map(|v| v.min(cap));
                                break;
                            }
                            space -= w;
                        }
                    }
                    let mut take = |w: f32| {
                        let r = rect(right - w, y - 11.5, w, 23.);
                        if w > 0. {
                            right -= w + 6.;
                        }
                        r
                    };
                    let bad = take(widths[2]);
                    let key = take(widths[1]);
                    let primary = take(widths[0]);
                    l.chips.push((f, primary, key, bad));
                    if s.installed(f) {
                        if !active.is_empty() || !wanted.is_empty() {
                            b.push((
                                Record(f),
                                Rect {
                                    left: if active.is_empty() {
                                        bad.left
                                    } else {
                                        key.left
                                    },
                                    right: 462.,
                                    ..key
                                },
                            ));
                        }
                        if f != Capture {
                            b.push((Toggle(f), rect(474., y - 9., 34., 18.)));
                        }
                    }
                }
            }
            Page::Appearance => {
                for (i, (theme, _)) in THEMES.into_iter().enumerate() {
                    b.push((SetTheme(theme), rect(292. + 72. * i as f32, 20., 72., 28.)));
                }
                b.push((SetStyle(Style::Glow), rect(292., 74., 104., 80.)));
                b.push((SetStyle(Style::Plain), rect(404., 74., 104., 80.)));
                b.push((Animation, rect(474., 185., 34., 18.)));
            }
            Page::General => {
                b.push((Startup, rect(474., 25., 34., 18.)));
                b.push((ChangePath, rect(450., 68., 58., 28.)));
            }
            Page::About => b.push((Source, rect(289., 185., 80., 28.))),
            Page::Menu => unreachable!(),
        }
        Ok(l)
    }
}
