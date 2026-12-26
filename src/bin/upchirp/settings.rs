use super::*;
use std::time::Instant;
use view::ui::{
    Style, Theme,
    settings::{Action, *},
};
use windows::{
    UI::ViewManagement::{UIColorType, UISettings},
    Win32::{
        Graphics::Dwm::*,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*},
    },
};
pub mod preferences;
mod surface;
#[cfg(test)]
mod tests;
use preferences::Hotkey;
use surface::Surface;

const PAINT: u32 = WM_APP + 100;
const RESIZE: u32 = PAINT + 1;
const BLUR: u32 = PAINT + 2;
const RELEASE: u32 = PAINT + 3;
const CLOSE: u32 = PAINT + 4;
const SYSTEM: u32 = PAINT + 5;
const FRAME: usize = 1;
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);

// Synchronous Win32 callbacks never borrow the host, including during SetWindowPos.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let event = match msg {
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                PAINT
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_CLOSE => CLOSE,
            WM_KILLFOCUS => BLUR,
            WM_ACTIVATE if w.0 & 0xffff == 0 => BLUR,
            WM_CANCELMODE => {
                DefWindowProcW(hwnd, msg, w, l);
                RELEASE
            }
            WM_CAPTURECHANGED => RELEASE,
            WM_SIZE if w.0 == SIZE_RESTORED as usize && IsWindowVisible(hwnd).as_bool() => RESIZE,
            WM_SETTINGCHANGE | WM_THEMECHANGED => SYSTEM,
            WM_DISPLAYCHANGE => RESIZE,
            WM_DPICHANGED => {
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                RESIZE
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        };
        let _ = PostMessageW(Some(hwnd), event, WPARAM(0), LPARAM(0));
        LRESULT(0)
    }
}

fn position(work: RECT, anchor: POINT, size: SIZE, menu: bool) -> POINT {
    let (x, y) = if menu {
        (
            anchor.x - size.cx / 2,
            if anchor.y - size.cy >= work.top {
                anchor.y - size.cy
            } else {
                anchor.y
            },
        )
    } else {
        (anchor.x, anchor.y)
    };
    POINT {
        x: x.min(work.right - size.cx).max(work.left),
        y: y.min(work.bottom - size.cy).max(work.top),
    }
}
fn monitor(m: HMONITOR) -> Result<(RECT, u32)> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(m, &mut info).ok()?;
        let (mut x, mut y) = (0, 0);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y)?;
        Ok((info.rcWork, x))
    }
}
pub(super) fn theme(preference: Option<Theme>) -> Theme {
    preference.unwrap_or_else(|| {
        match UISettings::new().and_then(|ui| ui.GetColorValue(UIColorType::Background)) {
            Ok(c)
                if u32::from(c.R) * 299 + u32::from(c.G) * 587 + u32::from(c.B) * 114 < 128000 =>
            {
                Theme::Dark
            }
            _ => Theme::Light,
        }
    })
}
pub(super) fn motion() -> bool {
    unsafe {
        let mut enabled = 0i32;
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            Default::default(),
        )
        .is_ok()
            && enabled != 0
    }
}

