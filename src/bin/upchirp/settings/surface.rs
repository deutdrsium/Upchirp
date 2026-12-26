use super::*;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

pub(super) struct Surface {
    pub painter: Painter,
    rt: ID2D1DCRenderTarget,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pub size: SIZE,
    #[cfg(test)]
    pub bits: *mut std::ffi::c_void,
}

impl Surface {
    pub fn new(size: SIZE, menu: bool) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: if menu {
                        D2D1_ALPHA_MODE_PREMULTIPLIED
                    } else {
                        D2D1_ALPHA_MODE_IGNORE
                    },
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let painter = Painter::new(&rt)?;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size.cx,
                    biHeight: -size.cy,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            let surface = Self {
                painter,
                rt,
                dc,
                bitmap,
                old,
                size,
                #[cfg(test)]
                bits,
            };
            if old.is_invalid() {
                return Err(E_FAIL.into());
            }
            surface.rt.BindDC(
                dc,
                &RECT {
                    right: size.cx,
                    bottom: size.cy,
                    ..Default::default()
                },
            )?;
            Ok(surface)
        }
    }
    pub fn draw(&self, s: &State, layout: &Layout) -> Result<()> {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(None);
            let result = self.painter.draw(s, layout);
            self.rt.EndDraw(None, None)?;
            result
        }
    }
    pub fn present(&self, hwnd: HWND, menu: bool) -> Result<()> {
        unsafe {
            if menu {
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    BlendFlags: 0,
                };
                UpdateLayeredWindow(
                    hwnd,
                    None,
                    None,
                    Some(&self.size),
                    Some(self.dc),
                    Some(&POINT::default()),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            } else {
                let dst = GetDC(Some(hwnd));
                if dst.is_invalid() {
                    return Err(E_FAIL.into());
                }
                let result = BitBlt(
                    dst,
                    0,
                    0,
                    self.size.cx,
                    self.size.cy,
                    Some(self.dc),
                    0,
                    0,
                    SRCCOPY,
                );
                ReleaseDC(Some(hwnd), dst);
                result
            }
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.dc, self.old);
            }
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
