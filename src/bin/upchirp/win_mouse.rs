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
    fn begin(&self, p: POINT) -> bool {
        if !self.change(IDLE, BUSY) {
            return false;
        }
        self.start.store(pack(p), SeqCst);
        self.end.store(pack(p), SeqCst);
        self.change(BUSY, HELD)
    }
    fn update(&self, p: POINT, up: bool) -> bool {
        if self.phase.load(SeqCst) != HELD {
            return false;
        }
        self.end.store(pack(p), SeqCst);
        up && self.change(HELD, RELEASED)
    }
    fn abort(&self) -> bool {
        self.change(HELD, ABORT) || self.change(RELEASED, ABORT)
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
    INPUT.change(IDLE, BUSY)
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
    matches!(INPUT.phase.load(SeqCst), HELD | RELEASED)
}
pub fn apply(s: &mut Shot, hwnd: HWND) {
    // Acquire the final point only after observing the release. A later move
    // can never replace it, even when freeze() took the entire drag.
    let released = INPUT.change(RELEASED, BUSY);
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
    conflict: bool,
    cancelled_escape: bool,
    swallowing: bool,
}
impl Keys {
    fn key(&mut self, input: &Gesture, vk: VIRTUAL_KEY, down: bool) -> bool {
        if vk == VK_ESCAPE {
            if self.cancelled_escape {
                self.cancelled_escape = down;
                return true;
            }
            if down && input.abort() {
                self.cancelled_escape = true;
                return true;
            }
        }
        let bit = match vk {
            VK_LWIN => 1,
            VK_RWIN => 2,
            _ => {
                if self.win != 0 && down {
                    self.conflict = true;
                }
                return false;
            }
        };
        if down {
            if self.win == 0 {
                self.conflict = false;
            }
            self.win |= bit;
            self.conflict |= self.win == 3;
        } else {
            self.win &= !bit;
        }
        false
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
        if msg != WM_LBUTTONDOWN
            || self.win == 0
            || self.conflict
            || !pressed(if self.win == 1 { VK_LWIN } else { VK_RWIN })
            || [
                VK_CONTROL,
                VK_SHIFT,
                VK_MENU,
                VK_RBUTTON,
                VK_MBUTTON,
                VK_XBUTTON1,
                VK_XBUTTON2,
            ]
            .into_iter()
            .any(pressed)
        {
            return false;
        }
        self.swallowing = true;
        // Even if UIPI rejects the mask, keep both halves of the click
        // away from the underlying window. Never suppress physical Win-up.
        let started = if mask() {
            input.begin(p)
        } else {
            input.change(IDLE, MASK_FAILED)
        };
        if started && !wake() {
            input.change(HELD, IDLE);
            input.change(MASK_FAILED, IDLE);
        }
        true
    }
}
thread_local! {
    static KEYS: Cell<Keys> = Cell::new(Keys::default());
    static WINDOW: Cell<HWND> = Cell::new(HWND::default());
}
fn wake() -> bool {
    unsafe { PostMessageW(Some(WINDOW.get()), WAKE, WPARAM(0), LPARAM(0)).is_ok() }
}
unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let event = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if !event.flags.contains(LLKHF_INJECTED) {
                let down = !event.flags.contains(LLKHF_UP);
                let vk = VIRTUAL_KEY(event.vkCode as u16);
                let mut keys = KEYS.get();
                let was_cancelled = keys.cancelled_escape;
                let swallow = keys.key(&INPUT, vk, down);
                KEYS.set(keys);
                if swallow {
                    if !was_cancelled {
                        wake();
                    }
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

// An unassigned VK marks Win as used for the shell. Never swallow or
// synthesize Win itself: the real up must balance the original down.
fn mask_start() -> bool {
    let events = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT_EVENT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xe8),
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    let size = size_of::<INPUT_EVENT>() as i32;
    unsafe {
        match SendInput(&events, size) {
            2 => true,
            1 => SendInput(&events[1..], size) == 1,
            _ => false,
        }
    }
}
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT as INPUT_EVENT;

fn pressed(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}
fn mouse_event(msg: u32, p: POINT) -> bool {
    let mut keys = KEYS.get();
    let swallow = keys.mouse(&INPUT, msg, p, pressed, mask_start, wake);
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
                            DispatchMessageW(&msg);
                        }
                    }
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
