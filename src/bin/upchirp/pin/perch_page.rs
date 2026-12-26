use super::*;
use windows::Win32::Graphics::DirectWrite::*;

const HEIGHT: f32 = 24.;
const PAD: f32 = 11.;
const GAP: f32 = 10.;
const BLUR: f32 = 8.;
const EDGE: f32 = BLUR * 1.5;
const OFFSET: f32 = 2.;

pub(super) struct Indicator {
    pages: (usize, usize),
    pub(super) bitmap: ID2D1Bitmap,
    pub(super) bounds: D2D_RECT_F,
}

impl Rack {
    pub(in super::super) fn indicator_bounds(&self) -> Option<D2D_RECT_F> {
        self.indicator.as_ref().map(|i| i.bounds)
    }

    pub(super) fn prepare_indicator(&mut self) -> Result<()> {
        let Some(page) = self.page.filter(|p| p.total > 1) else {
            self.indicator = None;
            return Ok(());
        };
        let pages = (page.current, page.total);
        let width = unsafe { self.target.GetSize().width };
        if self.indicator.as_ref().is_none_or(|i| i.pages != pages) {
            self.indicator = Some(Indicator {
                pages,
                bitmap: self.render_indicator(page, width)?,
                bounds: D2D_RECT_F::default(),
            });
        }
        let indicator = self.indicator.as_mut().unwrap();
        let size = unsafe { indicator.bitmap.GetSize() };
        let left = (width - size.width) / 2.;
        let top = page.rest_y + self.theme.top + self.theme.height + 14. - EDGE + OFFSET;
        indicator.bounds = D2D_RECT_F {
            left,
            top,
            right: left + size.width,
            bottom: top + size.height,
        };
        Ok(())
    }

    fn render_indicator(&self, page: Page, client: f32) -> Result<ID2D1Bitmap> {
        let (t, brush) = (&self.target, &self.brush);
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let layout = |text: &str, family, weight| -> Result<_> {
                let format = factory.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.5,
                    w!("zh-CN"),
                )?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let text: Vec<_> = text.encode_utf16().collect();
                let run = factory.CreateTextLayout(&text, &format, client, HEIGHT)?;
                if weight == DWRITE_FONT_WEIGHT_SEMI_BOLD {
                    let features = factory.CreateTypography()?;
                    features.AddFontFeature(DWRITE_FONT_FEATURE {
                        nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                        parameter: 1,
                    })?;
                    run.SetTypography(
                        &features,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: text.len() as u32,
                        },
                    )?;
                }
                let mut metrics = DWRITE_TEXT_METRICS::default();
                run.GetMetrics(&mut metrics)?;
                Ok((run, metrics.width))
            };
            let (number, n) = layout(
                &format!("{} / {}", page.current, page.total),
                w!("Segoe UI"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
            )?;
            let (hint, h) = layout("滚轮翻页", w!("DengXian"), DWRITE_FONT_WEIGHT_NORMAL)?;
            let full = 2. * PAD + n + GAP + h;
            let show_hint = client >= full + 2. * EDGE;
            let width = if show_hint { full } else { 2. * PAD + n };
            let mut dpi = 0.;
            let mut dy = 0.;
            t.GetDpi(&mut dpi, &mut dy);
            let shadow = shadow(t, width, HEIGHT, BLUR, self.theme.shadow, dpi)?;
            let size = shadow.GetSize();
            let cache = t.CreateCompatibleRenderTarget(
                Some(&size),
                None,
                Some(&FORMAT),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            cache.BeginDraw();
            cache.Clear(None);
            cache.DrawBitmap(
                &shadow,
                None,
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            let top = EDGE - OFFSET;
            let fill = |inset: f32, rgb| {
                brush.SetColor(&color(rgb));
                cache.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: EDGE + inset,
                            top: top + inset,
                            right: EDGE + width - inset,
                            bottom: top + HEIGHT - inset,
                        },
                        radiusX: 8. - inset,
                        radiusY: 8. - inset,
                    },
                    brush,
                );
            };
            if let Some(outline) = self.theme.outline {
                fill(0., outline);
                fill(1., self.theme.panel);
            } else {
                fill(0., self.theme.panel);
            }
            cache.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            brush.SetColor(&color(self.theme.ink));
            cache.DrawTextLayout(
                point!(EDGE + PAD, top),
                &number,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if show_hint {
                brush.SetColor(&color(self.theme.sub));
                cache.DrawTextLayout(
                    point!(EDGE + PAD + n + GAP, top),
                    &hint,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            cache.EndDraw(None, None)?;
            cache.GetBitmap()
        }
    }
}
