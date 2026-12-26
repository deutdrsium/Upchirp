use super::*;
use std::{
    sync::{
        atomic::{AtomicU8, AtomicU64, Ordering::SeqCst},
        mpsc,
    },
    thread,
};
use windows::Win32::System::Threading::GetCurrentThreadId;

const IDLE: u8 = 0;
const BUSY: u8 = 1;
const HELD: u8 = 2;
const RELEASED: u8 = 3;
const ABORT: u8 = 4;
const MASK_FAILED: u8 = 5;
const ARMED: u8 = 6;
const FREE: u8 = 7;
const PICK: u8 = 8;
const RECORDING: u8 = 9;
const ACTIVE: u8 = 10;
const HOLD_MS: u32 = 400;

// One producer (hook thread), one consumer (window thread). WAKE carries no
// coordinates, so a nested message pump cannot lose a release or replay it.
struct Gesture {
    phase: AtomicU8,
    start: AtomicU64,
    end: AtomicU64,
}
fn pack(p: POINT) -> u64 {
    (p.x as u32 as u64) | ((p.y as u64) << 32)
}
fn point(v: u64) -> POINT {
    POINT {
        x: v as i32,
        y: (v >> 32) as i32,
    }
}
impl Gesture {
    const fn new() -> Self {
        Self {
            phase: AtomicU8::new(IDLE),
            start: AtomicU64::new(0),
            end: AtomicU64::new(0),
        }
    }
    fn change(&self, from: u8, to: u8) -> bool {
        self.phase
            .compare_exchange(from, to, SeqCst, SeqCst)
            .is_ok()
    }
    fn begin(&self, p: POINT, phase: u8, from: u8) -> bool {
        if self.phase.load(SeqCst) != from {
            return false;
        }
        self.start.store(pack(p), SeqCst);
        self.end.store(pack(p), SeqCst);
        self.change(from, phase)
    }
    fn update(&self, p: POINT, up: bool) -> bool {
        if self.phase.load(SeqCst) != HELD {
            return false;
        }
        self.end.store(pack(p), SeqCst);
        up && self.change(HELD, RELEASED)
    }
    fn abort(&self) -> bool {
        self.change(FREE, ABORT)
            || self.change(PICK, ABORT)
            || self.change(HELD, ABORT)
            || self.change(RELEASED, ABORT)
    }
    fn reset(&self) {
        self.phase.store(IDLE, SeqCst);
    }
    fn region(&self, bounds: RECT, screens: &[Image]) -> Option<RECT> {
        let a = point(self.start.load(SeqCst));
        let b = point(self.end.load(SeqCst));
        if a == b {
            return None;
        }
        Drag::begin(a, None, true)
            .at(b, bounds)
            .filter(|&r| selection::valid(r, bounds, screens))
    }
}
static INPUT: Gesture = Gesture::new();

pub fn reserve() -> bool {
    INPUT.change(IDLE, BUSY) || INPUT.change(ARMED, BUSY)
}
pub fn recording(active: bool) {
    if active {
        if !INPUT.change(ARMED, RECORDING) {
            INPUT.change(IDLE, RECORDING);
        }
    } else {
        INPUT.change(RECORDING, IDLE);
    }
}
pub fn reset() {
    INPUT.reset();
}
pub fn released() -> bool {
    INPUT.phase.load(SeqCst) == RELEASED
}
pub fn mask_failed() -> bool {
    INPUT.change(MASK_FAILED, BUSY)
}
pub fn aborted() -> bool {
    INPUT.phase.load(SeqCst) == ABORT
}
pub fn pending() -> bool {
    matches!(INPUT.phase.load(SeqCst), HELD | RELEASED | FREE | PICK)
}
pub fn apply(s: &mut Shot, hwnd: HWND) {
    if INPUT.change(FREE, ACTIVE) || INPUT.change(BUSY, ACTIVE) {
        return;
    }
    if INPUT.change(PICK, ACTIVE) {
        s.pick(hwnd, point(INPUT.start.load(SeqCst)));
        // Ignore a synthetic WM_MOUSEMOVE produced by showing the overlay
        // if the pointer travelled during the freeze.
        let mut cursor = POINT::default();
        if unsafe { GetPhysicalCursorPos(&mut cursor) }.is_ok() {
            s.pointer(cursor);
        }
        return;
    }
    // Acquire the final point only after observing the release. A later move
    // can never replace it, even when freeze() took the entire drag.
    let released = INPUT.change(RELEASED, ACTIVE);
    if !released && INPUT.phase.load(SeqCst) != HELD {
        return;
    }
    s.selected = INPUT.region(s.bounds, &s.screens);
    s.view
        .ui
        .sample_pointer(point(INPUT.end.load(SeqCst)), &s.screens);
    if released {
        s.phase(hwnd, Phase::Settling(Duration::ZERO));
    } else if s.view.ui.phase != Phase::Dragging {
        s.phase(hwnd, Phase::Dragging);
    }
}

