use super::*;
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
    },
    core::w,
};
use windows_numerics::Vector2;

pub(super) fn flatten<'a>(
    doc: &Document,
    marks: impl Iterator<Item = &'a Mark> + Clone,
) -> Result<Vec<u8>> {
    let w = (doc.bounds.right - doc.bounds.left) as usize;
    let h = (doc.bounds.bottom - doc.bounds.top) as usize;
    let mut pixels = doc.source.clone();
    for x in pixels.iter_mut().skip(3).step_by(4) {
        *x = 255;
    }
    let clip = |r: RECT| {
        (
            r.left.clamp(0, w as i32) as usize..r.right.clamp(0, w as i32) as usize,
            r.top.clamp(0, h as i32) as usize..r.bottom.clamp(0, h as i32) as usize,
        )
    };
    // Seal before sampling so a mosaic cannot leak covered pixels into adjacent blocks.
    let seal = |data: &mut [u8]| {
        for m in marks.clone() {
            if let Mark::Redact(r, Rgb(red, g, b)) = m {
                let (xs, ys) = clip(*r);
                for y in ys {
                    for x in xs.clone() {
                        let i = 4 * (y * w + x);
                        data[i..i + 4].copy_from_slice(&[*b, *g, *red, 255]);
                    }
                }
            }
        }
    };
    seal(&mut pixels);
    let mut vectors = false;
    for mark in marks.clone() {
        match mark {
            Mark::Redact(..) => (),
            Mark::Mosaic(r, block) => {
                let n = *block as usize;
                let (xs, ys) = clip(*r);
                for y in ys.clone().step_by(n) {
                    for x in xs.clone().step_by(n) {
                        let right = xs.end.min(x + n);
                        let bottom = ys.end.min(y + n);
                        let count = ((bottom - y) * (right - x)) as u64;
                        let mut sum = [0u64; 3];
                        for row in y..bottom {
                            for p in
                                pixels[4 * (row * w + x)..4 * (row * w + right)].chunks_exact(4)
                            {
                                for c in 0..3 {
                                    sum[c] += p[c] as u64;
                                }
                            }
                        }
                        let avg = sum.map(|v| (v / count) as u8);
                        for row in y..bottom {
                            for p in
                                pixels[4 * (row * w + x)..4 * (row * w + right)].chunks_exact_mut(4)
                            {
                                p[..3].copy_from_slice(&avg);
                            }
                        }
                    }
                }
            }
            _ => vectors = true,
        }
    }
    if vectors {
        draw(&mut pixels, w as u32, h as u32, marks.clone())?;
    }
    seal(&mut pixels);
    Ok(pixels)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn draw<'a>(
    pixels: &mut [u8],
    w: u32,
    h: u32,
    marks: impl Iterator<Item = &'a Mark>,
) -> Result<()> {
    // All COM objects are local and released before balancing our own initialization.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _apartment = if hr == RPC_E_CHANGED_MODE {
            None
        } else {
            hr.ok()?;
            Some(Apartment)
        };
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap =
            wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, pixels)?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = factory.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        rt.BeginDraw();
        for mark in marks {
            let color = match mark {
                Mark::Redact(..) | Mark::Mosaic(..) => continue,
                Mark::Text { color, .. } => *color,
                Mark::Line(_, _, s)
                | Mark::Arrow(_, _, s)
                | Mark::Ellipse(_, s)
                | Mark::Rectangle(_, s)
                | Mark::Pen(_, s)
                | Mark::Highlight(_, s) => s.color,
            };
            brush.SetColor(&D2D1_COLOR_F {
                r: color.0 as f32 / 255.,
                g: color.1 as f32 / 255.,
                b: color.2 as f32 / 255.,
                a: 1.,
            });
            paint(&rt, &brush, mark)?;
        }
        rt.EndDraw(None, None)?;
        drop(rt);
        bitmap.CopyPixels(std::ptr::null(), w * 4, pixels)
    }
}

fn point(p: POINT) -> Vector2 {
    Vector2 {
        X: p.x as f32 + 0.5,
        Y: p.y as f32 + 0.5,
    }
}
fn rect(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

fn paint(rt: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, mark: &Mark) -> Result<()> {
    use Mark::*;
    unsafe {
        let dot = |point, width: f32| {
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point,
                    radiusX: width / 2.,
                    radiusY: width / 2.,
                },
                brush,
            )
        };
        match mark {
            Rectangle(r, s) | Ellipse(r, s) => {
                let mut b = rect(*r);
                let rx = (b.right - b.left) / 2.;
                let ry = (b.bottom - b.top) / 2.;
                let width = s.width.min(rx.min(ry));
                let inset = width / 2.;
                if matches!(mark, Rectangle(..)) {
                    b.left += inset;
                    b.top += inset;
                    b.right -= inset;
                    b.bottom -= inset;
                    rt.DrawRectangle(&b, brush, width, None);
                } else {
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: b.left + rx,
                                Y: b.top + ry,
                            },
                            radiusX: rx - inset,
                            radiusY: ry - inset,
                        },
                        brush,
                        width,
                        None,
                    );
                }
            }
            Line(a, b, s) | Arrow(a, b, s) => {
                let (a, b) = (point(*a), point(*b));
                rt.DrawLine(a, b, brush, s.width, None);
                let dx = b.X - a.X;
                let dy = b.Y - a.Y;
                let length = dx.hypot(dy);
                if length == 0. {
                    dot(a, s.width);
                } else if matches!(mark, Arrow(..)) {
                    let scale = (s.width * 4.).max(8.).min(length * 0.7) / length;
                    for side in [-0.55, 0.55] {
                        rt.DrawLine(
                            b,
                            Vector2 {
                                X: b.X - scale * (dx + side * dy),
                                Y: b.Y - scale * (dy - side * dx),
                            },
                            brush,
                            s.width,
                            None,
                        );
                    }
                }
            }
            Pen(samples, s) => {
                let mut last = None;
                for v in samples {
                    let p = point(v.at);
                    let width = s.width * v.pressure.unwrap_or(1.).max(0.05);
                    if let Some((prev, old)) = last {
                        rt.DrawLine(prev, p, brush, (old + width) / 2., None);
                    }
                    dot(p, width);
                    last = Some((p, width));
                }
            }
            Highlight(path, s) => {
                // Apply opacity once, even where the same stroke doubles back.
                let layer = rt.CreateLayer(None)?;
                let size = rt.GetSize();
                rt.PushLayer(
                    &D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F {
                            left: 0.,
                            top: 0.,
                            right: size.width,
                            bottom: size.height,
                        },
                        opacity: 0.4,
                        ..Default::default()
                    },
                    &layer,
                );
                let mut last = None;
                for &p in path {
                    let p = point(p);
                    if let Some(prev) = last {
                        rt.DrawLine(prev, p, brush, s.width, None);
                    }
                    dot(p, s.width);
                    last = Some(p);
                }
                rt.PopLayer();
            }
            Text {
                bounds, text, size, ..
            } => {
                let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let format = dw.CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    *size,
                    w!("zh-CN"),
                )?;
                rt.DrawText(
                    &text.encode_utf16().collect::<Vec<_>>(),
                    &format,
                    &rect(*bounds),
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            Redact(..) | Mosaic(..) => (),
        }
    }
    Ok(())
}
