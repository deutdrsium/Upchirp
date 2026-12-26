mod model;
mod paint;

use super::*;
use model::*;

const RACK: i32 = 2;
const HIDE: i32 = 3;
const SCREEN_CHANGED: u32 = WM_APP + 7;
const CLOSE: u32 = WM_APP + 8;

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_CLOSE | WM_DISPLAYCHANGE => {
                let id = if msg == WM_CLOSE {
                    CLOSE
                } else {
                    CANCEL.set(true);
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
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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

fn screen() -> Result<RECT> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p)?;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info).ok()?;
        Ok(info.rcWork)
    }
}

struct Drag {
    index: usize,
    start: POINT,
    last: POINT,
}

pub(super) struct Pins {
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

    pub fn new() -> Result<Self> {
        Self::register()?;
        unsafe {
            let rack = Window::new()?;
            for (id, key) in [(RACK, VK_F10), (HIDE, VK_F11)] {
                if RegisterHotKey(
                    Some(rack.0),
                    id,
                    MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                    key.0 as u32,
                )
                .is_err()
                {
                    alert(
                        None,
                        if id == RACK {
                            w!("晾衣架快捷键 Ctrl+Shift+F10 已被占用。")
                        } else {
                            w!("贴图显隐快捷键 Ctrl+Shift+F11 已被占用。")
                        },
                    );
                }
            }
            Ok(Self {
                rack,
                board: Board::default(),
                drag: None,
            })
        }
    }

    pub fn add(&mut self, original: Image) -> Result<bool> {
        let item = Item::new(Window::new()?, original);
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

    fn refresh(&self) {
        for (i, item) in self.board.items.iter().enumerate() {
            if self.board.hidden || i < self.board.count {
                item.window.hide();
            } else {
                let _ = item.window.show(item.free);
            }
        }
        if let Some(r) = self.board.visible_rack() {
            let _ = self.rack.show(r);
        } else {
            self.rack.hide();
        }
    }

    fn stop(&mut self) {
        if self.drag.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.rack.0), 1);
            }
            self.refresh();
        }
    }

    // An inactive window cannot capture the mouse reliably outside its bounds.
    // Sample only for the duration of a pressed drag, including outside the app.
    fn tick(&mut self) {
        let Some(d) = &mut self.drag else {
            return;
        };
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            self.stop();
            return;
        }
        let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
        if p == d.last && down {
            return;
        }
        let dx = p.x - d.start.x;
        let dy = p.y - d.start.y;
        if dx.abs() + dy.abs() >= 4 {
            let target = self.board.target(d.index, d.start, p);
            if down {
                let window = &self.board.items[d.index].window;
                if let Some(slot) = self.board.slot(p) {
                    let r = self.board.rack.unwrap();
                    let width = self.board.slot_width(r);
                    let left = (r.left + slot as i32 * width).min(r.right - width);
                    let _ = window.show(rect(left, r.top, width, size(r).1));
                } else {
                    let _ = window.show(target);
                }
                d.last = p;
            } else {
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
            self.board.slot(msg.pt).filter(|i| *i < self.board.count)
        } else {
            self.board.items.iter().position(|p| p.window.0 == msg.hwnd)
        };
        if !rack && index.is_none() {
            if self.drag.is_some()
                && (selecting || msg.message == WM_HOTKEY || msg.message == TRAY_EVENT)
            {
                self.stop();
            }
            return false;
        }
        if msg.message == WM_PAINT {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(msg.hwnd, &mut ps);
                let mut client = RECT::default();
                if GetClientRect(msg.hwnd, &mut client).is_ok() {
                    if rack {
                        paint::rack(dc, &self.board, client);
                    } else if let Some(i) = index {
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
                }
                let _ = EndPaint(msg.hwnd, &ps);
            }
        } else if msg.message == SCREEN_CHANGED && rack {
            self.stop();
            if let Ok(work) = screen() {
                if self.board.rack.is_some() {
                    self.board.rack = Some(strip(work));
                }
                for item in &mut self.board.items {
                    if unsafe { MonitorFromRect(&item.free, MONITOR_DEFAULTTONULL) }.is_invalid() {
                        let (w, h) = size(item.free);
                        item.free = rect(work.left, work.top, w, h);
                    }
                }
                self.refresh();
            }
        } else if !selecting {
            match msg.message {
                WM_HOTKEY if rack => {
                    self.stop();
                    match msg.wParam.0 as i32 {
                        RACK => {
                            if self.board.rack.take().is_none() || self.board.hidden {
                                self.board.rack = screen().ok().map(strip);
                                self.board.hidden = false;
                            }
                        }
                        HIDE => self.board.hidden = !self.board.hidden,
                        _ => {}
                    }
                    self.refresh();
                }
                WM_TIMER | WM_LBUTTONUP => self.tick(),
                CLOSE if rack => {
                    self.stop();
                    self.board.rack = None;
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
                if unsafe { SetTimer(Some(self.rack.0), 1, 16, None) } != 0 {
                    self.drag = Some(Drag {
                        index: i,
                        start: msg.pt,
                        last: msg.pt,
                    });
                }
            }
            WM_MOUSEWHEEL if i >= self.board.count => {
                let delta = (msg.wParam.0 >> 16) as i16;
                item.scale(msg.pt, i32::from(delta.signum()) * 10);
                let _ = item.window.show(item.free);
            }
            WM_RBUTTONUP => {
                if output::copy(msg.hwnd, &item.original).is_err() {
                    alert(None, w!("贴图复制失败，请重试。"));
                }
            }
            WM_MBUTTONUP | CLOSE => {
                self.board.remove(i);
                self.refresh();
            }
            _ => {}
        }
    }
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
        drop(board.remove(0));
        assert!(!IsWindow(Some(first)).as_bool());
        assert!(IsWindow(Some(second)).as_bool());
        drop(board);
        assert!(!IsWindow(Some(second)).as_bool());
    }
    Ok(())
}
