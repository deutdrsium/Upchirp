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

fn compact(text: &str) -> String {
    text.split('+').map(str::trim).collect::<Vec<_>>().join("+")
}

struct Chip {
    area: Rect,
    text: String,
}

pub struct Layout {
    pub buttons: Vec<(Action, Rect)>,
    pub panel: Rect,
    pub separator: Option<Rect>,
    scale: f32,
    chips: Vec<[Chip; 3]>,
}
impl Layout {
    pub fn hit_test(&self, p: POINT) -> Option<Action> {
        let x = p.x as f32 / self.scale;
        let y = p.y as f32 / self.scale;
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        self.buttons
            .iter()
            .find(|(a, r)| {
                inside(r) || matches!(a, Record(f) if inside(&self.chips[*f as usize][2].area))
            })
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
                    let mouse = if f == Capture && (!active.is_empty() || wanted.is_empty()) {
                        &s.mouse[..]
                    } else {
                        ""
                    };
                    let mut chips = [mouse, active, wanted].map(|text| Chip {
                        area: Rect::default(),
                        text: compact(text),
                    });
                    let edge = if s.installed(f) { 462. } else { 454. };
                    let available = edge - 190.;
                    let mut widths = [0.; 3];
                    for (width, chip) in widths.iter_mut().zip(&chips) {
                        if !chip.text.is_empty() {
                            *width = (self.measure(&chip.text)?.ceil() + 20.).max(34.);
                        }
                    }
                    let [mouse, active, wanted] = widths;
                    let gap = if mouse > 0. && active > 0. { 6. } else { 0. };
                    let top = mouse + gap + active;
                    let bottom = if wanted > 0. { wanted + 54. } else { 0. };
                    let split = if bottom > 0. {
                        top > 0. && top + 6. + bottom > available
                    } else {
                        gap > 0. && top > available
                    };
                    let h = if split { 20. } else { 23. };
                    let upper = if split { y - 11.5 } else { y };
                    let lower = if split { y + 11.5 } else { y };
                    let mut place = |i: usize, right: f32, cy: f32, reserve: f32| -> Result<f32> {
                        if widths[i] == 0. {
                            return Ok(right);
                        }
                        let width = widths[i].min(right - 190. - reserve);
                        let chip = &mut chips[i];
                        if width < widths[i] {
                            chip.text = self.fit(&chip.text, width - 6.)?;
                        }
                        chip.area = rect(right - width, cy - h / 2., width, h);
                        Ok(right - width - 6.)
                    };
                    let mut right = edge;
                    if wanted > 0. {
                        right = place(2, edge - 54., lower, 0.)?;
                    }
                    if split && wanted == 0. {
                        place(1, edge, lower, 0.)?;
                        place(0, edge, upper, 0.)?;
                    } else {
                        let reserve = gap + mouse.min((available - gap) / 2.);
                        let left = place(1, if split { edge } else { right }, upper, reserve)?;
                        place(0, left, upper, 0.)?;
                    }
                    if s.installed(f) {
                        if let Some(key) = chips[1..].iter().find(|c| !c.text.is_empty()) {
                            b.push((Record(f), key.area));
                        }
                        if f != Capture {
                            b.push((Toggle(f), rect(474., y - 9., 34., 18.)));
                        }
                    }
                    l.chips.push(chips);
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
