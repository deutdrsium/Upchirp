#![windows_subsystem = "windows"]

#[cfg(feature = "annotate")]
mod annotate;
mod controls;
#[cfg(feature = "ocr")]
mod ocr;
mod output;
#[cfg(feature = "pin")]
mod pin;
mod selection;
mod settings;
#[cfg(test)]
mod tests;
mod view;
mod win_mouse;

use output::Image;
use settings::preferences::Preferences;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use upchirp::{Capture, Method, Monitor, monitors};
#[cfg(test)]
use view::ui::Style;
use view::ui::settings::{Action as Setting, Feature};
use view::ui::{Action, Phase};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, Interface, PCWSTR, PWSTR, Result, w},
};

const TRAY: u32 = WM_APP + 1;
const WAKE: u32 = WM_APP + 2;
// Modal Win32 loops can dispatch the wake-up before the outer loop resumes.
thread_local! {
    static CANCEL:Cell<bool> = const {Cell::new(false)};
    static RESTORE_TRAY:Cell<bool> = const {Cell::new(false)};
}
fn cancelled() -> bool {
    // Deliver pending sent notifications before committing output.
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(
            &mut msg,
            None,
            WM_DISPLAYCHANGE,
            WM_DISPLAYCHANGE,
            PM_NOREMOVE,
        );
    }
    CANCEL.get() || msg.message == WM_DISPLAYCHANGE
}
const REDRAW: u32 = WM_APP + 3;
const LOST: u32 = WM_APP + 4;
const TRAY_EVENT: u32 = WM_APP + 5;
const SETTINGS: u32 = WM_APP + 9;

fn dimensions(b: RECT) -> Result<(usize, usize)> {
    let w = b.right.checked_sub(b.left).ok_or(E_INVALIDARG)?;
    let h = b.bottom.checked_sub(b.top).ok_or(E_INVALIDARG)?;
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
        return Err(E_INVALIDARG.into());
    }
    Ok((w as usize, h as usize))
}

use selection::Drag;

struct Shot {
    #[cfg(feature = "annotate")]
    editor: Option<annotate::Editor>,
    #[cfg(feature = "ocr")]
    review: Option<ocr::Review>,
    screens: Vec<Image>,
    bounds: RECT,
    view: view::View,
    settling: Option<Instant>,
    motion: bool,
    pressed: Option<Action>,
    drag: Option<Drag>,
    selected: Option<RECT>,
    windows: Vec<RECT>,
    picking: bool,
    alt: bool,
}

fn desktop(monitors: &[Monitor]) -> Result<RECT> {
    let mut bounds = monitors.first().ok_or(E_FAIL)?.bounds;
    for monitor in monitors {
        let b = monitor.bounds;
        dimensions(b)?;
        bounds.left = bounds.left.min(b.left);
        bounds.top = bounds.top.min(b.top);
        bounds.right = bounds.right.max(b.right);
        bounds.bottom = bounds.bottom.max(b.bottom);
    }
    dimensions(bounds)?;
    Ok(bounds)
}

impl Shot {
    fn final_image(&self) -> Result<Image> {
        let bounds = self.selected.ok_or(E_INVALIDARG)?;
        if self.drag.is_some() || win_mouse::pending() || win_mouse::aborted() {
            return Err(E_ABORT.into());
        }
        #[cfg(feature = "annotate")]
        return annotate::final_image(self.editor.as_ref(), &self.screens, bounds);
        #[cfg(not(feature = "annotate"))]
        selected_pixels(&self.screens, bounds)
    }

