mod clock;
mod model;
mod motion;
mod paint;

use super::*;
use model::*;
use motion::Motion;
use std::time::Instant;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::*;

const HIDE: i32 = 3;
const THROUGH: i32 = 4;
const UNDO: i32 = 5;
const SCREEN_CHANGED: u32 = WM_APP + 7;
const CLOSE: u32 = WM_APP + 8;

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_CLOSE | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                let id = if msg == WM_CLOSE {
                    CLOSE
                } else {
                    if msg == WM_DISPLAYCHANGE {
                        CANCEL.set(true);
                    }
                    SCREEN_CHANGED
                };
                let _ = PostMessageW(Some(hwnd), id, w, l);
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
    }
    LRESULT(0)
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

impl Window {
    fn new() -> Result<Self> {
        unsafe {
            Ok(Self(CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
                w!("UpchirpPin"),
                w!("Upchirp"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?))
        }
    }

    fn appearance(&self, opacity: i32, through: bool) -> Result<()> {
        unsafe {
            let old = GetWindowLongW(self.0, GWL_EXSTYLE) as u32;
            let mut style = old | WS_EX_LAYERED.0;
            if through {
                style |= WS_EX_TRANSPARENT.0;
            } else {
                style &= !WS_EX_TRANSPARENT.0;
            }
            if old != style && SetWindowLongW(self.0, GWL_EXSTYLE, style as i32) == 0 {
                return Err(Error::from_thread());
            }
            SetLayeredWindowAttributes(self.0, COLORREF(0), (opacity * 255 / 100) as u8, LWA_ALPHA)
        }
    }

    fn show(&self, r: RECT) -> Result<()> {
        let (w, h) = size(r);
        unsafe {
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                w,
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            )?;
            let _ = InvalidateRect(Some(self.0), None, false);
        }
        Ok(())
    }

    fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.0, SW_HIDE);
        }
    }
}

fn work_area(monitor: HMONITOR) -> Result<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut info).ok()?;
    }
    Ok(info.rcWork)
}

fn rack_dpi(monitor: HMONITOR) -> u32 {
    let (mut x, mut y) = (96, 96);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x
}

fn screen(board: &mut Board) -> Result<RECT> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p)?;
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        board.dpi = rack_dpi(monitor);
        Ok(strip(work_area(monitor)?, board.dpi))
    }
}

// Inactive windows lose ordinary mouse messages at their edges. Subscribe to
// mouse events only during a drag and leave normal system input routing intact.
fn drag_events(target: Option<HWND>) -> Result<()> {
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if target.is_some() {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: target.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }
}

fn released(msg: &MSG) -> bool {
    let mut raw = RAWINPUT::default();
    let mut len = size_of::<RAWINPUT>() as u32;
    unsafe {
        let read = GetRawInputData(
            HRAWINPUT(msg.lParam.0 as _),
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut len,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if read == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return true;
        }
        let up = if GetSystemMetrics(SM_SWAPBUTTON) == 0 {
            RI_MOUSE_LEFT_BUTTON_UP
        } else {
            RI_MOUSE_RIGHT_BUTTON_UP
        };
        u32::from(raw.data.mouse.Anonymous.Anonymous.usButtonFlags) & up != 0
    }
}

struct Drag {
    index: usize,
    start: POINT,
    last: POINT,
    vx: f64,
}

impl Drop for Drag {
    fn drop(&mut self) {
        let _ = drag_events(None);
    }
}

pub(super) struct Pins {
    enabled: bool,
    rope: bool,
    animation: bool,
    theme: Option<view::ui::Theme>,
    surface: Option<paint::Surface>,
    dark: bool,
    motion: Motion,
    clock: Option<std::sync::mpsc::SyncSender<()>>,
    generation: usize,
    wheel: i32,
    through_registered: bool,
    rack: Window,
    board: Board,
    drag: Option<Drag>,
}