#[derive(Default)]
pub struct Host {
    pub prefs: Preferences,
    path: Option<std::path::PathBuf>,
    keys: [Option<(i32, Hotkey)>; 5],
    startup: bool,
    mouse: bool,
    settings: Option<Window>,
    menu: Option<Window>,
}
const FEATURES: [Feature; 5] = [
    Feature::Capture,
    Feature::Ocr,
    Feature::Pin,
    Feature::Rope,
    Feature::Annotate,
];
impl Preferences {
    pub fn module(&self, f: Feature) -> Module {
        let installed = match f {
            Feature::Capture => return Module::On,
            Feature::Ocr => cfg!(feature = "ocr"),
            Feature::Pin | Feature::Rope => cfg!(feature = "pin"),
            Feature::Annotate => cfg!(feature = "annotate"),
        };
        if !installed {
            Module::NotInstalled
        } else if self.modules[f as usize] == Some(false)
            || (f == Feature::Rope && self.modules[Feature::Pin as usize] == Some(false))
        {
            Module::Off
        } else {
            Module::On
        }
    }
    pub fn enabled(&self, f: Feature) -> bool {
        self.module(f) == Module::On
    }
    pub fn allows(&self, a: &view::ui::Action) -> bool {
        use view::ui::Action as A;
        match a {
            A::Pin => self.enabled(Feature::Pin),
            A::Hang => self.enabled(Feature::Rope),
            A::Ocr => self.enabled(Feature::Ocr),
            A::Save | A::Copy | A::Cancel => true,
            A::Number => false,
            _ => self.enabled(Feature::Annotate),
        }
    }
    fn wanted(&self, f: Feature) -> Option<Hotkey> {
        self.shortcuts[f as usize].or_else(|| match f {
            Feature::Capture => Hotkey::parse("Ctrl+Shift+F8"),
            Feature::Rope => Hotkey::parse("Ctrl+Shift+F10"),
            _ => None,
        })
    }
}
fn valid(key: Hotkey) -> bool {
    key.label().is_some()
        && (key.modifiers.0 != 0 || key.key == VK_SNAPSHOT)
        && key.key != VK_F12
        && !(key.modifiers == MOD_ALT && key.key == VK_F4)
        && !(cfg!(feature = "pin")
            && key.modifiers == MOD_CONTROL | MOD_SHIFT
            && matches!(key.key, VK_F6 | VK_F7 | VK_F11))
}
fn choose(owner: Option<HWND>) -> Result<Option<std::path::PathBuf>> {
    use windows::Win32::System::Com::*;
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dlg.SetOptions(
            FOS_PICKFOLDERS
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_DONTADDTORECENT
                | FOS_NOCHANGEDIR,
        )?;
        if let Err(e) = dlg.Show(owner) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e);
        }
        let ptr = dlg.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(Some(path.map_err(|_| E_FAIL)?.into()))
    }
}
fn startup(change: Option<bool>) -> Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::*;
    let path = std::env::current_exe().map_err(|_| E_FAIL)?;
    let command: Vec<_> = std::iter::once(34u16)
        .chain(path.as_os_str().encode_wide())
        .chain([34, 0])
        .collect();
    let run = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w!("Upchirp");
    let mut value = [0u16; 1024];
    let mut bytes = size_of_val(&value) as u32;
    unsafe {
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            run,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        );
        if result != ERROR_FILE_NOT_FOUND {
            result.ok()?;
        }
        let existing = (result == ERROR_SUCCESS).then(|| &value[..bytes as usize / 2]);
        startup_change(change, existing, &command, |on| {
            if on {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    run,
                    name,
                    REG_SZ.0,
                    Some(command.as_ptr().cast()),
                    (command.len() * 2) as u32,
                )
                .ok()
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, run, name).ok()
            }
        })
    }
}
fn startup_change(
    change: Option<bool>,
    existing: Option<&[u16]>,
    command: &[u16],
    write: impl FnOnce(bool) -> Result<()>,
) -> Result<bool> {
    let active = existing == Some(command);
    let Some(next) = change else {
        return Ok(active);
    };
    if existing.is_some() && !active {
        return Err(E_ACCESSDENIED.into());
    }
    if next != active {
        if next && command.len() > 260 {
            return Err(E_INVALIDARG.into());
        }
        write(next)?;
    }
    Ok(next)
}