    fn deliver<T>(
        &self,
        action: Action,
        send: impl FnOnce(Action, Image) -> Result<T>,
    ) -> Result<T> {
        if !self.view.ui.available.contains(&action)
            || !matches!(
                action,
                Action::Copy | Action::Save | Action::Pin | Action::Ocr | Action::Hang
            )
        {
            return Err(E_INVALIDARG.into());
        }
        send(action, self.final_image()?)
    }
    fn redraw(&mut self) -> Result<()> {
        self.view.draw_with(self.selected, |_target| {
            #[cfg(feature = "annotate")]
            if let Some(e) = self.editor.as_mut() {
                e.draw(_target, self.bounds, self.selected)?;
            }
            Ok(())
        })
    }
    fn freeze(hwnd: HWND, rack: HWND, prefs: &Preferences) -> Result<Self> {
        let monitors = monitors()?;
        let bounds = desktop(&monitors)?;
        let windows = selection::windows(hwnd, rack, bounds);
        let mut frames = Vec::new();
        for monitor in monitors {
            frames.push(
                Capture::open(monitor, Method::Gdi)?
                    .capture(Duration::from_secs(2))?
                    .ok_or(E_FAIL)?,
            );
        }
        let (w, h) = dimensions(bounds)?;
        let mut screens = Vec::new();
        for f in frames {
            screens.push(Image {
                bounds: f.bounds(),
                pixels: f.read_region(f.bounds())?,
            });
        }
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.left,
                bounds.top,
                w as i32,
                h as i32,
                SWP_NOACTIVATE,
            )?;
        }
        let mut view = view::View::new(hwnd, bounds, &screens)?;
        view.ui.style = prefs.style;
        view.ui.available.retain(|a| prefs.allows(a));
        #[cfg(feature = "annotate")]
        view.ui.disabled.push(Action::Undo);
        Ok(Self {
            settling: None,
            motion: false,
            pressed: None,
            #[cfg(feature = "annotate")]
            editor: None,
            #[cfg(feature = "ocr")]
            review: None,
            screens,
            bounds,
            view,
            drag: None,
            selected: None,
            windows,
            picking: false,
            alt: false,
        })
    }
    fn show(&mut self, hwnd: HWND, prefs: &Preferences) -> Result<()> {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() != hwnd {
                return Err(E_FAIL.into());
            }
            let _ = SetFocus(Some(hwnd));
            if GetFocus() != hwnd {
                return Err(E_FAIL.into());
            }
        }
        self.system_style(hwnd, prefs);
        win_mouse::apply(self, hwnd);
        self.view.draw(self.selected)
    }
}

fn selected_pixels(screens: &[Image], bounds: RECT) -> Result<Image> {
    if cancelled() {
        return Err(E_ABORT.into());
    }
    let image = output::crop(screens, bounds)?;
    if cancelled() {
        return Err(E_ABORT.into());
    }
    Ok(image)
}

fn cancel(hwnd: HWND, shot: &mut Option<Shot>) {
    unsafe {
        let _ = KillTimer(Some(hwnd), controls::CLOCK);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    if let Some(s) = shot.take() {
        view::release(s);
    }
    win_mouse::reset();
}

fn complete(
    hwnd: HWND,
    shot: &mut Option<Shot>,
    last: &mut Option<RECT>,
    result: Result<bool>,
) -> Result<()> {
    if cancelled() {
        cancel(hwnd, shot);
    } else if result? {
        *last = shot.as_ref().and_then(|s| s.selected);
        cancel(hwnd, shot);
    }
    Ok(())
}

fn alert(hwnd: Option<HWND>, message: PCWSTR) {
    unsafe {
        MessageBoxW(
            hwnd,
            message,
            w!("Upchirp"),
            MB_OK | MB_ICONERROR | MB_TOPMOST,
        );
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            TRAY => {
                let _ = PostMessageW(Some(hwnd), TRAY_EVENT, w, l);
            }
            #[cfg(feature = "annotate")]
            WM_CHAR => {
                // IMEs can send characters synchronously through DefWindowProcW.
                let _ = PostMessageW(Some(hwnd), annotate::CHARACTER, w, l);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                let _ = PostMessageW(Some(hwnd), SETTINGS, WPARAM(0), LPARAM(0));
            }
            WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE => {
                let _ = PostMessageW(Some(hwnd), LOST, w, l);
                return DefWindowProcW(hwnd, msg, w, l);
            }
            WM_ACTIVATEAPP if w.0 == 0 && IsWindowVisible(hwnd).as_bool() => {
                CANCEL.set(true);
                let _ = PostMessageW(Some(hwnd), WAKE, w, l);
            }
            id if id >= 0xc000 && id == RegisterWindowMessageW(w!("TaskbarCreated")) => {
                RESTORE_TRAY.set(true);
                let _ = PostMessageW(Some(hwnd), WAKE, w, l);
            }
            WM_CLOSE | WM_DISPLAYCHANGE => {
                if msg == WM_DISPLAYCHANGE {
                    view::invalidate();
                }
                CANCEL.set(true);
                let _ = PostMessageW(Some(hwnd), WAKE, w, l);
            }
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                let _ = PostMessageW(Some(hwnd), REDRAW, WPARAM(0), LPARAM(0));
            }
            WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize => {}
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
    }
    LRESULT(0)
}

