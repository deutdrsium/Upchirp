#![allow(non_snake_case)]
use super::*;
use std::cell::RefCell;
use windows::Win32::System::Memory;

// GlobalFree succeeds on NULL, which windows 0.62 projects as an error.
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "GlobalFree"]
    fn raw_global_free(handle: HGLOBAL) -> HGLOBAL;
}

#[derive(Default)]
struct Clipboard {
    calls: Vec<&'static str>,
    fail: &'static str,
    busy: usize,
    owned: Vec<HGLOBAL>,
    freed: Vec<HGLOBAL>,
    accepted: Vec<HGLOBAL>,
}
thread_local! { static STATE: RefCell<Clipboard> = RefCell::default(); }

fn call(step: &'static str) -> Result<()> {
    STATE.with_borrow_mut(|s| {
        s.calls.push(step);
        if s.fail == step {
            Err(E_FAIL.into())
        } else {
            Ok(())
        }
    })
}

pub(super) unsafe fn RegisterClipboardFormatW(name: PCWSTR) -> u32 {
    let (step, id) = match unsafe { name.to_string().unwrap() }.as_str() {
        "CanUploadToCloudClipboard" => ("cloud", 0xc001),
        "CanIncludeInClipboardHistory" => ("history", 0xc002),
        _ => panic!(),
    };
    if call(step).is_ok() { id } else { 0 }
}

pub(super) unsafe fn GlobalAlloc(flags: GLOBAL_ALLOC_FLAGS, size: usize) -> Result<HGLOBAL> {
    assert!(flags.contains(GMEM_MOVEABLE));
    if size == 4 {
        assert!(flags.contains(GMEM_ZEROINIT));
        call(if STATE.with_borrow(|s| s.owned.is_empty()) {
            "flag1"
        } else {
            "flag2"
        })?;
    } else {
        call("dib")?;
    }
    let h = unsafe { Memory::GlobalAlloc(flags, size)? };
    STATE.with_borrow_mut(|s| s.owned.push(h));
    Ok(h)
}

pub(super) unsafe fn GlobalFree(handle: Option<HGLOBAL>) -> Result<()> {
    let h = handle.unwrap();
    STATE.with_borrow_mut(|s| {
        let i = s.owned.iter().position(|&item| item == h).unwrap();
        assert!(unsafe { raw_global_free(h) }.0.is_null());
        s.owned.remove(i);
        s.freed.push(h);
    });
    Ok(())
}

pub(super) fn assert_freed_once(handle: HGLOBAL) {
    STATE.with_borrow(|s| {
        assert!(s.owned.is_empty());
        assert_eq!(s.freed, [handle]);
    });
}

pub(super) fn OpenClipboard(_: Option<HWND>) -> Result<()> {
    call("open")?;
    STATE.with_borrow_mut(|s| {
        if s.busy > 0 {
            s.busy -= 1;
            return Err(E_ACCESSDENIED.into());
        }
        Ok(())
    })
}

pub(super) fn EmptyClipboard() -> Result<()> {
    call("empty")
}
pub(super) fn CloseClipboard() -> Result<()> {
    call("close")
}

pub(super) fn SetClipboardData(format: u32, data: Option<HANDLE>) -> Result<HANDLE> {
    let data = data.unwrap();
    let h = HGLOBAL(data.0);
    call(match format {
        0xc001 => "no-cloud",
        0xc002 => "no-history",
        8 => "image",
        _ => panic!(),
    })?;
    STATE.with_borrow_mut(|s| {
        assert_eq!(s.owned.remove(0), h);
        s.accepted.push(h);
    });
    Ok(data)
}

#[test]
fn protected_copy() {
    for (fail, busy, calls, count) in [
        ("cloud", 0, "cloud", 0),
        ("history", 0, "cloud history", 0),
        ("flag1", 0, "cloud history flag1", 0),
        ("flag2", 0, "cloud history flag1 flag2", 0),
        ("dib", 0, "cloud history flag1 flag2 dib", 0),
        ("open", 0, "cloud history flag1 flag2 dib open", 0),
        (
            "",
            4,
            "cloud history flag1 flag2 dib open open open open",
            0,
        ),
        ("cancel", 0, "cloud history flag1 flag2 dib open close", 0),
        (
            "empty",
            0,
            "cloud history flag1 flag2 dib open empty close",
            0,
        ),
        (
            "no-cloud",
            0,
            "cloud history flag1 flag2 dib open empty no-cloud close",
            0,
        ),
        (
            "no-history",
            0,
            "cloud history flag1 flag2 dib open empty no-cloud no-history close",
            1,
        ),
        (
            "image",
            0,
            "cloud history flag1 flag2 dib open empty no-cloud no-history image close",
            2,
        ),
        (
            "close",
            0,
            "cloud history flag1 flag2 dib open empty no-cloud no-history image close",
            3,
        ),
        (
            "",
            2,
            "cloud history flag1 flag2 dib open open open empty no-cloud no-history image close",
            3,
        ),
    ] {
        STATE.replace(Clipboard {
            fail,
            busy,
            ..Default::default()
        });
        CANCEL.set(fail == "cancel");
        let result = copy(HWND::default(), &tests::sample());
        CANCEL.set(false);
        let state = STATE.take();
        assert_eq!(state.calls.join(" "), calls);
        assert_eq!(result.is_ok(), fail.is_empty() && busy < 4);
        assert!(state.owned.is_empty());
        assert_eq!(state.accepted.len(), count);
        for (index, h) in state.accepted.into_iter().enumerate() {
            unsafe {
                let ptr = GlobalLock(h);
                assert!(!ptr.is_null());
                if index < 2 {
                    assert_eq!(ptr.cast::<u32>().read(), 0);
                } else {
                    let pixels = ptr.cast::<BITMAPINFOHEADER>().add(1).cast::<u8>();
                    assert_eq!(
                        std::slice::from_raw_parts(pixels, 8),
                        [4, 5, 6, 255, 1, 2, 3, 255]
                    );
                }
                let _ = GlobalUnlock(h);
                assert!(raw_global_free(h).0.is_null());
            }
        }
    }
}