impl Pins {
    fn register() -> Result<()> {
        unsafe {
            let class = WNDCLASSW {
                hInstance: GetModuleHandleW(None)?.into(),
                lpszClassName: w!("UpchirpPin"),
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            Ok(())
        }
    }

    pub fn configure(&mut self, p: &Preferences) {
        let enabled = p.enabled(Feature::Pin);
        if enabled != self.enabled {
            self.enabled = enabled;
            self.through_registered = false;
            unsafe {
                for (id, key, warning) in [
                    (HIDE, VK_F11, w!("贴图显隐快捷键 Ctrl+Shift+F11 已被占用。")),
                    (THROUGH, VK_F6, w!("Ctrl+Shift+F6 不可用，已禁用贴图穿透。")),
                    (UNDO, VK_F7, w!("撤销关闭快捷键 Ctrl+Shift+F7 不可用。")),
                ] {
                    if !enabled {
                        let _ = UnregisterHotKey(Some(self.rack.0), id);
                        continue;
                    }
                    if RegisterHotKey(
                        Some(self.rack.0),
                        id,
                        MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                        key.0 as u32,
                    )
                    .is_err()
                    {
                        alert(None, warning);
                    } else if id == THROUGH {
                        self.through_registered = true;
                    }
                }
            }
        }
        if !self.through_registered {
            self.board.through = false;
        }
        self.rope = p.enabled(Feature::Rope);
        if !self.rope {
            self.board.rack = None;
        }
        self.theme = p.theme;
        self.dark = settings::theme(self.theme) == view::ui::Theme::Dark;
        self.animation = p.animation;
        self.refresh();
    }
    pub fn occupied(&self, f: Feature) -> bool {
        match f {
            Feature::Pin => !self.board.items.is_empty(),
            Feature::Rope => self.board.count > 0,
            _ => false,
        }
    }
    pub fn rack_hwnd(&self) -> HWND {
        self.rack.0
    }
    pub fn down(&self) -> bool {
        self.board.visible_rack().is_some() && !self.motion.closing
    }
    pub fn toggle(&mut self) -> Result<()> {
        if self.rope {
            self.stop();
            if self.board.visible_rack().is_none() {
                self.board.rack = Some(screen(&mut self.board)?);
                self.board.hidden = false;
            } else {
                self.motion.closing = !self.motion.closing;
            }
            self.refresh();
        }
        Ok(())
    }
    pub fn new() -> Result<Self> {
        Self::register()?;
        let rack = Window::new()?;
        Ok(Self {
            enabled: false,
            rope: false,
            theme: None,
            animation: false,
            surface: None,
            dark: false,
            motion: Motion::default(),
            clock: None,
            generation: 0,
            wheel: 0,
            through_registered: false,
            rack,
            board: Board::default(),
            drag: None,
        })
    }

    pub fn add(&mut self, original: Image) -> Result<bool> {
        let item = Item::new(Window::new()?, original);
        item.window.appearance(100, self.board.through)?;
        if cancelled() {
            return Ok(false);
        }
        item.window.show(item.free)?;
        if cancelled() {
            return Ok(false);
        }
        self.board.items.push(item);
        self.board.hidden = false;
        self.refresh();
        Ok(true)
    }

    pub fn hang(&mut self, original: Image) -> Result<bool> {
        let item = Item::new(Window::new()?, original);
        if cancelled() {
            return Ok(false);
        }
        let b = &mut self.board;
        let previous = (b.rack, b.dpi, b.page, b.hidden);
        if b.rack.is_none() {
            let monitor = unsafe { MonitorFromRect(&item.free, MONITOR_DEFAULTTONEAREST) };
            let work = work_area(monitor)?;
            b.dpi = rack_dpi(monitor);
            b.rack = Some(strip(work, b.dpi));
        }
        self.motion.closing = false;
        b.hang(item);
        self.refresh();
        let aborted = cancelled();
        if !aborted
            && self.board.visible_rack().is_some()
            && unsafe { IsWindowVisible(self.rack.0) }.as_bool()
        {
            return Ok(true);
        }
        let b = &mut self.board;
        b.remove(b.count - 1);
        (b.rack, b.dpi, b.page, b.hidden) = previous;
        self.refresh();
        if aborted {
            Ok(false)
        } else {
            Err(E_FAIL.into())
        }
    }

    fn next_frame(&mut self) {
        if !self.motion.active() {
            self.clock = None;
            return;
        }
        if self.clock.is_none()
            && let Some(r) = self.board.visible_rack()
        {
            self.generation = self.generation.wrapping_add(1);
            let monitor = unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) };
            self.clock = clock::start(self.rack.0, monitor, self.generation).ok();
        }
        if self
            .clock
            .as_ref()
            .is_none_or(|tx| tx.try_send(()).is_err())
        {
            self.clock = None;
            self.motion.settle();
        }
    }

    fn refresh(&mut self) {
        self.motion.sync(
            &self.board,
            self.animation && settings::motion(),
            Instant::now(),
        );
        if self.clock.is_none() || !self.motion.active() {
            self.next_frame();
        }
        for (i, item) in self.board.items.iter().enumerate() {
            let _ = item
                .window
                .appearance(item.opacity, self.board.through && i >= self.board.count);
            if self.board.hidden || i < self.board.count {
                item.window.hide();
            } else {
                let _ = item.window.show(item.free);
            }
        }
        self.present();
        if self.board.visible_rack().is_some() {
            unsafe {
                let _ = SetWindowPos(
                    self.rack.0,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    fn present(&mut self) {
        if self.motion.closing && !self.motion.active() {
            self.board.rack = None;
            self.motion.sync(&self.board, false, Instant::now());
        }
        if let Some(bounds) = self.board.visible_rack() {
            if paint::Surface::present(
                &mut self.surface,
                self.rack.0,
                bounds,
                &self.board,
                &self.motion,
                self.dark,
            )
            .is_ok()
            {
                return;
            }
            self.surface = None;
            self.clock = None;
            self.board.rack = None;
            self.motion.sync(&self.board, false, Instant::now());
        }
        self.rack.hide();
    }

    fn stop(&mut self) {
        if self.drag.take().is_some() {
            self.refresh();
        }
    }

    fn drag_to(&mut self, p: POINT, down: bool) {
        let Some(d) = &mut self.drag else {
            return;
        };
        if p == d.last && down {
            return;
        }
        let dx = p.x - d.start.x;
        let dy = p.y - d.start.y;
        if dx.abs() + dy.abs() >= 4 {
            if p != d.last {
                d.vx = 0.6 * d.vx + 0.4 * (p.x - d.last.x) as f64 / self.board.scale();
            }
            let target = self.board.target(d.index, d.start, p);
            if down {
                let window = &self.board.items[d.index].window;
                if self.board.slot(p).is_some() {
                    let r = self.board.rack.unwrap();
                    let width = (118. * self.board.scale()) as i32;
                    let height = (76. * self.board.scale()) as i32;
                    let left = (p.x - width / 2).clamp(r.left, (r.right - width).max(r.left));
                    let _ = window.show(rect(left, p.y - height / 2, width, height));
                } else {
                    let _ = window.show(target);
                }
                d.last = p;
            } else {
                if self.board.slot(p).is_some() {
                    self.motion.drop_velocity =
                        Some((self.board.items[d.index].id, d.vx.clamp(-15., 15.)));
                }
                self.board.place(d.index, p, target);
            }
        }
        if !down {
            self.stop();
        }
    }

    pub fn handle(&mut self, msg: &MSG, selecting: bool) -> bool {
        let rack = msg.hwnd == self.rack.0;
        let index = if rack {
            self.motion.frame.hit(&self.board, msg.pt).filter(|_| {
                let r = self.board.rack.unwrap();
                let scale = self.board.scale() as f32;
                !self.surface.as_ref().is_some_and(|s| {
                    s.painter.on_indicator(
                        (msg.pt.x - r.left) as f32 / scale,
                        (msg.pt.y - r.top) as f32 / scale - self.motion.frame.offset as f32,
                    )
                })
            })
        } else {
            self.board.items.iter().position(|p| p.window.0 == msg.hwnd)
        };
        if !rack && index.is_none() {
            if self.drag.is_some()
                && (selecting || matches!(msg.message, WM_HOTKEY | TRAY_EVENT | WAKE))
            {
                self.stop();
            }
            return false;
        }
        if msg.message == WM_PAINT && rack {
            unsafe {
                let _ = ValidateRect(Some(self.rack.0), None);
            }
        } else if msg.message == WM_PAINT {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(msg.hwnd, &mut ps);
                let mut client = RECT::default();
                if GetClientRect(msg.hwnd, &mut client).is_ok()
                    && let Some(i) = index
                {
                    let item = &self.board.items[i];
                    let preview = self
                        .drag
                        .as_ref()
                        .is_some_and(|d| d.index == i && self.board.slot(d.last).is_some());
                    paint::image(
                        dc,
                        if preview { &item.thumb } else { &item.original },
                        client,
                    );
                }
                let _ = EndPaint(msg.hwnd, &ps);
            }
        } else if msg.message == clock::FRAME && rack {
            if self.clock.is_some() && msg.wParam.0 == self.generation {
                self.motion.advance(Instant::now());
                self.next_frame();
                self.present();
            }
        } else if msg.message == SCREEN_CHANGED && rack {
            self.stop();
            self.clock = None;
            self.dark = settings::theme(self.theme) == view::ui::Theme::Dark;
            if let Some(r) = self.board.rack {
                self.board.dpi = rack_dpi(unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) });
            }
            self.board.reflow(|r| unsafe {
                work_area(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)).ok()
            });
            self.refresh();
        } else if msg.message == WM_INPUT && rack {
            if self.drag.is_some() {
                self.drag_to(msg.pt, !released(msg));
            }
            unsafe {
                DefWindowProcW(msg.hwnd, msg.message, msg.wParam, msg.lParam);
            }
        } else if !selecting && self.enabled {
            match msg.message {
                WM_HOTKEY if rack => {
                    self.stop();
                    match msg.wParam.0 as i32 {
                        HIDE => self.board.hidden = !self.board.hidden,
                        THROUGH => self.board.toggle_through(self.through_registered),
                        UNDO => {
                            let count = self.board.count;
                            if self.board.undo(Window::new).is_err() {
                                alert(None, w!("恢复贴图失败，请重试。"));
                            } else if self.board.count > count && self.board.rack.is_none() {
                                if self.rope {
                                    self.board.rack = screen(&mut self.board).ok();
                                } else {
                                    self.board.count = 0;
                                }
                            }
                        }
                        _ => {}
                    }
                    self.refresh();
                }
                WM_MOUSEWHEEL if rack && self.drag.is_none() => {
                    self.wheel += i32::from((msg.wParam.0 >> 16) as i16);
                    let pages = self.wheel / WHEEL_DELTA as i32;
                    self.wheel %= WHEEL_DELTA as i32;
                    if pages != 0 && self.board.turn(-pages) {
                        self.refresh();
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONUP
                    if rack && self.drag.is_none() && msg.wParam.0 & 4 != 0 =>
                {
                    if self
                        .board
                        .turn(if msg.message == WM_LBUTTONDOWN { 1 } else { -1 })
                    {
                        self.refresh();
                    }
                }
                WM_LBUTTONUP => self.drag_to(msg.pt, false),
                WM_MOUSEMOVE if self.drag.is_some() => self.drag_to(msg.pt, msg.wParam.0 & 1 != 0),
                CLOSE if rack => {
                    self.stop();
                    self.motion.closing = true;
                    self.refresh();
                }
                _ if self.drag.is_none() => {
                    if let Some(i) = index {
                        self.input(i, msg);
                    }
                }
                _ => {}
            }
        }
        true
    }

    fn input(&mut self, i: usize, msg: &MSG) {
        let item = &mut self.board.items[i];
        match msg.message {
            WM_LBUTTONDOWN => {
                if drag_events(Some(self.rack.0)).is_ok() {
                    self.drag = Some(Drag {
                        index: i,
                        start: msg.pt,
                        last: msg.pt,
                        vx: 0.,
                    });
                }
            }
            WM_MOUSEWHEEL if i >= self.board.count => {
                item.wheel(msg.pt, msg.wParam);
                let _ = item.window.appearance(item.opacity, self.board.through);
                let _ = item.window.show(item.free);
            }
            WM_RBUTTONUP => {
                if output::copy(msg.hwnd, &item.original).is_err() {
                    alert(None, w!("贴图复制失败，请重试。"));
                }
            }
            WM_MBUTTONUP | CLOSE => {
                self.board.close(i);
                self.refresh();
            }
            _ => {}
        }
    }
}

#[test]
#[ignore]
fn measure_wakes() -> Result<()> {
    Pins::register()?;
    let rack = Window::new()?;
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST);
        let clock = clock::start(rack.0, monitor, 1)?;
        let mut msg = MSG::default();
        let mut prev = Instant::now();
        let mut samples = vec![];
        for _ in 0..90 {
            clock.try_send(()).unwrap();
            assert!(GetMessageW(&mut msg, Some(rack.0), clock::FRAME, clock::FRAME).0 > 0);
            let now = Instant::now();
            samples.push((now - prev).as_micros());
            prev = now;
        }
        drop(clock);
        samples.sort();
        println!(
            "frame wake n=90 mean {}us p50 {}us p95 {}us",
            samples.iter().sum::<u128>() / 90,
            samples[45],
            samples[85]
        );
    }
    Ok(())
}