fn window() -> Result<HWND> {
    unsafe {
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("Upchirp"),
            lpfnWndProc: Some(procedure),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Upchirp"),
            WS_POPUP,
            0,
            0,
            32,
            32,
            None,
            None,
            Some(class.hInstance),
            None,
        )
    }
}

fn tray(hwnd: HWND, key: Option<String>, op: NOTIFY_ICON_MESSAGE) -> Result<NOTIFYICONDATAW> {
    unsafe {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(None, IDI_APPLICATION)?,
            ..Default::default()
        };
        let tip = key.map_or_else(|| "Upchirp".to_owned(), |k| format!("Upchirp  {k}"));
        for (c, v) in icon.szTip.iter_mut().zip(tip.encode_utf16()) {
            *c = v;
        }
        Shell_NotifyIconW(op, &icon).ok()?;
        Ok(icon)
    }
}

fn pending(hwnd: HWND, shot: &mut Option<Shot>, icon: &NOTIFYICONDATAW) -> Result<()> {
    if CANCEL.replace(false) || win_mouse::aborted() {
        cancel(hwnd, shot);
    }
    if win_mouse::mask_failed() {
        alert(
            None,
            w!("系统阻止了 Win + 鼠标左键截图。请使用托盘或键盘快捷键。"),
        );
        win_mouse::reset();
    }
    if RESTORE_TRAY.replace(false) {
        unsafe {
            Shell_NotifyIconW(NIM_ADD, icon).ok()?;
        }
    }
    Ok(())
}

