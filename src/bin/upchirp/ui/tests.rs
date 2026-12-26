use super::*;
fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
#[test]
fn missing_groups_shrink_and_recenter() {
    let m = area(0, 0, 1920, 1080);
    let r = area(400, 100, 1200, 500);
    let mut state = State {
        active: Some(Arrow),
        ..Default::default()
    };
    let all = state.layout(r, m, 96);
    assert_eq!(all.separators.len(), 4);
    state
        .available
        .retain(|a| !matches!(a, Undo | Ocr | Pin | Hang | Save));
    let reduced = state.layout(r, m, 96);
    assert_eq!(reduced.separators.len(), 3);
    assert_eq!(reduced.buttons.len(), 19);
    let bar = reduced.toolbar.unwrap();
    assert_eq!(bar.left + bar.right, 1600.);
    assert_eq!(bar.left - all.toolbar.unwrap().left, 79.5);
    state.available = vec![Cancel, Copy];
    state.disabled = vec![Cancel];
    let layout = state.layout(r, m, 96);
    assert_eq!(layout.separators.len(), 1);
    assert!(layout.options.is_none());
    assert_eq!(layout.buttons.len(), 2);
    let b = layout.buttons[0].1;
    let p = POINT {
        x: b.left.ceil() as i32,
        y: b.top as i32,
    };
    assert_eq!(layout.hit_test(p), Some(Cancel));
    assert_eq!(state.hit_test(&layout, p), None);
    assert_eq!(
        state.hit_test(&layout, POINT { x: p.x + 30, ..p }),
        Some(Copy)
    );
    assert_eq!(
        layout.hit_test(POINT {
            y: b.bottom as i32,
            ..p
        }),
        None
    );
}
#[test]
fn pointer_sample_and_timing() {
    let mut state = State::default();
    let screen = Image {
        bounds: area(-2, 5, 0, 6),
        pixels: vec![0, 0, 0, 255, 0xab, 0x78, 0x34, 0],
    };
    state.sample_pointer(POINT { x: -1, y: 5 }, std::slice::from_ref(&screen));
    assert_eq!(state.rgb, Some(0x3478ab));
    state.sample_pointer(POINT { x: 0, y: 5 }, &[screen]);
    assert_eq!(state.rgb, None);
    assert_eq!(state.duration(), Duration::from_millis(620));
    state.style = Style::Plain;
    assert_eq!(state.duration(), Duration::from_millis(320));
    assert_eq!(state.palette()[0], 0xd9482b);
    assert_eq!(Hang.label(), "挂到绳上");
}
#[test]
fn edges_and_phase() {
    let m = area(-1280, -200, 0, 520);
    let mut state = State {
        active: Some(Arrow),
        style: Style::Plain,
        ..Default::default()
    };
    for dpi in [96, 144, 192, 240] {
        for x in [-1280, -100] {
            for y in [-200, 420] {
                let r = area(x, y, x + 100, y + 100);
                state.pointer = POINT { x, y };
                for phase in [
                    Phase::Dragging,
                    Phase::Settling(Duration::ZERO),
                    Phase::Settled,
                ] {
                    state.phase = phase;
                    let l = state.layout(r, m, dpi);
                    assert_eq!(l.magnifier.is_some(), phase == Phase::Dragging);
                    assert_eq!(l.toolbar.is_some(), phase == Phase::Settled);
                    for b in [l.chip, l.options, l.toolbar, l.magnifier]
                        .into_iter()
                        .flatten()
                    {
                        assert!(
                            b.left >= -1280. && b.right <= 0. && b.top >= -200. && b.bottom <= 520.,
                            "{b:?}"
                        );
                    }
                    for (a, b) in &l.buttons {
                        assert_eq!(
                            state.hit_test(
                                &l,
                                POINT {
                                    x: ((b.left + b.right) / 2.) as i32,
                                    y: ((b.top + b.bottom) / 2.) as i32
                                }
                            ),
                            Some(*a)
                        );
                    }
                }
            }
        }
    }
}

fn chirp(w: i32, h: i32, k: i32, dark: bool) -> Image {
    let (desk, paper, ink): (u32, u32, u32) = if dark {
        (0x20282d, 0x15191b, 0x8fbcd8)
    } else {
        (0xb9c6cb, 0xffffff, 0x28516e)
    };
    let mut pixels = vec![0; (w * h * 4) as usize];
    let mut put = |x: i32, y: i32, c: u32| {
        let i = ((y * w + x) * 4) as usize;
        pixels[i..i + 4].copy_from_slice(&(c | 0xff000000).to_le_bytes());
    };
    for y in 0..h {
        for x in 0..w {
            put(
                x,
                y,
                if x < 60 * k || x >= w - 60 * k || y < 28 * k || y >= h - 28 * k {
                    desk
                } else if y == 58 * k || (y == 231 * k && x >= 150 * k && x <= 590 * k) {
                    if dark { 0x2c3438 } else { 0xd9dee0 }
                } else {
                    paper
                },
            );
        }
    }
    let mut prev = 231 * k;
    for i in 0..440 * k {
        let x = i as f32 / k as f32;
        let u = (x - 220.) / 115.;
        let y = ((231. - 72. * (-u * u).exp() * (0.115 * x + 0.00042 * x * x).cos()) * k as f32)
            .round() as i32;
        for j in prev.min(y)..=prev.max(y) {
            for dx in 0..k * 2 {
                put(150 * k + i + dx, j, ink);
            }
        }
        prev = y;
    }
    Image {
        pixels,
        bounds: area(0, 0, w, h),
    }
}