#[test]
fn closing_and_dropping_release_hidden_windows() -> Result<()> {
    Pins::register()?;
    let mut board = Board::default();
    for _ in 0..2 {
        board.items.push(Item::new(
            Window::new()?,
            Image {
                bounds: rect(0, 0, 1, 1),
                pixels: vec![0; 4],
            },
        ));
    }
    let first = board.items[0].window.0;
    let second = board.items[1].window.0;
    unsafe {
        assert!(!IsWindowVisible(first).as_bool());
        assert_ne!(
            GetWindowLongW(first, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0,
            0
        );
        board.items[0].window.appearance(50, true)?;
        assert_ne!(
            GetWindowLongW(first, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0,
            0
        );
        board.items[0].window.appearance(100, false)?;
        assert_eq!(
            GetWindowLongW(first, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0,
            0
        );
        board.close(0);
        assert!(!IsWindow(Some(first)).as_bool());
        assert!(IsWindow(Some(second)).as_bool());
        drop(board);
        assert!(!IsWindow(Some(second)).as_bool());
    }
    let mut pins = Pins {
        enabled: true,
        rope: true,
        theme: None,
        animation: false,
        surface: None,
        dark: false,
        motion: Motion::default(),
        clock: None,
        generation: 0,
        wheel: 0,
        through_registered: false,
        rack: Window::new()?,
        board: Board::default(),
        drag: None,
    };
    let rack = pins.rack_hwnd();
    assert!(!unsafe { IsWindowVisible(rack) }.as_bool());
    let style = unsafe { GetWindowLongW(rack, GWL_EXSTYLE) } as u32;
    assert_ne!(style & WS_EX_LAYERED.0, 0);
    assert_ne!(style & WS_EX_TOPMOST.0, 0);
    assert_eq!(style & WS_EX_TRANSPARENT.0, 0);
    pins.board.rack = Some(rect(-1080, 0, 1080, 288));
    for _ in 0..11 {
        pins.board.hang(Item::new(
            Window::new()?,
            Image {
                bounds: rect(0, 0, 1, 1),
                pixels: vec![0; 4],
            },
        ));
    }
    assert!(pins.occupied(Feature::Pin) && pins.occupied(Feature::Rope));
    pins.board.through = true;
    let prefs = Preferences {
        theme: Some(view::ui::Theme::Dark),
        animation: false,
        ..Default::default()
    };
    pins.board.hidden = true;
    pins.configure(&prefs);
    pins.board.hidden = false;
    assert!(pins.dark && !pins.board.through);
    assert!(!pins.motion.active() && pins.clock.is_none());
    assert_eq!(pins.board.count, 11);
    pins.board.page = 0;
    let now = Instant::now();
    pins.motion.sync(&pins.board, true, now);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    pins.clock = Some(tx);
    for tick in 1..=10 {
        pins.next_frame();
        rx.try_recv().unwrap();
        pins.motion.advance(now + Duration::from_millis(tick * 25));
    }
    pins.next_frame();
    assert!(pins.clock.is_none());
    let mut msg = MSG {
        hwnd: pins.rack.0,
        message: WM_LBUTTONDOWN,
        pt: POINT { x: -540, y: 180 },
        ..Default::default()
    };
    assert!(pins.handle(&msg, false));
    assert!(pins.drag.is_none());
    assert_eq!(pins.board.page, 0);
    // Exercise the message path without presenting the layered window.
    pins.board.hidden = true;
    for (message, wparam, page) in [
        (WM_MOUSEWHEEL, (-60i16 as u16 as usize) << 16, 0),
        (WM_MOUSEWHEEL, (-60i16 as u16 as usize) << 16, 1),
        (WM_LBUTTONDOWN, 5, 2),
        (WM_LBUTTONDOWN, 5, 0),
        (WM_MOUSEWHEEL, 120 << 16, 2),
    ] {
        msg.message = message;
        msg.wParam = WPARAM(wparam);
        assert!(pins.handle(&msg, false));
        assert_eq!(pins.board.page, page);
        assert!(pins.drag.is_none());
        assert!(!unsafe { IsWindowVisible(pins.rack.0) }.as_bool());
    }
    Ok(())
}
