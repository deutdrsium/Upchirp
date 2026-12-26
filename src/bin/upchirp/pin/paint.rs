use super::*;

#[path = "perch.rs"]
mod perch;
use super::motion::{CardPose, Phase, RackFrame};
pub(super) use perch::Rack;

#[derive(Clone, Copy)]
struct Page {
    current: usize,
    total: usize,
    rest_y: f32,
}

pub(super) fn thumbnail(original: &Image) -> Image {
    let (w, h) = size(original.bounds);
    let ratio = (140.0 / w as f64).min(96.0 / h as f64).min(1.0);
    let (tw, th) = (
        ((w as f64 * ratio) as i32).max(1),
        ((h as f64 * ratio) as i32).max(1),
    );
    let mut pixels = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        for x in 0..tw {
            let i = ((y * h / th * w + x * w / tw) * 4) as usize;
            pixels.extend_from_slice(&original.pixels[i..i + 4]);
        }
    }
    Image {
        bounds: rect(0, 0, tw, th),
        pixels,
    }
}

pub(super) fn image(dc: HDC, src: &Image, dst: RECT) {
    let (w, h) = size(src.bounds);
    let (dw, dh) = size(dst);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        StretchDIBits(
            dc,
            dst.left,
            dst.top,
            dw,
            dh,
            0,
            0,
            w,
            h,
            Some(src.pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub(super) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bounds: (i32, i32),
    height: i32,
    dpi: u32,
    dark: bool,
    painter: Rack,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[test]
fn surface_releases_memory_dc_and_bitmap() -> Result<()> {
    for (dpi, dark) in [(96, false), (144, true), (192, false)] {
        let canvas = Surface::new((600, 320), dpi, dark)?;
        let dc = canvas.dc;
        let bitmap = canvas.bitmap;
        unsafe {
            assert_eq!(GetCurrentObject(dc, OBJ_BITMAP), bitmap.into());
            let info = || {
                let mut bm = BITMAP::default();
                GetObjectW(
                    bitmap.into(),
                    size_of::<BITMAP>() as i32,
                    Some((&raw mut bm).cast()),
                )
            };
            assert_ne!(info(), 0);
            drop(canvas);
            GdiFlush().ok()?;
            assert!(GetCurrentObject(dc, OBJ_BITMAP).is_invalid());
            assert_eq!(info(), 0);
        }
    }
    Ok(())
}

impl Surface {
    fn new(bounds: (i32, i32), dpi: u32, dark: bool) -> Result<Self> {
        let painter = Rack::new(dpi, dark)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bounds.0,
                biHeight: -bounds.1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let bitmap = CreateDIBSection(
                None,
                &info,
                DIB_RGB_COLORS,
                &mut std::ptr::null_mut(),
                None,
                0,
            )?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            if old.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                return Err(E_FAIL.into());
            }
            Ok(Self {
                dc,
                bitmap,
                old,
                bounds,
                height: 0,
                dpi,
                dark,
                painter,
            })
        }
    }

    pub fn present(
        cache: &mut Option<Self>,
        hwnd: HWND,
        bounds: RECT,
        board: &Board,
        motion: &Motion,
        dark: bool,
    ) -> Result<()> {
        let dpi = board.dpi.max(96);
        if cache
            .as_ref()
            .is_none_or(|s| (s.bounds, s.dpi, s.dark) != (size(bounds), dpi, dark))
        {
            *cache = Some(Self::new(size(bounds), dpi, dark)?);
        }
        let s = cache.as_mut().unwrap();
        let frame = &motion.frame;
        let max_y = frame
            .nodes
            .iter()
            .map(|p| p.1)
            .chain(frame.cards.iter().map(|c| c.y))
            .fold(34., f64::max);
        let needed = (((max_y + 170.) * board.scale()).ceil() as i32).min(s.bounds.1);
        s.height = if motion.active() {
            ((s.height.max(needed) + 15) / 16 * 16).min(s.bounds.1)
        } else {
            needed
        };
        let client = rect(0, 0, s.bounds.0, s.height);
        let source = |id| {
            board
                .items
                .iter()
                .find(|item| item.id == id)
                .map(|item| &item.original)
        };
        if let Err(e) = s.painter.draw(s.dc, client, frame, source) {
            if e.code() != D2DERR_RECREATE_TARGET {
                return Err(e);
            }
            s.painter = Rack::new(dpi, dark)?;
            s.painter.draw(s.dc, client, frame, source)?;
        }
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT {
                    x: bounds.left,
                    y: bounds.top,
                }),
                Some(&SIZE {
                    cx: client.right,
                    cy: client.bottom,
                }),
                Some(s.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                ULW_ALPHA,
            )
        }
    }
}
