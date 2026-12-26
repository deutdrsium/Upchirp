use super::*;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: HOT_KEY_MODIFIERS,
    pub key: VIRTUAL_KEY,
}

impl Hotkey {
    pub fn label(self) -> Option<String> {
        let mut label = String::new();
        for (flag, name) in [
            (MOD_CONTROL, "Ctrl+"),
            (MOD_ALT, "Alt+"),
            (MOD_SHIFT, "Shift+"),
            (MOD_WIN, "Win+"),
        ] {
            if self.modifiers.contains(flag) {
                label.push_str(name);
            }
        }
        match self.key.0 {
            0x30..=0x39 | 0x41..=0x5a => label.push(self.key.0 as u8 as char),
            0x70..=0x87 => label.push_str(&format!("F{}", self.key.0 - 0x6f)),
            0x2c => label.push_str("Print Screen"),
            0x20 => label.push_str("Space"),
            _ => return None,
        }
        Some(label)
    }

    pub(super) fn parse(label: &str) -> Option<Self> {
        let mut modifiers = HOT_KEY_MODIFIERS(0);
        let mut parts = label.split('+').map(str::trim);
        let key = match parts.next_back()? {
            "Print Screen" => VK_SNAPSHOT,
            "Space" => VK_SPACE,
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                VIRTUAL_KEY(s.as_bytes()[0].to_ascii_uppercase() as u16)
            }
            s => {
                let n = s.strip_prefix('F')?.parse::<u16>().ok()?;
                if !(1..=24).contains(&n) {
                    return None;
                }
                VIRTUAL_KEY(VK_F1.0 + n - 1)
            }
        };
        for part in parts {
            let flag = match part {
                "Ctrl" => MOD_CONTROL,
                "Alt" => MOD_ALT,
                "Shift" => MOD_SHIFT,
                "Win" => MOD_WIN,
                _ => return None,
            };
            if modifiers.contains(flag) {
                return None;
            }
            modifiers |= flag;
        }
        Some(Self { modifiers, key })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub style: Style,
    pub theme: Option<Theme>,
    pub animation: bool,
    pub modules: [Option<bool>; 5],
    pub shortcuts: [Option<Hotkey>; 5],
    pub directory: Option<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            style: Style::Glow,
            theme: None,
            animation: true,
            modules: [None; 5],
            shortcuts: [None; 5],
            directory: None,
        }
    }
}
const NAMES: [&str; 5] = ["capture", "ocr", "pin", "rope", "annotate"];
fn directory(s: &str) -> bool {
    Path::new(s).is_absolute() && !s.chars().any(char::is_control)
}
impl Preferences {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut prefs = Self::default();
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(prefs),
            Err(e) => return Err(e),
        };
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match name.trim() {
                "selection_style" if value == "plain" => prefs.style = Style::Plain,
                "theme" => {
                    prefs.theme = match value {
                        "light" => Some(Theme::Light),
                        "dark" => Some(Theme::Dark),
                        _ => None,
                    }
                }
                "animation" => prefs.animation = value != "false",
                "directory" if directory(value) => prefs.directory = Some(value.into()),
                field => {
                    let Some((prefix, name)) = field.split_once('.') else {
                        continue;
                    };
                    let Some(i) = NAMES.iter().position(|&v| v == name) else {
                        continue;
                    };
                    match prefix {
                        "module" if i != 0 => prefs.modules[i] = value.parse().ok(),
                        "shortcut" => prefs.shortcuts[i] = Hotkey::parse(value),
                        _ => {}
                    }
                }
            }
        }
        Ok(prefs)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut data = format!(
            "selection_style={}\ntheme={}\nanimation={}\n",
            match self.style {
                Style::Glow => "glow",
                Style::Plain => "plain",
            },
            match self.theme {
                None => "system",
                Some(Theme::Light) => "light",
                Some(Theme::Dark) => "dark",
            },
            self.animation
        );
        for (i, name) in NAMES.iter().enumerate() {
            if i != 0
                && let Some(enabled) = self.modules[i]
            {
                data.push_str(&format!("module.{name}={enabled}\n"));
            }
            if let Some(key) = self.shortcuts[i] {
                let label = key.label().ok_or(io::ErrorKind::InvalidInput)?;
                if Hotkey::parse(&label) != Some(key) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                data.push_str(&format!("shortcut.{name}={label}\n"));
            }
        }
        if let Some(dir) = &self.directory {
            let value = dir
                .to_str()
                .filter(|s| directory(s) && s.trim() == *s)
                .ok_or(io::ErrorKind::InvalidInput)?;
            data.push_str(&format!("directory={value}\n"));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let result = file
            .write_all(data.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}
