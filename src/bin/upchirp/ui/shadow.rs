use super::*;

pub(super) struct Slice {
    bitmap: ID2D1Bitmap,
    edge: f32,
    radius: f32,
}
impl Slice {
    // Bake the CSS shadow stack into premultiplied BGRA. Only the straight
    // stretches between corners change length when the selection moves.
    pub fn new(
        target: &ID2D1RenderTarget,
        k: f32,
        radius: f32,
        extent: f32,
        rgb: u32,
        alpha: impl Fn(f32) -> f32,
    ) -> Result<Self> {
        let edge = (extent * k).ceil();
        let radius = (radius * k).ceil();
        let center = (edge + radius) as i32;
        let size = (2 * center + 1) as u32;
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        for y in -center..=center {
            for x in -center..=center {
                let distance = (((x.abs() as f32 - 0.5).max(0.))
                    .hypot((y.abs() as f32 - 0.5).max(0.))
                    - radius)
                    / k;
                let a = alpha(distance);
                for shift in [0, 8, 16] {
                    pixels.push((((rgb >> shift) & 255) as f32 * a).round() as u8)
                }
                pixels.push((255. * a).round() as u8);
            }
        }
        let bitmap = unsafe {
            target.CreateBitmap(
                D2D_SIZE_U {
                    width: size,
                    height: size,
                },
                Some(pixels.as_ptr().cast()),
                size * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )?
        };
        Ok(Self {
            bitmap,
            edge,
            radius,
        })
    }
    pub fn draw(&self, t: &ID2D1RenderTarget, r: Rect, opacity: f32) {
        if opacity <= 0. {
            return;
        }
        let axis = |a: f32, b: f32| {
            let d = self.radius.min((b - a) * 0.5);
            [a - self.edge, a + d, b - d, b + self.edge]
        };
        let xs = axis(r.left, r.right);
        let ys = axis(r.top, r.bottom);
        let h = self.edge + self.radius;
        let src = [0., h, h + 1., 2. * h + 1.];
        for j in 0..3 {
            for i in 0..3 {
                if (i == 1 && j == 1) || xs[i] >= xs[i + 1] || ys[j] >= ys[j + 1] {
                    continue;
                }
                let area = |x: [f32; 4], y: [f32; 4]| Rect {
                    left: x[i],
                    top: y[j],
                    right: x[i + 1],
                    bottom: y[j + 1],
                };
                unsafe {
                    t.DrawBitmap(
                        &self.bitmap,
                        Some(&area(xs, ys)),
                        opacity,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        Some(&area(src, src)),
                    );
                }
            }
        }
    }
}
pub(super) struct Shadows {
    pub rest: Slice,
    pub peak: Slice,
    pub panel: Slice,
}
impl Shadows {
    pub fn new(target: &ID2D1RenderTarget, t: &Design, k: f32) -> Result<Self> {
        // Logistic approximation to the Gaussian half-plane coverage, sigma = blur/2.
        let blur = |d: f32, width: f32| 1. / (1. + (3.4 * d / width).exp());
        let glow = |[rim, near, far, a, b, c, spread, wide]: [f32; 8]| {
            Slice::new(target, k, t.radius, far * 2., t.glow, |d| {
                if d < 0. {
                    return 0.;
                }
                1. - (1. - a * (0.5 + (rim - d) * k).clamp(0., 1.))
                    * (1. - b * blur(d - spread, near))
                    * (1. - c * blur(d - wide, far))
            })
        };
        Ok(Self {
            rest: glow(t.rest)?,
            peak: glow(t.peak)?,
            panel: Slice::new(
                target,
                k,
                t.small_radius,
                t.shadow_blur * 2.,
                t.shadow >> 8,
                |d| blur(d, t.shadow_blur) * (t.shadow & 255) as f32 / 255.,
            )?,
        })
    }
}
