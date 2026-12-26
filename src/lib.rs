use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        System::{
            Performance::*,
            WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop},
        },
        UI::HiDpi::*,
    },
    core::{Error, Interface, Result, factory},
};

mod gpu;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub handle: HMONITOR,
    pub bounds: RECT,
}

// Call before creating windows, or use a per-monitor-v2 manifest.
pub fn monitors() -> Result<Vec<Monitor>> {
    unsafe extern "system" fn add(
        handle: HMONITOR,
        _: HDC,
        r: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            (*(data.0 as *mut Vec<Monitor>)).push(Monitor { handle, bounds: *r });
        }
        true.into()
    }
    unsafe {
        if !AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .as_bool()
        {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        }
        let mut list = Vec::new();
        EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize)).ok()?;
        Ok(list)
    }
}

fn size(r: RECT) -> Result<(u32, u32)> {
    let w = r
        .right
        .checked_sub(r.left)
        .filter(|&x| x > 0)
        .ok_or(E_INVALIDARG)?;
    let h = r
        .bottom
        .checked_sub(r.top)
        .filter(|&x| x > 0)
        .ok_or(E_INVALIDARG)?;
    if w > 16384 || h > 16384 {
        return Err(E_INVALIDARG.into());
    }
    Ok((w as u32, h as u32))
}

// Both rectangles use physical virtual-desktop pixels, right/bottom exclusive.
fn crop(bounds: RECT, r: RECT) -> Result<D3D11_BOX> {
    size(bounds)?;
    let clipped = RECT {
        left: r.left.max(bounds.left),
        top: r.top.max(bounds.top),
        right: r.right.min(bounds.right),
        bottom: r.bottom.min(bounds.bottom),
    };
    size(clipped)?;
    Ok(D3D11_BOX {
        left: (clipped.left - bounds.left) as u32,
        top: (clipped.top - bounds.top) as u32,
        right: (clipped.right - bounds.left) as u32,
        bottom: (clipped.bottom - bounds.top) as u32,
        front: 0,
        back: 1,
    })
}

fn pixel_buffer(width: u32, height: u32) -> Result<Vec<u8>> {
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(E_OUTOFMEMORY)?;
    let mut out = Vec::new();
    out.try_reserve_exact(bytes)
        .map_err(|_| Error::from(E_OUTOFMEMORY))?;
    Ok(out)
}

unsafe fn rows(p: *const u8, pitch: usize, width: u32, height: u32) -> Result<Vec<u8>> {
    let bytes = width as usize * 4;
    let mut out = pixel_buffer(width, height)?;
    for y in 0..height as usize {
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(p.add(y * pitch), bytes) });
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug)]
pub enum Method {
    Gdi,
    Duplication,
    Wgc,
}

pub struct Capture {
    monitor: Monitor,
    source: Source,
}
enum Source {
    Gdi,
    Dup(IDXGIOutputDuplication, ID3D11DeviceContext),
    Wgc(
        GraphicsCaptureSession,
        Direct3D11CaptureFramePool,
        ID3D11DeviceContext,
    ),
}
impl Drop for Source {
    fn drop(&mut self) {
        if let Self::Wgc(session, pool, _) = self {
            let _ = session.Close();
            let _ = pool.Close();
        }
    }
}

enum Image {
    Dib(HBITMAP, *const u8),
    Gpu(ID3D11Texture2D, ID3D11DeviceContext, DXGI_MODE_ROTATION),
}
impl Drop for Image {
    fn drop(&mut self) {
        if let Self::Dib(bitmap, _) = self {
            unsafe {
                let _ = DeleteObject((*bitmap).into());
            }
        }
    }
}