fn register(hwnd: HWND, id: i32, key: Option<Hotkey>) -> bool {
    unsafe {
        match key {
            Some(k) => {
                RegisterHotKey(Some(hwnd), id, k.modifiers | MOD_NOREPEAT, k.key.0 as u32).is_ok()
            }
            None => UnregisterHotKey(Some(hwnd), id).is_ok(),
        }
    }
}
impl Host {
    pub fn load(hwnd: HWND, mouse: bool) -> Self {
        let mut path = controls::style_path();
        let prefs = match path.as_deref().map(Preferences::load).transpose() {
            Ok(v) => v.unwrap_or_default(),
            Err(_) => {
                path = None;
                alert(None, w!("偏好读取失败，本次使用默认设置。"));
                Preferences::default()
            }
        };
        let mut h = Self {
            prefs,
            path,
            mouse,
            startup: startup(None).unwrap_or(false),
            ..Default::default()
        };
        h.bind(|id, k| register(hwnd, id, k));
        h
    }
    pub fn dismiss(&mut self) {
        for w in self.settings.iter_mut().chain(&mut self.menu) {
            w.hide();
        }
    }
    pub fn owner(&self) -> Option<HWND> {
        self.settings.as_ref().map(|w| w.hwnd)
    }
    pub fn capture_label(&self) -> Option<String> {
        self.keys[0]?.1.label()
    }
    pub fn registered(&self, msg: &MSG) -> Option<Feature> {
        FEATURES.into_iter().find(|&f| {
            self.prefs.enabled(f)
                && self.keys[f as usize].is_some_and(|(id, k)| {
                    msg.wParam.0 == id as usize
                        && (msg.lParam.0 >> 16) as u16 == k.key.0
                        && msg.lParam.0 as u32 & 15 == k.modifiers.0
                })
        })
    }
    fn bind(&mut self, mut set: impl FnMut(i32, Option<Hotkey>) -> bool) {
        for (i, f) in FEATURES.into_iter().enumerate() {
            if !self.prefs.enabled(f) {
                if let Some((id, _)) = self.keys[i].take() {
                    set(id, None);
                }
                continue;
            }
            if self.keys[i].is_some() {
                continue;
            }
            let id = 100 + i as i32;
            let Some(wanted) = self.prefs.wanted(f) else {
                continue;
            };
            let fallback = match f {
                Feature::Capture => &[VK_F8, VK_F9][..],
                Feature::Rope => &[VK_F10][..],
                _ => &[],
            };
            for k in std::iter::once(wanted).chain(fallback.iter().map(|&key| Hotkey {
                key,
                modifiers: MOD_CONTROL | MOD_SHIFT,
            })) {
                if valid(k) && set(id, Some(k)) {
                    self.keys[i] = Some((id, k));
                    break;
                }
            }
        }
    }
    pub fn state(&self, rope_down: bool) -> State {
        let p = &self.prefs;
        let modules = FEATURES.map(|f| p.module(f));
        let shortcuts = FEATURES.map(|f| {
            let i = f as usize;
            if modules[i] == Module::NotInstalled {
                return Shortcut::default();
            }
            let active = self.keys[i].map(|(_, key)| key);
            let wanted = p.wanted(f);
            let label = active.and_then(Hotkey::label).unwrap_or_else(|| {
                if modules[i] == Module::Off {
                    "已关闭"
                } else if wanted.is_some() {
                    "未注册"
                } else {
                    "未设置"
                }
                .into()
            });
            let registration = match wanted
                .filter(|k| Some(*k) != active && modules[i] == Module::On)
                .and_then(Hotkey::label)
            {
                Some(wanted) => Registration::Fallback { wanted },
                None => Registration::Active,
            };
            Shortcut {
                active: label,
                registration,
            }
        });
        State {
            modules,
            shortcuts,
            rope_down,
            preference: p.theme,
            animation: p.animation,
            style: p.style,
            startup: self.startup,
            mouse: if self.mouse {
                "Win + 鼠标左键".into()
            } else {
                String::new()
            },
            path: p
                .directory
                .as_ref()
                .map_or_else(|| "系统默认".into(), |v| v.display().to_string()),
            ..Default::default()
        }
    }
    fn persist(&mut self, p: Preferences) -> Result<()> {
        p.save(self.path.as_deref().ok_or(E_FAIL)?)
            .map_err(|_| Error::from(E_FAIL))?;
        self.prefs = p;
        Ok(())
    }
    fn replace_key(
        &mut self,
        f: Feature,
        key: Hotkey,
        mut set: impl FnMut(i32, Option<Hotkey>) -> bool,
    ) -> Result<bool> {
        let i = f as usize;
        if !self.prefs.enabled(f)
            || !valid(key)
            || FEATURES.into_iter().any(|other| {
                other != f
                    && self.prefs.module(other) != Module::NotInstalled
                    && (self.prefs.wanted(other) == Some(key)
                        || self.keys[other as usize].is_some_and(|(_, v)| v == key))
            })
        {
            return Ok(false);
        }
        let mut p = self.prefs.clone();
        p.shortcuts[i] = Some(key);
        let old = self.keys[i];
        if old.is_some_and(|(_, v)| v == key) {
            self.persist(p)?;
            return Ok(true);
        }
        let id = 100 + i as i32;
        let id = if old.is_some_and(|(prev, _)| prev == id) {
            id + 10
        } else {
            id
        };
        if !set(id, Some(key)) {
            return Ok(false);
        }
        if let Err(err) = self.persist(p) {
            set(id, None);
            return Err(err);
        }
        self.keys[i] = Some((id, key));
        if let Some((prev, _)) = old {
            set(prev, None);
        }
        Ok(true)
    }
    pub fn change(
        &mut self,
        hwnd: HWND,
        action: Action,
        key: Option<Hotkey>,
    ) -> Result<Option<Feature>> {
        let mut p = self.prefs.clone();
        match action {
            Action::Toggle(f) if f != Feature::Capture && p.module(f) != Module::NotInstalled => {
                if f == Feature::Rope && !p.enabled(Feature::Pin) {
                    alert(self.owner(), w!("请先启用贴图。"));
                    return Ok(None);
                }
                p.modules[f as usize] = Some(!p.enabled(f));
            }
            Action::SetTheme(t) => p.theme = t,
            Action::SetStyle(s) => p.style = s,
            Action::Animation => p.animation = !p.animation,
            Action::Record(f) => {
                if let Some(k) = key
                    && !self.replace_key(f, k, |id, k| register(hwnd, id, k))?
                {
                    return Ok(Some(f));
                }
                return Ok(None);
            }
            Action::ChangePath => {
                let Some(dir) = choose(self.owner())? else {
                    return Ok(None);
                };
                p.directory = Some(dir);
            }
            Action::Startup => {
                self.startup = startup(Some(!self.startup))?;
                return Ok(None);
            }
            Action::Source => {
                unsafe {
                    MessageBoxW(
                        self.owner(),
                        w!("https://github.com/deutdrsium/Upchirp"),
                        w!("Upchirp"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                return Ok(None);
            }
            _ => return Ok(None),
        }
        self.persist(p)?;
        self.bind(|id, k| register(hwnd, id, k));
        Ok(None)
    }
    pub fn open(&mut self, anchor: POINT, state: &State) -> Result<()> {
        if let Some(menu) = &mut self.menu {
            menu.hide();
        }
        Window::open(&mut self.settings, false, anchor, state)
    }
    pub fn menu(&mut self, anchor: POINT, state: &State) -> Result<()> {
        Window::open(&mut self.menu, true, anchor, state)
    }
    pub fn update(&mut self, state: &State) -> Result<()> {
        for window in self.settings.iter_mut().chain(&mut self.menu) {
            if window.visible() {
                window.sync(state);
                window.refresh()?;
            }
        }
        Ok(())
    }
    pub fn recording(&self) -> bool {
        self.settings
            .iter()
            .chain(&self.menu)
            .any(|w| w.state.recording.is_some())
    }
    // While recording, route the application's already registered WM_HOTKEY here too.
    pub fn accepts(&self, msg: &MSG) -> bool {
        self.settings
            .iter()
            .chain(&self.menu)
            .any(|v| v.accepts(msg))
    }
    // Call before application accelerators and DispatchMessage for owned messages.
    pub fn handle(&mut self, msg: &MSG) -> Result<Option<(Action, Option<Hotkey>)>> {
        let Some(window) = self
            .settings
            .iter_mut()
            .chain(&mut self.menu)
            .find(|v| v.accepts(msg))
        else {
            return Ok(None);
        };
        let result = window.handle(msg);
        if result.is_err() {
            window.hide();
        }
        result
    }
    pub fn unregister(&mut self, hwnd: HWND) {
        for slot in &mut self.keys {
            if let Some((id, _)) = slot.take() {
                register(hwnd, id, None);
            }
        }
    }
    pub fn destroy(&mut self) {
        *self = Self::default();
    }
}

struct Window {
    hwnd: HWND,
    state: State,
    anchor: POINT,
    surface: Option<Surface>,
    layout: Option<Layout>,
    started: Option<Instant>,
    down: Option<VIRTUAL_KEY>,
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
impl Window {
    fn new(menu: bool, anchor: POINT) -> Result<Self> {
        unsafe {
            let class = WNDCLASSW {
                hInstance: GetModuleHandleW(None)?.into(),
                lpszClassName: w!("Upchirp.Settings"),
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_thread());
            }
            let (ex, style) = if menu {
                (WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TOPMOST, WS_POPUP)
            } else {
                (WINDOW_EX_STYLE(0), STYLE)
            };
            let hwnd = CreateWindowExW(
                ex,
                class.lpszClassName,
                w!("啁啾 设置"),
                style,
                anchor.x,
                anchor.y,
                1,
                1,
                None,
                None,
                Some(class.hInstance),
                None,
            )?;
            let state = State {
                page: if menu { Page::Menu } else { Page::Features },
                version: env!("CARGO_PKG_VERSION").into(),
                ..Default::default()
            };
            Ok(Self {
                hwnd,
                anchor,
                state,
                surface: None,
                layout: None,
                started: None,
                down: None,
            })
        }
    }
    fn menu(&self) -> bool {
        self.state.page == Page::Menu
    }
    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }
    fn open(slot: &mut Option<Self>, menu: bool, anchor: POINT, state: &State) -> Result<()> {
        unsafe {
            if slot.is_none() {
                *slot = Some(Self::new(menu, anchor)?);
            }
            let window = slot.as_mut().unwrap();
            let hwnd = window.hwnd;
            if menu || !window.visible() {
                window.anchor = anchor;
                if !menu {
                    let (work, dpi) = monitor(MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST))?;
                    let size = window.outer(dpi)?;
                    window.anchor = POINT {
                        x: (work.left + work.right - size.cx) / 2,
                        y: (work.top + work.bottom - size.cy) / 2,
                    };
                }
            } else if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            window.sync(state);
            window.refresh()?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() == hwnd {
                let _ = SetFocus(Some(hwnd));
            }
            if menu {
                if GetFocus() != hwnd {
                    window.hide();
                    return Err(E_FAIL.into());
                }
                SetCapture(hwnd);
                if GetCapture() != hwnd {
                    window.hide();
                    return Err(E_FAIL.into());
                }
            }
            Ok(())
        }
    }
    fn outer(&self, dpi: u32) -> Result<SIZE> {
        let (w, h) = client_size(dpi);
        let mut r = RECT {
            right: w as i32,
            bottom: h as i32,
            ..Default::default()
        };
        unsafe {
            AdjustWindowRectExForDpi(&mut r, STYLE, false, WINDOW_EX_STYLE(0), dpi)?;
        }
        Ok(SIZE {
            cx: r.right - r.left,
            cy: r.bottom - r.top,
        })
    }
    fn sync(&mut self, actual: &State) {
        let s = &mut self.state;
        let changed = if s.animation != actual.animation {
            Some(Action::Animation)
        } else if s.startup != actual.startup {
            Some(Action::Startup)
        } else {
            [Feature::Ocr, Feature::Pin, Feature::Rope, Feature::Annotate]
                .into_iter()
                .find(|&f| {
                    let (a, b) = (s.modules[f as usize], actual.modules[f as usize]);
                    a != b && ![a, b].contains(&Module::NotInstalled)
                })
                .map(Action::Toggle)
        };
        s.modules = actual.modules;
        s.modules[0] = Module::On;
        s.shortcuts.clone_from(&actual.shortcuts);
        for (i, module) in s.modules.iter().enumerate() {
            if *module == Module::NotInstalled {
                s.shortcuts[i] = Shortcut::default();
            }
        }
        s.mouse.clone_from(&actual.mouse);
        s.startup = actual.startup;
        s.path.clone_from(&actual.path);
        s.preference = actual.preference;
        s.theme = theme(s.preference);
        s.style = actual.style;
        s.animation = actual.animation;
        s.rope_down = actual.rope_down;
        s.conflict = actual
            .conflict
            .filter(|&f| s.modules[f as usize] != Module::NotInstalled);
        s.recording = s
            .recording
            .filter(|&f| s.modules[f as usize] != Module::NotInstalled && s.conflict.is_none());
        if let Some(action) = changed
            && self.visible()
            && !self.menu()
        {
            self.stop();
            if self.state.animation
                && motion()
                && unsafe { SetTimer(Some(self.hwnd), FRAME, 16, None) } != 0
            {
                self.started = Some(Instant::now());
                self.state.transition = Some((action, 0.));
            }
        }
    }
    fn refresh(&mut self) -> Result<()> {
        let result = self.resize();
        if result.is_err() {
            self.hide();
        }
        result
    }
    fn resize(&mut self) -> Result<()> {
        unsafe {
            let menu = self.menu();
            let display = if !menu && self.visible() {
                if IsIconic(self.hwnd).as_bool() {
                    return Ok(());
                }
                let mut r = RECT::default();
                GetWindowRect(self.hwnd, &mut r)?;
                self.anchor = POINT {
                    x: r.left,
                    y: r.top,
                };
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromPoint(self.anchor, MONITOR_DEFAULTTONEAREST)
            };
            let (work, dpi) = monitor(display)?;
            self.state.dpi = dpi;
            let (w, h) = if menu {
                self.state.menu_size()
            } else {
                client_size(dpi)
            };
            let client = SIZE {
                cx: w as i32,
                cy: h as i32,
            };
            let size = if menu { client } else { self.outer(dpi)? };
            let p = position(work, self.anchor, size, menu);
            let mut current = RECT::default();
            GetWindowRect(self.hwnd, &mut current)?;
            if current.left != p.x
                || current.top != p.y
                || current.right - current.left != size.cx
                || current.bottom - current.top != size.cy
            {
                SetWindowPos(
                    self.hwnd,
                    None,
                    p.x,
                    p.y,
                    size.cx,
                    size.cy,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            if !menu {
                let dark = i32::from(self.state.theme == Theme::Dark);
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&raw const dark).cast(),
                    4,
                );
            }
            if self.surface.as_ref().is_none_or(|v| v.size != client) {
                self.surface = Some(Surface::new(client, menu)?);
            }
            self.relayout()?;
            self.paint()
        }
    }
    fn relayout(&mut self) -> Result<()> {
        let layout = self
            .surface
            .as_ref()
            .ok_or(E_FAIL)?
            .painter
            .layout(&self.state)?;
        let valid = |a: &Action| layout.buttons.iter().any(|b| b.0 == *a);
        self.state.focus = self.state.focus.filter(valid);
        self.state.hover = None;
        self.cancel_press();
        self.layout = Some(layout);
        Ok(())
    }
    fn paint(&self) -> Result<()> {
        let surface = self.surface.as_ref().ok_or(E_FAIL)?;
        surface.draw(&self.state, self.layout.as_ref().ok_or(E_FAIL)?)?;
        surface.present(self.hwnd, self.menu())
    }
    fn stop(&mut self) {
        if self.started.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FRAME);
            }
        }
        self.state.transition = None;
    }
    fn cancel_press(&mut self) {
        self.state.pressed = None;
        self.down = None;
        unsafe {
            if !self.menu() && GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
    fn hide(&mut self) {
        self.stop();
        self.cancel_press();
        self.state.recording = None;
        self.state.conflict = None;
        self.state.focus = None;
        self.state.hover = None;
        self.surface = None;
        self.layout = None;
        unsafe {
            if self.menu() && GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            if self.visible() {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    fn activate(&mut self, action: Action) -> Result<Option<(Action, Option<Hotkey>)>> {
        self.stop();
        self.state.recording = None;
        self.state.conflict = None;
        if let Action::Record(f) = action
            && self.state.modules[f as usize] != Module::On
        {
            return Ok(None);
        }
        match action {
            Action::Navigate(page) => self.state.page = page,
            Action::Record(f) => self.state.recording = Some(f),
            _ => {
                if self.menu() {
                    self.hide();
                } else {
                    self.relayout()?;
                    self.paint()?;
                }
                return Ok(Some((action, None)));
            }
        }
        self.relayout()?;
        self.paint()?;
        Ok(None)
    }
    fn record(&mut self, f: Feature, key: Hotkey) -> Result<Option<(Action, Option<Hotkey>)>> {
        if key.label().is_none() {
            return Ok(None);
        }
        let duplicate = self.state.shortcuts.iter().enumerate().any(|(i, v)| {
            i != f as usize && (Hotkey::parse(&v.active) == Some(key)
                || matches!(&v.registration, Registration::Fallback { wanted } if Hotkey::parse(wanted) == Some(key)))
        });
        self.state.conflict = duplicate.then_some(f);
        self.state.recording = None;
        self.relayout()?;
        self.paint()?;
        Ok((!duplicate).then_some((Action::Record(f), Some(key))))
    }
    fn pointer(&mut self, msg: u32, p: POINT) -> Option<Action> {
        let hit = self.layout.as_ref()?.hit_test(p);
        self.state.hover = hit;
        match msg {
            WM_LBUTTONDOWN => {
                self.down = None;
                self.state.focus = hit;
                self.state.pressed = hit;
            }
            WM_MOUSEMOVE if self.down.is_none() && hit != self.state.pressed => {
                self.state.pressed = None
            }
            WM_LBUTTONUP if self.down.is_none() => {
                return self.state.pressed.take().filter(|a| Some(*a) == hit);
            }
            _ => {}
        }
        None
    }
    fn key(
        &mut self,
        key: VIRTUAL_KEY,
        up: bool,
        modifiers: HOT_KEY_MODIFIERS,
    ) -> Result<Option<(Action, Option<Hotkey>)>> {
        if up {
            if self.down == Some(key) {
                self.down = None;
                if let Some(a) = self.state.pressed.take() {
                    return self.activate(a);
                }
            }
            return Ok(None);
        }
        if key == VK_ESCAPE {
            self.cancel_press();
            if self.state.recording.take().is_none() && self.state.conflict.take().is_none() {
                self.hide();
                return Ok(None);
            }
            self.relayout()?;
        } else if let Some(f) = self.state.recording {
            return self.record(f, Hotkey { modifiers, key });
        } else if matches!(key, VK_TAB | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN) {
            self.cancel_press();
            let reverse =
                matches!(key, VK_LEFT | VK_UP) || key == VK_TAB && modifiers.contains(MOD_SHIFT);
            self.state.hover = None;
            self.state.focus = Some(
                self.layout
                    .as_ref()
                    .ok_or(E_FAIL)?
                    .next_focus(self.state.focus, reverse),
            );
        } else if matches!(key, VK_RETURN | VK_SPACE) && self.state.focus.is_some() {
            self.cancel_press();
            self.down = Some(key);
            self.state.pressed = self.state.focus;
        } else {
            return Ok(None);
        }
        self.paint()?;
        Ok(None)
    }
    fn accepts(&self, msg: &MSG) -> bool {
        self.hwnd == msg.hwnd || (msg.message == WM_HOTKEY && self.state.recording.is_some())
    }
    fn handle(&mut self, msg: &MSG) -> Result<Option<(Action, Option<Hotkey>)>> {
        unsafe {
            let m = msg.message;
            if self.surface.is_none() {
                return Ok(None);
            }
            match m {
                CLOSE => self.hide(),
                BLUR if GetFocus() != self.hwnd => {
                    if self.menu() {
                        self.hide();
                    } else {
                        self.state.recording = None;
                        self.state.conflict = None;
                        self.relayout()?;
                        self.paint()?;
                    }
                }
                RELEASE if GetCapture() != self.hwnd && self.menu() => self.hide(),
                RELEASE if GetCapture() != self.hwnd && self.down.is_none() => {
                    self.cancel_press();
                    self.paint()?;
                }
                SYSTEM | RESIZE => {
                    self.stop();
                    self.state.theme = theme(self.state.preference);
                    self.refresh()?;
                }
                PAINT => self.paint()?,
                WM_TIMER if msg.wParam.0 == FRAME => {
                    if let Some(start) = self.started {
                        let t = start.elapsed().as_secs_f32() / SWITCH_DURATION.as_secs_f32();
                        if t >= 1. {
                            self.stop();
                        } else if let Some((_, v)) = &mut self.state.transition {
                            *v = t;
                        }
                        self.paint()?;
                    }
                }
                WM_MOUSELEAVE => {
                    self.state.hover = None;
                    if self.down.is_none() {
                        self.state.pressed = None;
                    }
                    self.paint()?;
                }
                WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                    let p = POINT {
                        x: msg.lParam.0 as i16 as i32,
                        y: (msg.lParam.0 >> 16) as i16 as i32,
                    };
                    let before = (self.state.hover, self.state.pressed);
                    let action = self.pointer(m, p);
                    if m == WM_MOUSEMOVE {
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            ..Default::default()
                        });
                        if before == (self.state.hover, self.state.pressed) {
                            return Ok(None);
                        }
                    } else if m == WM_LBUTTONDOWN {
                        if self.state.pressed.is_some() {
                            SetCapture(self.hwnd);
                        } else if self.menu() {
                            self.hide();
                            return Ok(None);
                        }
                    } else if !self.menu() && GetCapture() == self.hwnd {
                        let _ = ReleaseCapture();
                    }
                    if let Some(action) = action {
                        return self.activate(action);
                    }
                    self.paint()?;
                }
                WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN if self.menu() => self.hide(),
                WM_HOTKEY if let Some(f) = self.state.recording => {
                    let modifiers = HOT_KEY_MODIFIERS(msg.lParam.0 as u32 & 0xf);
                    let key = VIRTUAL_KEY((msg.lParam.0 >> 16) as u16);
                    return self.record(f, Hotkey { modifiers, key });
                }
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                    if m == WM_KEYDOWN
                        || m == WM_KEYUP
                        || self.state.recording.is_some() && msg.wParam.0 != VK_F4.0 as usize =>
                {
                    let up = matches!(m, WM_KEYUP | WM_SYSKEYUP);
                    if !up && msg.lParam.0 & (1 << 30) != 0 {
                        return Ok(None);
                    }
                    let mut modifiers = HOT_KEY_MODIFIERS(0);
                    for (vk, flag) in [
                        (VK_CONTROL, MOD_CONTROL),
                        (VK_SHIFT, MOD_SHIFT),
                        (VK_MENU, MOD_ALT),
                        (VK_LWIN, MOD_WIN),
                        (VK_RWIN, MOD_WIN),
                    ] {
                        if GetKeyState(vk.0 as i32) < 0 {
                            modifiers |= flag;
                        }
                    }
                    return self.key(VIRTUAL_KEY(msg.wParam.0 as u16), up, modifiers);
                }
                _ => {
                    DispatchMessageW(msg);
                }
            }
            Ok(None)
        }
    }
}
