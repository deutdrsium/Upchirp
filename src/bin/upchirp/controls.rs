use super::*;
use view::ui::{self, Phase, Style, Theme};
use windows::Win32::System::Registry::*;

pub const CLOCK: usize = 22;

fn style_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let root = std::path::PathBuf::from(base);
    root.is_absolute()
        .then(|| root.join("Upchirp").join("selection_style"))
}
fn parse(text: &str) -> Style {
    if text.trim() == "selection_style=plain" {
        Style::Plain
    } else {
        Style::Glow
    }
}
pub fn load() -> Style {
    style_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or(Style::Glow, |s| parse(&s))
}
pub fn save(style: Style) -> std::io::Result<()> {
    let path = style_path().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(
        path,
        match style {
            Style::Glow => "selection_style=glow",
            Style::Plain => "selection_style=plain",
        },
    )
}

fn theme() -> Theme {
    let mut light = 1u32;
    let mut size = 4;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if result == ERROR_SUCCESS && light == 0 {
        Theme::Dark
    } else {
        Theme::Light
    }
}
fn animations() -> bool {
    let mut enabled = 0u32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut u32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && enabled != 0
    }
}

pub fn available(a: &Action) -> bool {
    match a {
        Action::Number => false,
        Action::Pin | Action::Hang => cfg!(feature = "pin"),
        Action::Ocr => cfg!(feature = "ocr"),
        Action::Save | Action::Cancel | Action::Copy => true,
        _ => cfg!(feature = "annotate"),
    }
}

pub fn on_panel(layout: &ui::Layout, p: POINT) -> bool {
    let (x, y) = (p.x as f32, p.y as f32);
    [layout.toolbar, layout.options]
        .into_iter()
        .flatten()
        .any(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y))
}

impl Shot {
    pub fn system_style(&mut self, hwnd: HWND) {
        self.view.ui.theme = theme();
        self.motion = animations();
        if !self.motion && self.settling.is_some() {
            self.phase(hwnd, Phase::Settled);
        }
    }
    pub fn phase(&mut self, hwnd: HWND, phase: Phase) {
        if self.settling.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(hwnd), CLOCK);
            }
        }
        self.view.ui.hover = None;
        self.view.ui.phase = phase;
        if matches!(phase, Phase::Settling(_)) {
            if self.selected.is_some()
                && self.motion
                && unsafe { SetTimer(Some(hwnd), CLOCK, 16, None) } != 0
            {
                self.settling = Some(Instant::now());
            } else {
                self.view.ui.phase = Phase::Settled;
            }
        }
    }
    pub fn tick(&mut self, hwnd: HWND, now: Instant) -> bool {
        let Some(start) = self.settling else {
            return false;
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= self.view.ui.duration() {
            self.phase(hwnd, Phase::Settled);
        } else {
            self.view.ui.phase = Phase::Settling(elapsed);
        }
        self.hover();
        true
    }
    pub fn hover(&mut self) -> bool {
        let Some(r) = self.selected else { return false };
        let (layout, _) = self.view.layout(r);
        let hit = self.view.ui.hit_test(&layout, self.view.ui.pointer);
        let changed = hit != self.view.ui.hover;
        self.view.ui.hover = hit;
        changed
    }
    pub fn pointer(&mut self, p: POINT) -> bool {
        let old = self.view.ui.pointer;
        self.view.ui.sample_pointer(p, &self.screens);
        if self.view.ui.phase == Phase::Dragging {
            return old != p;
        }
        let inside = |p: POINT| {
            self.selected.is_some_and(|r| {
                (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
            })
        };
        let changed = inside(old) != inside(p);
        self.hover() || changed
    }
}

#[test]
fn preferences_and_available_actions() {
    assert_eq!(parse(""), Style::Glow);
    assert_eq!(parse("selection_style=plain\r\n"), Style::Plain);
    assert_eq!(parse("selection_style=plain\nother=1"), Style::Glow);
    for a in ui::ACTIONS {
        assert_eq!(
            available(&a),
            match a {
                Action::Copy | Action::Save | Action::Cancel => true,
                Action::Pin => cfg!(feature = "pin"),
                Action::Ocr => cfg!(feature = "ocr"),
                Action::Number => false,
                Action::Hang => cfg!(feature = "pin"),
                _ => cfg!(feature = "annotate"),
            }
        );
    }
}
