use super::*;
use std::sync::mpsc::{SyncSender, sync_channel};
use windows::Win32::Graphics::Dxgi::*;

pub(super) const FRAME: u32 = WM_APP + 0x501;

fn output(monitor: HMONITOR) -> Result<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a)?;
            for i in 0.. {
                let out = match adapter.EnumOutputs(i) {
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    other => other?,
                };
                let desc = out.GetDesc()?;
                if desc.AttachedToDesktop.as_bool() && desc.Monitor == monitor {
                    return Ok(out);
                }
            }
        }
        unreachable!()
    }
}

// A single request is outstanding. Dropping the sender stops the worker after
// the current blank, without joining it on the window thread.
pub(super) fn start(hwnd: HWND, monitor: HMONITOR, generation: usize) -> Result<SyncSender<()>> {
    let (tx, rx) = sync_channel(1);
    let (hwnd, monitor) = (hwnd.0 as usize, monitor.0 as usize);
    std::thread::Builder::new()
        .spawn(move || {
            let mut display = output(HMONITOR(monitor as _)).ok();
            while rx.recv().is_ok() {
                let before = Instant::now();
                if let Some(out) = &display
                    && unsafe { out.WaitForVBlank() }.is_err()
                {
                    display = None;
                }
                // Remote and virtual outputs may have no waitable vblank.
                if display.is_none() || before.elapsed() < Duration::from_micros(500) {
                    std::thread::sleep(Duration::from_millis(if display.is_some() {
                        1
                    } else {
                        16
                    }));
                }
                if unsafe {
                    PostMessageW(Some(HWND(hwnd as _)), FRAME, WPARAM(generation), LPARAM(0))
                }
                .is_err()
                {
                    break;
                }
            }
        })
        .map_err(|_| Error::from(E_FAIL))?;
    Ok(tx)
}