pub struct Frame {
    bounds: RECT,
    image: Image,
    pub submitted: Duration,
    pub ready: Duration,
}
impl Frame {
    pub fn bounds(&self) -> RECT {
        self.bounds
    }
    pub fn texture(&self) -> Option<(&ID3D11Texture2D, DXGI_MODE_ROTATION)> {
        match &self.image {
            Image::Gpu(t, _, rotation) => Some((t, *rotation)),
            _ => None,
        }
    }
    // Packed top-down BGRX bytes of the intersection. Ignore the fourth byte.
    pub fn read_region(&self, r: RECT) -> Result<Vec<u8>> {
        let b = crop(self.bounds, r)?;
        let (w, h) = (b.right - b.left, b.bottom - b.top);
        unsafe {
            match &self.image {
                Image::Dib(_, p) => {
                    let pitch = size(self.bounds)?.0 as usize * 4;
                    rows(
                        p.add(b.top as usize * pitch + b.left as usize * 4),
                        pitch,
                        w,
                        h,
                    )
                }
                Image::Gpu(texture, ctx, rotation) => {
                    let (width, height) = size(self.bounds)?;
                    let b = raw_box(b, width, height, *rotation);
                    let staging =
                        allocate(&ctx.GetDevice()?, b.right - b.left, b.bottom - b.top, true)?;
                    ctx.CopySubresourceRegion(&staging, 0, 0, 0, 0, texture, 0, Some(&b));
                    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                    ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                    let data =
                        oriented_rows(map.pData.cast(), map.RowPitch as usize, w, h, *rotation);
                    ctx.Unmap(&staging, 0);
                    data
                }
            }
        }
    }
}

fn raw_box(b: D3D11_BOX, w: u32, h: u32, r: DXGI_MODE_ROTATION) -> D3D11_BOX {
    let (left, top, right, bottom) = match r {
        DXGI_MODE_ROTATION_ROTATE90 => (b.top, w - b.right, b.bottom, w - b.left),
        DXGI_MODE_ROTATION_ROTATE180 => (w - b.right, h - b.bottom, w - b.left, h - b.top),
        DXGI_MODE_ROTATION_ROTATE270 => (h - b.bottom, b.left, h - b.top, b.right),
        _ => return b,
    };
    D3D11_BOX {
        left,
        top,
        right,
        bottom,
        ..b
    }
}

unsafe fn oriented_rows(
    p: *const u8,
    pitch: usize,
    w: u32,
    h: u32,
    r: DXGI_MODE_ROTATION,
) -> Result<Vec<u8>> {
    if r == DXGI_MODE_ROTATION_IDENTITY {
        return unsafe { rows(p, pitch, w, h) };
    }
    let mut data = pixel_buffer(w, h)?;
    for y in 0..h {
        for x in 0..w {
            let (i, j) = match r {
                DXGI_MODE_ROTATION_ROTATE90 => (y, w - 1 - x),
                DXGI_MODE_ROTATION_ROTATE180 => (w - 1 - x, h - 1 - y),
                DXGI_MODE_ROTATION_ROTATE270 => (h - 1 - y, x),
                _ => unreachable!(),
            };
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(p.add(j as usize * pitch + i as usize * 4), 4)
            });
        }
    }
    Ok(data)
}

fn allocate(device: &ID3D11Device, w: u32, h: u32, stage: bool) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if stage {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if stage {
            0
        } else {
            D3D11_BIND_SHADER_RESOURCE.0 as u32
        },
        CPUAccessFlags: if stage {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        MiscFlags: 0,
    };
    let mut t = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut t))?;
    }
    t.ok_or(E_FAIL.into())
}

fn gdi(bounds: RECT, start: Instant) -> Result<Frame> {
    let (w, h) = size(bounds)?;
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err(Error::from_thread());
        }
        let mem = CreateCompatibleDC(Some(screen));
        let result = (|| {
            if mem.is_invalid() {
                return Err(Error::from_thread());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let image = Image::Dib(bitmap, bits.cast());
            let old = SelectObject(mem, bitmap.into());
            if old.is_invalid() {
                return Err(Error::from_thread());
            }
            let copy = BitBlt(
                mem,
                0,
                0,
                w as i32,
                h as i32,
                Some(screen),
                bounds.left,
                bounds.top,
                SRCCOPY | CAPTUREBLT,
            );
            let submitted = start.elapsed();
            let flush = GdiFlush().ok();
            SelectObject(mem, old);
            copy?;
            flush?;
            Ok(Frame {
                bounds,
                image,
                submitted,
                ready: start.elapsed(),
            })
        })();
        if !mem.is_invalid() {
            let _ = DeleteDC(mem);
        }
        ReleaseDC(None, screen);
        result
    }
}