#[test]
#[ignore = "Offscreen D3D11 render and timing fixture"]
fn renders() -> Result<()> {
    unsafe {
        let folder = std::path::Path::new("target/overlay");
        std::fs::create_dir_all(folder).unwrap();
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.unwrap();
        let context = context.unwrap();
        let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        for (w, h, k) in [(860, 500, 1), (1720, 1000, 2), (3840, 2160, 2)] {
            let dpi = (96 * k) as u32;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let texture = |desc: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
                let mut out = None;
                device.CreateTexture2D(desc, None, Some(&mut out))?;
                Ok(out.unwrap())
            };
            let surface = texture(&desc)?;
            let read = texture(&D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..desc
            })?;
            let format = D2D1_PIXEL_FORMAT {
                format: desc.Format,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            };
            let rt = f.CreateDxgiSurfaceRenderTarget(
                &surface.cast::<IDXGISurface>()?,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: format,
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            let painter = Painter::new(&rt)?;
            for theme in [Theme::Light, Theme::Dark] {
                let screen = chirp(w, h, k, theme == Theme::Dark);
                let bounds = screen.bounds;
                let all = local(bounds, bounds);
                let bitmap = rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: w as u32,
                        height: h as u32,
                    },
                    Some(screen.pixels.as_ptr().cast()),
                    w as u32 * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: format,
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )?;
                let images = [(bitmap, all)];
                for style in [Style::Glow, Style::Plain] {
                    for (name, x, y, right, bottom, phase) in [
                        ("settled", 138, 140, 594, 344, Phase::Settled),
                        ("dragging", 138, 140, 470, 231, Phase::Dragging),
                        (
                            "peak",
                            138,
                            140,
                            594,
                            344,
                            Phase::Settling(Duration::from_millis(186)),
                        ),
                        ("left", 0, 140, 456, 344, Phase::Settled),
                        ("top", 138, 0, 594, 204, Phase::Settled),
                        ("right", 404, 140, 860, 344, Phase::Settled),
                        ("bottom", 138, 296, 594, 500, Phase::Settled),
                    ] {
                        if style == Style::Plain && name == "peak" {
                            continue;
                        }
                        let bench = w == 3840;
                        if bench
                            && (theme == Theme::Dark
                                || !matches!(name, "settled" | "dragging" | "peak"))
                        {
                            continue;
                        }
                        let r = if bench {
                            area(500, 300, 3300, 1700)
                        } else {
                            area(x * k, y * k, right * k, bottom * k)
                        };
                        let mut state = State {
                            active: Some(Arrow),
                            style,
                            phase,
                            theme,
                            ..Default::default()
                        };
                        state.sample_pointer(
                            if phase == Phase::Dragging {
                                POINT {
                                    x: r.right,
                                    y: r.bottom,
                                }
                            } else {
                                POINT {
                                    x: r.left + 20,
                                    y: r.top + 20,
                                }
                            },
                            std::slice::from_ref(&screen),
                        );
                        let draw = || -> Result<()> {
                            let l = state.layout(r, bounds, dpi);
                            rt.BeginDraw();
                            rt.DrawBitmap(
                                &images[0].0,
                                Some(&all),
                                1.,
                                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                                None,
                            );
                            painter.dim(&state, all, Some(local(r, bounds)), dpi);
                            painter.foreground(&state, r, bounds, dpi, &l, &images)?;
                            rt.EndDraw(None, None)
                        };
                        let sync = || -> Result<D3D11_MAPPED_SUBRESOURCE> {
                            context.CopyResource(&read, &surface);
                            let mut map = Default::default();
                            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                            Ok(map)
                        };
                        draw()?;
                        let map = sync()?;
                        if bench {
                            context.Unmap(&read, 0);
                            let start = std::time::Instant::now();
                            for _ in 0..120 {
                                draw()?;
                            }
                            sync()?;
                            context.Unmap(&read, 0);
                            println!(
                                "3840x2160 {style:?} {name} {:.3} ms/frame",
                                start.elapsed().as_secs_f64() * 1000. / 120.
                            );
                            continue;
                        }
                        let mut rgb = Vec::new();
                        for y in 0..h as usize {
                            let row = std::slice::from_raw_parts(
                                map.pData.cast::<u8>().add(y * map.RowPitch as usize),
                                w as usize * 4,
                            );
                            for p in row.chunks_exact(4) {
                                rgb.extend([p[2], p[1], p[0]]);
                            }
                        }
                        context.Unmap(&read, 0);
                        let file = std::fs::File::create(
                            folder.join(format!("{dpi}-{style:?}-{theme:?}-{name}.png")),
                        )
                        .unwrap();
                        let mut png = png::Encoder::new(file, w as u32, h as u32);
                        png.set_color(png::ColorType::Rgb);
                        png.write_header().unwrap().write_image_data(&rgb).unwrap();
                    }
                }
            }
        }
        Ok(())
    }
}