fn events(hwnd: HWND, icon: &mut NOTIFYICONDATAW, host: &mut settings::Host) -> Result<()> {
    #[cfg(feature = "pin")]
    let mut pins = pin::Pins::new()?;
    #[cfg(feature = "pin")]
    pins.configure(&host.prefs);
    let mut intent = Feature::Capture;
    let mut shot = None;
    let mut last = None;
    let mut msg = MSG::default();
    loop {
        pending(hwnd, &mut shot, icon)?;
        // A modal loop may have consumed WAKE during freeze/show.
        if (shot.is_none() && win_mouse::pending()) || win_mouse::released() {
            msg = MSG {
                hwnd,
                message: WAKE,
                ..Default::default()
            };
        } else {
            match unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 {
                0 => break,
                -1 => return Err(Error::from_thread()),
                _ => {}
            }
        }
        pending(hwnd, &mut shot, icon)?;
        #[cfg(feature = "pin")]
        let down = pins.down();
        #[cfg(not(feature = "pin"))]
        let down = false;
        let mut requested = None;
        if host.accepts(&msg) {
            let result = host.handle(&msg);
            win_mouse::recording(host.recording());
            let (action, key) = match result {
                Ok(Some(v)) => v,
                Ok(None) => continue,
                Err(_) => {
                    alert(None, w!("设置窗口操作失败。"));
                    continue;
                }
            };
            if shot.is_some() || win_mouse::pending() {
                continue;
            }
            match action {
                Setting::Exit => break,
                Setting::Settings => {
                    if host.open(msg.pt, &host.state(down)).is_err() {
                        alert(None, w!("设置窗口无法打开。"));
                    }
                    continue;
                }
                Setting::Run(f) => {
                    requested = Some(f);
                    msg.hwnd = hwnd;
                    msg.message = WAKE;
                }
                _ => {
                    #[cfg(feature = "pin")]
                    if let Setting::Toggle(f) = action
                        && pins.occupied(f)
                    {
                        alert(host.owner(), w!("请先取下绳上图片或关闭现有贴图。"));
                        continue;
                    }
                    let conflict = match host.change(hwnd, action, key) {
                        Ok(v) => v,
                        Err(_) => {
                            alert(host.owner(), w!("无法应用设置，已保留原值。"));
                            None
                        }
                    };
                    #[cfg(feature = "pin")]
                    pins.configure(&host.prefs);
                    if let Ok(updated) = tray(hwnd, host.capture_label(), NIM_MODIFY) {
                        *icon = updated;
                    }
                    let mut state = host.state(down);
                    state.conflict = conflict;
                    if host.update(&state).is_err() {
                        alert(None, w!("无法更新设置窗口。"));
                    }
                    continue;
                }
            }
        }
        if win_mouse::pending()
            && msg.hwnd == hwnd
            && matches!(msg.message, WM_KEYDOWN | WM_LBUTTONDOWN)
        {
            if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
                cancel(hwnd, &mut shot);
            }
            continue;
        }
        if msg.hwnd == hwnd
            && let Some(s) = shot.as_mut()
        {
            let before = s.selected;
            if s.alt_key(&msg, || {
                use windows::Win32::UI::Input::{
                    GetCurrentInputMessageSource, IMO_INJECTED, INPUT_MESSAGE_SOURCE,
                };
                let mut source = INPUT_MESSAGE_SOURCE::default();
                unsafe {
                    let _ = GetCurrentInputMessageSource(&mut source);
                }
                source.originId != IMO_INJECTED
                    && !win_mouse::pending()
                    && ![VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                        .into_iter()
                        .any(|key| unsafe { GetKeyState(key.0 as i32) < 0 })
            }) {
                if before == s.selected {
                    continue;
                }
                msg.message = REDRAW;
            }
        }
        #[cfg(feature = "ocr")]
        if host.prefs.enabled(Feature::Ocr) && ocr::handle(hwnd, &mut shot, &mut last, &msg) {
            continue;
        }
        #[cfg(feature = "pin")]
        if pins.handle(&msg, shot.is_some()) {
            continue;
        }
        if msg.hwnd != hwnd {
            unsafe {
                DispatchMessageW(&msg);
            }
            continue;
        }
        let m = msg.message;
        if m == TRAY_EVENT && msg.lParam.0 as u32 == WM_RBUTTONUP && shot.is_none() {
            if host.menu(msg.pt, &host.state(down)).is_err() {
                alert(None, w!("无法打开托盘菜单。"));
            }
            continue;
        }
        if m == WM_HOTKEY {
            requested = host.registered(&msg);
        }
        if m == TRAY_EVENT && msg.lParam.0 as u32 == WM_LBUTTONUP {
            requested = Some(Feature::Capture);
        }
        requested = requested.filter(|&f| host.prefs.enabled(f));
        if requested == Some(Feature::Rope) {
            #[cfg(feature = "pin")]
            if shot.is_none() && pins.toggle().is_err() {
                alert(None, w!("无法切换挂绳。"));
            }
            continue;
        }
        if shot.is_none()
            && ((m == WAKE && win_mouse::pending())
                || (requested.is_some() && win_mouse::reserve()))
        {
            host.dismiss();
            intent = requested.unwrap_or(Feature::Capture);
            #[cfg(feature = "pin")]
            let rack = pins.rack_hwnd();
            #[cfg(not(feature = "pin"))]
            let rack = HWND::default();
            match Shot::freeze(hwnd, rack, &host.prefs).and_then(|mut s| {
                if win_mouse::aborted() || cancelled() {
                    return Err(E_ABORT.into());
                }
                s.show(hwnd, &host.prefs)?;
                Ok(s)
            }) {
                Ok(s) => shot = Some(s),
                Err(e) => {
                    view::invalidate();
                    cancel(hwnd, &mut shot);
                    if e.code() != E_ABORT {
                        alert(None, w!("无法冻结或显示全部屏幕，请重试。"));
                    }
                }
            }
            continue;
        }
        let mut clicked = None;
        let mut dirty = m == REDRAW;
        if let Some(s) = shot.as_mut() {
            if m == WM_KEYDOWN
                && !matches!(
                    VIRTUAL_KEY(msg.wParam.0 as u16),
                    VK_SHIFT | VK_CONTROL | VK_LWIN | VK_RWIN
                )
            {
                s.picking = false;
            }
            match m {
                WM_TIMER if msg.wParam.0 == controls::CLOCK => dirty = s.tick(hwnd, Instant::now()),
                SETTINGS => {
                    s.system_style(hwnd, &host.prefs);
                    dirty = true;
                }
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP if !win_mouse::pending() => {
                    let moved = msg.pt != s.view.ui.pointer;
                    dirty = s.pointer(msg.pt);
                    if (m == WM_LBUTTONDOWN || m == WM_MOUSEMOVE && moved && s.picking)
                        && s.drag.is_none()
                        && let Some(r) = s.selected
                    {
                        let (layout, _) = s.view.layout(r);
                        if controls::on_panel(&layout, msg.pt) {
                            if m == WM_LBUTTONDOWN {
                                s.picking = false;
                                s.pressed = s.view.ui.hit_test(&layout, msg.pt);
                                if s.pressed.is_some() {
                                    unsafe {
                                        SetCapture(hwnd);
                                    }
                                }
                                continue;
                            }
                        } else if m == WM_MOUSEMOVE && s.window_at(msg.pt) != Some(r) {
                            s.pick(hwnd, msg.pt);
                            dirty = true;
                        }
                    }
                    if m == WM_LBUTTONUP
                        && let Some(action) = s.pressed.take()
                    {
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        if s.view.ui.hover != Some(action) {
                            continue;
                        }
                        clicked = Some(action);
                    }
                }
                LOST if unsafe { GetCapture() } != hwnd => s.pressed = None,
                _ => {}
            }
        }
        if clicked == Some(Action::Cancel) {
            cancel(hwnd, &mut shot);
            continue;
        }
        #[cfg(feature = "annotate")]
        if host.prefs.enabled(Feature::Annotate)
            && let Some(s) = shot.as_mut()
            && s.drag.is_none()
        {
            match annotate::handle(s, &msg, clicked) {
                Ok(true) => continue,
                Ok(false) => (),
                Err(_) => {
                    cancel(hwnd, &mut shot);
                    alert(None, w!("标注失败，截图已取消。"));
                    continue;
                }
            }
        }
        if m == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
            cancel(hwnd, &mut shot);
            continue;
        }
        if let Some(s) = shot.as_mut() {
            let before = s.selected;
            match m {
                WAKE | WM_MOUSEMOVE if win_mouse::pending() => {
                    win_mouse::apply(s, hwnd);
                    dirty = true;
                }
                WM_LBUTTONDOWN
                    if s.picking
                        || unsafe {
                            GetKeyState(VK_MENU.0 as i32) < 0
                                && GetKeyState(VK_CONTROL.0 as i32) >= 0
                                && GetKeyState(VK_SHIFT.0 as i32) >= 0
                        } =>
                {
                    let choosing = s.picking;
                    s.pick(hwnd, msg.pt);
                    if choosing {
                        s.picking = false;
                    }
                    dirty = true;
                }
                WM_LBUTTONDOWN => {
                    let fresh = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let drag = Drag::begin(msg.pt, s.selected, fresh);
                    s.selected = drag.at(msg.pt, s.bounds);
                    s.drag = Some(drag);
                    s.phase(hwnd, Phase::Dragging);
                    dirty = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
                WM_MOUSEMOVE | WM_LBUTTONUP if s.drag.is_some() => {
                    let drag = s.drag.as_ref().unwrap();
                    s.selected = drag.at(msg.pt, s.bounds);
                    if m == WM_LBUTTONUP {
                        if !s
                            .selected
                            .is_some_and(|r| selection::valid(r, s.bounds, &s.screens))
                        {
                            s.selected = drag.previous;
                        }
                        s.drag = None;
                        s.phase(hwnd, Phase::Settling(Duration::ZERO));
                        dirty = true;
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                    }
                }
                WM_KEYDOWN | WM_LBUTTONUP
                    if s.drag.is_none() && (m == WM_KEYDOWN || clicked.is_some()) =>
                {
                    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let repeat = m == WM_KEYDOWN && msg.lParam.0 & (1 << 30) != 0;
                    let action = clicked.or(match key {
                        VK_RETURN => Some(Action::Copy),
                        VK_C if ctrl => Some(Action::Copy),
                        VK_S if ctrl => Some(Action::Save),
                        #[cfg(feature = "pin")]
                        VK_P if !ctrl && !shift && host.prefs.enabled(Feature::Pin) => {
                            Some(Action::Pin)
                        }
                        _ => None,
                    });
                    if !repeat
                        && s.selected.is_some()
                        && let Some(action) = action
                    {
                        #[cfg(feature = "ocr")]
                        if action == Action::Ocr {
                            ocr::open(hwnd, s);
                            continue;
                        }
                        let result = s.deliver(action, |action, image| match action {
                            #[cfg(feature = "pin")]
                            Action::Pin => pins.add(image),
                            #[cfg(feature = "pin")]
                            Action::Hang => pins.hang(image),
                            Action::Save => {
                                output::save(hwnd, image, host.prefs.directory.as_deref())
                            }
                            Action::Copy => output::copy(hwnd, &image).map(|_| true),
                            _ => Err(E_INVALIDARG.into()),
                        });
                        if complete(hwnd, &mut shot, &mut last, result).is_err() {
                            let message = windows::core::HSTRING::from(format!(
                                "{}失败，选区已保留。请重试。",
                                action.label()
                            ));
                            alert(Some(hwnd), PCWSTR(message.as_ptr()));
                        }
                        continue;
                    }
                    let candidate = match key {
                        VK_A if ctrl && !repeat => {
                            selection::select_all(s.selected, msg.pt, s.bounds, &s.screens)
                        }
                        VK_R if ctrl && !repeat => last,
                        VK_W if !ctrl && !shift && !repeat => s.window_at(msg.pt),
                        _ => s
                            .selected
                            .and_then(|r| selection::nudge(r, s.bounds, key, ctrl, shift)),
                    };
                    if let Some(r) =
                        candidate.filter(|&r| selection::valid(r, s.bounds, &s.screens))
                    {
                        s.selected = Some(r);
                        if before != s.selected {
                            s.phase(hwnd, Phase::Settled);
                            s.hover();
                        }
                    }
                }
                LOST if s.drag.is_some() && unsafe { GetCapture() } != hwnd => {
                    s.selected = s.drag.take().unwrap().previous;
                    s.phase(hwnd, Phase::Settled);
                    dirty = true;
                }
                _ => {}
            }
            if (dirty || before != s.selected) && s.redraw().is_err() {
                view::invalidate();
                cancel(hwnd, &mut shot);
                alert(None, w!("显示失败，请重新截图。"));
            } else if !s.picking
                && s.drag.is_none()
                && s.selected.is_some()
                && intent != Feature::Capture
            {
                match std::mem::replace(&mut intent, Feature::Capture) {
                    #[cfg(feature = "ocr")]
                    Feature::Ocr => ocr::open(hwnd, s),
                    #[cfg(feature = "pin")]
                    Feature::Pin => {
                        let result = s.deliver(Action::Pin, |_, image| pins.add(image));
                        if complete(hwnd, &mut shot, &mut last, result).is_err() {
                            alert(Some(hwnd), w!("贴图失败，选区已保留。"));
                        }
                    }
                    #[cfg(feature = "annotate")]
                    Feature::Annotate => {
                        let event = MSG {
                            hwnd,
                            message: WM_LBUTTONUP,
                            ..Default::default()
                        };
                        if annotate::handle(s, &event, Some(Action::Rectangle)).is_err() {
                            alert(Some(hwnd), w!("无法启用标注。"));
                        }
                    }
                    _ => {}
                }
            }
        }
        unsafe {
            DispatchMessageW(&msg);
        }
    }
    cancel(hwnd, &mut shot);
    Ok(())
}

