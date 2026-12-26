use super::*;

// CSS box-shadow uses sigma = blur / 2. Each blurred edge is the
// difference of two Gaussian cumulative sums, shared across all cards.
pub(super) fn shadow(
    t: &ID2D1RenderTarget,
    width: f32,
    height: f32,
    blur: f32,
    rgba: u32,
    dpi: f32,
) -> Result<ID2D1Bitmap> {
    let sigma = blur * dpi / 192.;
    let pad = (3. * sigma).round() as usize;
    let mut sum = vec![0.];
    for i in 0..=pad * 2 {
        let x = (i as f32 - pad as f32) / sigma;
        sum.push(sum[i] + (-0.5 * x * x).exp());
    }
    let edge = |length: f32| {
        let n = (length * dpi / 96.).round() as usize;
        (0..n + 2 * pad)
            .map(|i| {
                (sum[(i + 1).min(2 * pad + 1)] - sum[(i + 1).saturating_sub(n)]) / sum[2 * pad + 1]
            })
            .collect::<Vec<_>>()
    };
    let (xs, ys) = (edge(width), edge(height));
    let [r, g, b, a] = rgba.to_be_bytes();
    let mut pixels = Vec::with_capacity(xs.len() * ys.len() * 4);
    for y in &ys {
        for x in &xs {
            let alpha = x * y * a as f32 / 255.;
            pixels.extend([b, g, r, 255].map(|v| (v as f32 * alpha).round() as u8));
        }
    }
    unsafe {
        t.CreateBitmap(
            D2D_SIZE_U {
                width: xs.len() as u32,
                height: ys.len() as u32,
            },
            Some(pixels.as_ptr().cast()),
            xs.len() as u32 * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: FORMAT,
                dpiX: dpi,
                dpiY: dpi,
            },
        )
    }
}

// Fuse repeated 2x2 box reductions into one pass, rounding only once.
// Keep the crop centered when an edge has an incomplete block.
fn reduce(pixels: &[u8], w: usize, height: usize, block: usize) -> Vec<u8> {
    let stride = w * 4;
    let left = (w % block / 2) * 4;
    let top = height % block / 2;
    let count = (block * block) as u32;
    let mut out = Vec::with_capacity((w / block) * (height / block) * 4);
    for rows in pixels[top * stride..].chunks_exact(block * stride) {
        for x in 0..w / block {
            let start = left + x * block * 4;
            let mut sum = [count / 2; 3];
            for row in rows.chunks_exact(stride) {
                for pixel in row[start..start + block * 4].as_chunks::<4>().0 {
                    for c in 0..3 {
                        sum[c] += pixel[c] as u32;
                    }
                }
            }
            out.extend(sum.map(|v| (v / count) as u8));
            out.push(255);
        }
    }
    out
}

pub(super) fn card(
    t: &ID2D1RenderTarget,
    h: &Theme,
    shadow: &ID2D1Bitmap,
    brush: &ID2D1SolidColorBrush,
    image: &Image,
) -> Result<ID2D1Bitmap> {
    let (w, height) = dimensions(image.bounds)?;
    if image.pixels.len() != w * height * 4 {
        return Err(E_INVALIDARG.into());
    }
    let pad = h.blur * 1.5;
    let size = D2D_SIZE_F {
        width: h.width + 2. * pad,
        height: h.height + 2. * pad,
    };
    let top = pad - h.offset;
    let frame = D2D_RECT_F {
        left: pad,
        top,
        right: pad + h.width,
        bottom: top + h.height,
    };
    let dst = D2D_RECT_F {
        left: frame.left + h.border,
        top: frame.top + h.border,
        right: frame.right - h.border,
        bottom: frame.bottom - h.border,
    };
    let (dw, dh) = (dst.right - dst.left, dst.bottom - dst.top);
    let (mut dpi_x, mut dpi_y) = (0., 0.);
    unsafe { t.GetDpi(&mut dpi_x, &mut dpi_y) };
    let ratio = (w as f32 / dw / dpi_x).min(height as f32 / dh / dpi_y) * 96.;
    let mut block = 1;
    while ratio >= block as f32 * std::f32::consts::SQRT_2 {
        block *= 2;
    }
    let reduced = (block > 1).then(|| reduce(&image.pixels, w, height, block));
    let pixels = reduced.as_deref().unwrap_or(&image.pixels);
    let (w, height) = (w / block, height / block);
    let scale = (w as f32 / dw).min(height as f32 / dh);
    let left = (w as f32 - dw * scale) / 2.;
    let top = (height as f32 - dh * scale) / 2.;
    let src = D2D_RECT_F {
        left,
        top,
        right: w as f32 - left,
        bottom: height as f32 - top,
    };
    unsafe {
        let original = t.CreateBitmap(
            D2D_SIZE_U {
                width: w as u32,
                height: height as u32,
            },
            Some(pixels.as_ptr().cast()),
            w as u32 * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    ..FORMAT
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?;
        let cache = t.CreateCompatibleRenderTarget(
            Some(&size),
            None,
            Some(&FORMAT),
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        cache.BeginDraw();
        cache.Clear(None);
        cache.DrawBitmap(
            shadow,
            Some(&D2D_RECT_F {
                right: size.width,
                bottom: size.height,
                ..Default::default()
            }),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        brush.SetColor(&color(h.frame));
        cache.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: frame,
                radiusX: h.radius,
                radiusY: h.radius,
            },
            brush,
        );
        cache.DrawBitmap(
            &original,
            Some(&dst),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            Some(&src),
        );
        cache.EndDraw(None, None)?;
        cache.GetBitmap()
    }
}