#[derive(Clone, Copy, Default)]
struct Keys {
    win: u8,
    alt: u8,
    since: Option<u32>,
    conflict: bool,
    cancelled_escape: bool,
    swallowing: bool,
}
fn blocked(pressed: impl Fn(VIRTUAL_KEY) -> bool) -> bool {
    [
        VK_CONTROL,
        VK_SHIFT,
        VK_RBUTTON,
        VK_MBUTTON,
        VK_XBUTTON1,
        VK_XBUTTON2,
    ]
    .into_iter()
    .any(pressed)
}
impl Keys {
    fn disarm(&mut self, input: &Gesture) {
        if self.since.take().is_some() {
            input.change(ARMED, IDLE);
        }
    }
    fn timeout(
        &mut self,
        input: &Gesture,
        now: u32,
        pressed: impl Fn(VIRTUAL_KEY) -> bool,
        mask: impl FnOnce() -> bool,
        wake: impl FnOnce() -> bool,
    ) -> bool {
        if !self
            .since
            .is_some_and(|t| now.wrapping_sub(t) as i32 >= HOLD_MS as i32)
        {
            return false;
        }
        self.since = None;
        if !input.change(ARMED, BUSY) {
            return false;
        }
        if !self.win_pressed(&pressed)
            || blocked(&pressed)
            || pressed(VK_MENU)
            || pressed(VK_LBUTTON)
            || !mask()
        {
            input.change(BUSY, IDLE);
            return false;
        }
        if input.change(BUSY, FREE) && !wake() {
            input.change(FREE, IDLE);
        }
        // A submitted replacement up stays delivered even if WAKE failed.
        true
    }
    fn win_pressed(&self, pressed: impl Fn(VIRTUAL_KEY) -> bool) -> bool {
        match self.win {
            1 => pressed(VK_LWIN),
            2 => pressed(VK_RWIN),
            _ => false,
        }
    }
    fn keyboard(
        &mut self,
        input: &Gesture,
        event: &KBDLLHOOKSTRUCT,
        pressed: impl Fn(VIRTUAL_KEY) -> bool,
        mask: impl FnOnce(Option<VIRTUAL_KEY>) -> bool,
        wake: impl FnOnce() -> bool,
    ) -> bool {
        if event.flags.contains(LLKHF_INJECTED) {
            return false;
        }
        let down = !event.flags.contains(LLKHF_UP);
        let vk = VIRTUAL_KEY(event.vkCode as u16);
        if down && matches!(vk, VK_LWIN | VK_RWIN) {
            // Async state still describes the instant before this down. Drop
            // missed releases before treating this press as an overdue repeat.
            let held = |left, right| u8::from(pressed(left)) | (u8::from(pressed(right)) << 1);
            let old = self.win;
            self.win &= held(VK_LWIN, VK_RWIN);
            self.alt &= held(VK_LMENU, VK_RMENU);
            if old != self.win {
                self.disarm(input);
            }
        }
        if vk == VK_ESCAPE {
            if self.cancelled_escape {
                self.cancelled_escape = down;
                return true;
            }
            if input.phase.load(SeqCst) == ACTIVE {
                return false;
            }
            if down && input.abort() {
                self.cancelled_escape = true;
                wake();
                return true;
            }
        }
        let bit = match vk {
            VK_LWIN => 1,
            VK_RWIN => 2,
            VK_MENU | VK_LMENU | VK_RMENU => {
                let bit = if vk == VK_RMENU { 2 } else { 1 };
                self.disarm(input);
                if down {
                    if self.win == 0 && self.alt == 0 {
                        self.conflict = false;
                    }
                    self.alt |= bit;
                    self.conflict |= self.alt == 3 || pressed(VK_CONTROL);
                } else {
                    self.alt &= !bit;
                    self.conflict |= self.win != 0;
                }
                return false;
            }
            _ => {
                if down && (self.win != 0 || self.alt != 0) {
                    self.disarm(input);
                    self.conflict = true;
                }
                return false;
            }
        };
        // A repeat or a physical release can beat the lower-priority WM_TIMER.
        let replaced = self.win == bit
            && self.timeout(
                input,
                event.time,
                &pressed,
                || mask((!down).then_some(vk)),
                wake,
            )
            && !down;
        if down {
            if self.win & bit != 0 {
                return false;
            }
            if self.win == 0 {
                // Account for pre-held keys once, before async state includes this down.
                self.conflict = self.alt != 0 && self.conflict
                    || self.swallowing
                    || input.phase.load(SeqCst) == RECORDING
                    || (1..=254).map(VIRTUAL_KEY).any(|k| {
                        k != vk
                            && (!matches!(k, VK_MENU | VK_LMENU | VK_RMENU) || self.alt == 0)
                            && pressed(k)
                    });
                if self.alt == 0 && !self.conflict && input.change(IDLE, ARMED) {
                    self.since = Some(event.time);
                }
            } else {
                self.disarm(input);
                self.conflict = true;
            }
            self.win |= bit;
        } else if self.win & bit != 0 {
            self.disarm(input);
            self.win &= !bit;
        }
        replaced
    }
    fn mouse(
        &mut self,
        input: &Gesture,
        msg: u32,
        p: POINT,
        pressed: impl Fn(VIRTUAL_KEY) -> bool,
        mask: impl FnOnce() -> bool,
        wake: impl FnOnce() -> bool,
    ) -> bool {
        if self.swallowing {
            if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP) && input.update(p, msg == WM_LBUTTONUP) {
                wake();
            }
            if msg == WM_LBUTTONUP {
                self.swallowing = false;
            }
            return matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP);
        }
        if msg == WM_MOUSEMOVE {
            return false;
        }
        let current = input.phase.load(SeqCst);
        if current == ACTIVE {
            return false;
        }
        self.disarm(input);
        if msg != WM_LBUTTONDOWN {
            if msg != WM_LBUTTONUP {
                self.conflict |= self.win != 0 || self.alt != 0;
            }
            return false;
        }
        if matches!(current, PICK | RELEASED) {
            self.swallowing = true;
            return true;
        }
        let frozen = current == FREE;
        if !frozen
            && (self.conflict
                || !self.win_pressed(&pressed)
                || blocked(&pressed)
                || pressed(VK_MENU) != (self.alt != 0)
                || current == RECORDING)
        {
            return false;
        }
        self.swallowing = true;
        // Even if UIPI rejects the mask, keep both halves of the click
        // away from the underlying window.
        let phase = if self.alt != 0 && !self.conflict && !blocked(&pressed) {
            PICK
        } else {
            HELD
        };
        if frozen {
            // The original WAKE already owns the freeze. Publish the click
            // before show consumes FREE, or pass it to the focused overlay.
            if phase == PICK {
                mask();
            }
            if !input.begin(p, phase, FREE) && input.phase.load(SeqCst) == ACTIVE {
                self.swallowing = false;
                return false;
            }
            return true;
        }
        let started = if mask() {
            input.begin(p, phase, IDLE)
        } else {
            input.change(IDLE, MASK_FAILED)
        };
        if started && !wake() {
            input.change(phase, IDLE);
            input.change(MASK_FAILED, IDLE);
        }
        true
    }
}
thread_local! {
    static KEYS: Cell<Keys> = Cell::new(Keys::default());
    static WINDOW: Cell<HWND> = Cell::new(HWND::default());
    static TIMER: Cell<usize> = const { Cell::new(0) };
    static FOREGROUND: Cell<HWND> = Cell::new(HWND::default());
}
fn stop_timer() {
    let id = TIMER.take();
    if id != 0 {
        unsafe {
            let _ = KillTimer(None, id);
        }
    }
}
fn save(mut keys: Keys, now: u32) {
    if let Some(start) = keys.since {
        let previous = KEYS.get();
        if previous.since != keys.since || previous.win != keys.win {
            stop_timer();
            FOREGROUND.set(unsafe { GetForegroundWindow() });
        }
        if TIMER.get() == 0 {
            let elapsed = (now.wrapping_sub(start) as i32).max(0) as u32;
            let id = unsafe { SetTimer(None, 0, HOLD_MS.saturating_sub(elapsed), None) };
            if id == 0 {
                keys.disarm(&INPUT);
            }
            TIMER.set(id);
        }
    } else {
        stop_timer();
    }
    KEYS.set(keys);
}
fn mask_hold(
    release: Option<VIRTUAL_KEY>,
    current: HWND,
    send: impl FnMut(&[INPUT_EVENT]) -> u32,
) -> bool {
    !current.is_invalid() && current == FOREGROUND.get() && mask_start(release, send)
}
fn wake() -> bool {
    unsafe { PostMessageW(Some(WINDOW.get()), WAKE, WPARAM(0), LPARAM(0)).is_ok() }
}
unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let event = &*(l.0 as *const KBDLLHOOKSTRUCT);
            let mut keys = KEYS.get();
            let swallow = keys.keyboard(
                &INPUT,
                event,
                pressed,
                |release| mask_hold(release, GetForegroundWindow(), send),
                wake,
            );
            // SendInput may reenter before the outer transition is saved.
            if !event.flags.contains(LLKHF_INJECTED) {
                save(keys, event.time);
            }
            if swallow {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

use windows::Win32::UI::Input::KeyboardAndMouse::INPUT as INPUT_EVENT;

fn send(events: &[INPUT_EVENT]) -> u32 {
    unsafe { SendInput(events, size_of::<INPUT_EVENT>() as i32) }
}

// Only a late Win-up needs replacement. Queue it after both mask events in
// one batch, otherwise the original up could reach the shell before the mask.
fn mask_start(release: Option<VIRTUAL_KEY>, mut send: impl FnMut(&[INPUT_EVENT]) -> u32) -> bool {
    let unused = VIRTUAL_KEY(0xe8);
    let events = [
        (unused, KEYBD_EVENT_FLAGS(0)),
        (unused, KEYEVENTF_KEYUP),
        (
            release.unwrap_or_default(),
            KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
        ),
    ]
    .map(|(key, flags)| INPUT_EVENT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    let count = if release.is_some() { 3 } else { 2 };
    match send(&events[..count]) {
        // Repair only the mask. An incomplete batch leaves the physical up intact.
        1 => send(&events[1..2]) == 1 && release.is_none(),
        n => n as usize == count,
    }
}

fn pressed(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}
fn mouse_event(msg: u32, p: POINT) -> bool {
    let mut keys = KEYS.get();
    let swallow = keys.mouse(&INPUT, msg, p, pressed, || mask_start(None, send), wake);
    if keys.since.is_none() {
        stop_timer();
    }
    KEYS.set(keys);
    swallow
}
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let event = &*(l.0 as *const MSLLHOOKSTRUCT);
            if event.flags & LLMHF_INJECTED == 0 && mouse_event(w.0 as u32, event.pt) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

pub struct Hooks(u32, Option<thread::JoinHandle<()>>);
impl Hooks {
    pub fn install(hwnd: HWND) -> Option<Self> {
        let window = hwnd.0 as usize;
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .spawn(move || unsafe {
                WINDOW.set(HWND(window as _));
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let Ok(module) = GetModuleHandleW(None) else {
                    return;
                };
                let Ok(k) =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(module.into()), 0)
                else {
                    return;
                };
                if let Ok(m) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(module.into()), 0) {
                    if tx.send(GetCurrentThreadId()).is_ok() {
                        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                            if msg.message == WM_TIMER
                                && msg.hwnd.is_invalid()
                                && msg.wParam.0 == TIMER.get()
                            {
                                stop_timer();
                                let mut keys = KEYS.get();
                                keys.timeout(
                                    &INPUT,
                                    msg.time,
                                    pressed,
                                    || mask_hold(None, GetForegroundWindow(), send),
                                    wake,
                                );
                                save(keys, msg.time);
                            } else {
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                    stop_timer();
                    let _ = UnhookWindowsHookEx(m);
                }
                let _ = UnhookWindowsHookEx(k);
            })
            .ok()?;
        Some(Self(rx.recv().ok()?, Some(handle)))
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        if unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok()
            && let Some(handle) = self.1.take()
        {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests;