fn run() -> Result<()> {
    monitors()?;
    let hwnd = window()?;
    unsafe {
        let disabled = std::env::args_os().any(|a| a == "--no-win-mouse");
        let hooks = if disabled {
            None
        } else {
            win_mouse::Hooks::install(hwnd)
        };
        if !disabled && hooks.is_none() {
            alert(None, w!("Win + 鼠标左键注册失败。请使用托盘或快捷键。"));
        }
        let mut host = settings::Host::load(hwnd, hooks.is_some());
        let key = host.capture_label();
        if key.is_none() {
            alert(None, w!("截屏快捷键注册失败，请使用托盘。"));
        }
        let result = tray(hwnd, key, NIM_ADD).and_then(|mut icon| {
            let result = events(hwnd, &mut icon, &mut host);
            view::shutdown();
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon);
            result
        });
        host.unregister(hwnd);
        host.destroy();
        drop(hooks);
        let _ = DestroyWindow(hwnd);
        result
    }
}
fn main() {
    let apartment = unsafe {
        use windows::Win32::System::WinRT::*;
        RoInitialize(RO_INIT_SINGLETHREADED)
    };
    if run().is_err() {
        alert(None, w!("Upchirp 无法运行。"));
    }
    if apartment.is_ok() {
        unsafe { windows::Win32::System::WinRT::RoUninitialize() };
    }
}
