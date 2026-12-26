use super::*;
use super::{Action::*, Feature::*, Painter, State};

fn target() -> Result<ID2D1DCRenderTarget> {
    unsafe {
        let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        f.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        })
    }
}
fn sample() -> State {
    State {
        shortcuts: ["F1", "F2", "F3", "F4", ""].map(|active| Shortcut {
            active: active.into(),
            registration: Registration::Active,
        }),
        modules: [Module::On, Module::On, Module::On, Module::On, Module::Off],
        path: r"D:\Pictures\Screenshots".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    }
}
#[test]
fn hit_and_focus() -> Result<()> {
    let painter = Painter::new(&target()?.into())?;
    for dpi in [96, 144, 192] {
        let mut s = sample();
        s.dpi = dpi;
        s.modules[Ocr as usize] = Module::NotInstalled;
        for page in [
            Page::Features,
            Page::Appearance,
            Page::General,
            Page::About,
            Page::Menu,
        ] {
            s.page = page;
            let l = painter.layout(&s)?;
            let actions: Vec<_> = l.buttons.iter().map(|b| b.0).collect();
            if page == Page::Features {
                assert_eq!(
                    &actions[4..],
                    &[
                        Record(Capture),
                        Record(Pin),
                        Toggle(Pin),
                        Record(Rope),
                        Toggle(Rope),
                        Toggle(Annotate)
                    ]
                );
            }
            if page == Page::Menu {
                assert_eq!(actions, [Run(Capture), Run(Pin), Run(Rope), Settings, Exit]);
            }
            assert_eq!(l.next_focus(None, false), actions[0]);
            assert_eq!(l.next_focus(None, true), *actions.last().unwrap());
            for (i, &(a, r)) in l.buttons.iter().enumerate() {
                let p = POINT {
                    x: ((r.left + r.right) * l.scale / 2.) as i32,
                    y: ((r.top + r.bottom) * l.scale / 2.) as i32,
                };
                assert_eq!(l.hit_test(p), Some(a));
                assert_ne!(
                    l.hit_test(POINT {
                        x: (r.right * l.scale).ceil() as i32,
                        ..p
                    }),
                    Some(a)
                );
                let next = actions[(i + 1) % actions.len()];
                assert_eq!(l.next_focus(Some(a), false), next);
                assert_eq!(l.next_focus(Some(next), true), a);
            }
            assert_eq!(l.hit_test(POINT::default()), None);
        }
    }
    Ok(())
}
#[test]
fn missing_and_fallback() -> Result<()> {
    let painter = Painter::new(&target()?.into())?;
    let mut s = sample();
    s.modules[1..].fill(Module::NotInstalled);
    s.page = Page::Menu;
    assert_eq!(s.menu_size(), (262, 189));
    let l = painter.layout(&s)?;
    assert_eq!(l.buttons.len(), 3);
    assert_eq!(l.hit_test(POINT { x: 90, y: 72 }), None);
    s.page = Page::Features;
    s.shortcuts[0] = Shortcut {
        active: String::new(),
        registration: Registration::Fallback {
            wanted: "Ctrl + Shift + Print Screen".into(),
        },
    };
    let l = painter.layout(&s)?;
    assert_eq!(l.next_focus(None, true), Record(Capture));
    let [mouse, active, wanted] = &l.chips[0];
    assert_eq!(mouse.text, "Win+鼠标左键");
    assert!(active.text.is_empty());
    assert_eq!(wanted.text, "Ctrl+Shift+Print Screen");
    assert_eq!(wanted.area.top - mouse.area.bottom, 3.);
    assert!(wanted.area.left >= 190.);
    s.shortcuts[0].registration = Registration::Fallback {
        wanted: "Ctrl + Shift + F8".into(),
    };
    let l = painter.layout(&s)?;
    let [mouse, active, wanted] = &l.chips[0];
    assert_eq!(mouse.text, "Win+鼠标左键");
    assert!(active.text.is_empty());
    assert_eq!(mouse.area.top, wanted.area.top);
    assert_eq!(mouse.area.right + 6., wanted.area.left);
    assert_eq!(l.hit_test(POINT { x: 390, y: 34 }), Some(Record(Capture)));
    s.mouse.clear();
    let l = painter.layout(&s)?;
    assert!(l.chips[0][0].text.is_empty());
    assert_eq!(l.chips[0][2].area, wanted.area);
    assert!(!s.startup);
    assert_eq!(client_size(192), (1060, 536));
    Ok(())
}
fn combos(s: &mut State) {
    for (key, (active, wanted)) in s.shortcuts.iter_mut().zip([
        ("Ctrl + Shift + F9", "Ctrl + Shift + F8"),
        ("Ctrl + Alt + Shift + F11", "Ctrl + Alt + Shift + F12"),
        ("", "Ctrl + Shift + P"),
        ("F4", "Alt + F4"),
    ]) {
        key.active = active.into();
        key.registration = Registration::Fallback {
            wanted: wanted.into(),
        };
    }
}
#[test]
fn wrapped_shortcuts() -> Result<()> {
    let painter = Painter::new(&target()?.into())?;
    for dpi in [96, 120, 144, 192] {
        let mut s = sample();
        s.dpi = dpi;
        combos(&mut s);
        let l = painter.layout(&s)?;
        assert_eq!(s.shortcuts[0].active, "Ctrl + Shift + F9");
        assert_eq!(
            l.chips[0].each_ref().map(|c| c.text.as_str()),
            ["Win+鼠标左键", "Ctrl+Shift+F9", "Ctrl+Shift+F8"]
        );
        let hit = |x: f32, y: f32| {
            l.hit_test(POINT {
                x: (x * l.scale).round() as i32,
                y: (y * l.scale).round() as i32,
            })
        };
        for (f, row) in FEATURES.into_iter().zip(&l.chips) {
            let y = 34. + 48. * f as usize as f32;
            for (i, chip) in row.iter().enumerate() {
                if chip.text.is_empty() {
                    continue;
                }
                let r = chip.area;
                assert!(!chip.text.contains('…'));
                assert!(r.left >= 190. && r.right + if i == 2 { 54. } else { 0. } <= 462.);
                assert!(r.top > y - 24. && r.bottom < y + 23.);
                assert!(painter.measure(&chip.text)? <= r.right - r.left - 6.);
                for other in &row[..i] {
                    let q = other.area;
                    assert!(
                        q.right <= r.left
                            || r.right <= q.left
                            || q.bottom <= r.top
                            || r.bottom <= q.top
                    );
                }
                assert_eq!(
                    hit((r.left + r.right) / 2., (r.top + r.bottom) / 2.),
                    (i != 0).then_some(Record(f))
                );
            }
            if matches!(f, Capture | Ocr) {
                let a = row[1].area;
                let b = row[2].area;
                assert_eq!(
                    (
                        a.right,
                        a.bottom - a.top,
                        b.right,
                        b.bottom - b.top,
                        b.top - a.bottom
                    ),
                    (462., 20., 408., 20., 3.)
                );
                assert_eq!(hit(390., y), None);
            }
        }
        assert_eq!(l.chips[2][2].area.top, 130. - 11.5);
        assert_eq!(l.chips[3][1].area.top, l.chips[3][2].area.top);
        s.mouse.clear();
        let l = painter.layout(&s)?;
        assert_eq!(l.chips[0][0].area, Rect::default());
        assert_eq!(l.chips[0][1].area.right + 6., l.chips[0][2].area.left);
        assert_eq!(l.chips[0][1].area.top, l.chips[0][2].area.top);
    }
    Ok(())
}
#[test]
#[ignore = "Offscreen Direct2D settings and tray PNGs"]
fn renders() -> Result<()> {
    unsafe {
        let folder = std::path::Path::new("target/settings");
        std::fs::create_dir_all(folder).unwrap();
        let rt = target()?;
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 1060,
                biHeight: -600,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(dc, bitmap.into());
        rt.BindDC(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: 1060,
                bottom: 600,
            },
        )?;
        let painter = Painter::new(&rt)?;
        for dpi in [96, 120, 144, 192] {
            for theme in [Theme::Light, Theme::Dark] {
                for name in [
                    "features",
                    "combos",
                    "no-mouse",
                    "no-active",
                    "tray-keys",
                    "appearance",
                    "general",
                    "about",
                    "menu",
                    "states",
                    "fallback",
                    "long",
                    "compact",
                    "pressed",
                ] {
                    let mut s = sample();
                    s.theme = theme;
                    s.dpi = dpi;
                    match name {
                        "combos" | "no-mouse" | "no-active" | "tray-keys" => {
                            combos(&mut s);
                            match name {
                                "no-mouse" => s.mouse.clear(),
                                "no-active" => s.shortcuts[0].active.clear(),
                                "tray-keys" => {
                                    s.page = Page::Menu;
                                    s.shortcuts[1].active = "Alt + F2".into();
                                }
                                _ => (),
                            }
                        }
                        "appearance" => {
                            s.page = Page::Appearance;
                            if theme == Theme::Dark {
                                s.style = Style::Plain;
                                s.preference = Some(theme)
                            }
                        }
                        "general" => s.page = Page::General,
                        "about" => s.page = Page::About,
                        "menu" => {
                            s.page = Page::Menu;
                            s.hover = Some(Run(Capture));
                        }
                        "compact" => {
                            s.page = Page::Menu;
                            s.modules[1] = Module::NotInstalled;
                            s.rope_down = true;
                            s.focus = Some(Run(Rope));
                        }
                        "states" => {
                            s.hover = Some(Record(Capture));
                            s.recording = Some(Ocr);
                            s.focus = Some(Record(Ocr));
                            s.conflict = Some(Pin);
                            s.modules[3] = Module::NotInstalled;
                        }
                        "fallback" => {
                            s.shortcuts[0].registration = Registration::Fallback {
                                wanted: "Ctrl + Shift + S".into(),
                            };
                            s.shortcuts[1].registration = Registration::Fallback {
                                wanted: "Alt + F2".into(),
                            };
                            s.shortcuts[2] = Shortcut {
                                active: String::new(),
                                registration: Registration::Fallback {
                                    wanted: "Ctrl + P".into(),
                                },
                            };
                            s.modules[3] = Module::Off;
                        }
                        "long" => {
                            s.page = Page::General;
                            s.path=r"D:\Projects\Research\实验记录\2026\Optics\Measurements\仪器数据\Screenshots\啁啾".into();
                            s.focus = Some(ChangePath);
                        }
                        "pressed" => {
                            s.pressed = Some(Toggle(Pin));
                            s.transition = Some((Toggle(Ocr), 0.14));
                            s.focus = Some(Navigate(Page::Features));
                        }
                        _ => {}
                    }
                    let (w, h) = if s.page == Page::Menu {
                        s.menu_size()
                    } else {
                        client_size(dpi)
                    };
                    let l = painter.layout(&s)?;
                    rt.BeginDraw();
                    rt.Clear(Some(&D2D1_COLOR_F {
                        r: 0.53,
                        g: 0.61,
                        b: 0.65,
                        a: 1.,
                    }));
                    painter.draw(&s, &l)?;
                    rt.EndDraw(None, None)?;
                    GdiFlush().ok()?;
                    let mut rgb = Vec::new();
                    for row in std::slice::from_raw_parts(bits.cast::<u8>(), 1060 * 4 * h as usize)
                        .as_chunks::<{ 1060 * 4 }>()
                        .0
                    {
                        for p in row[..w as usize * 4].as_chunks::<4>().0 {
                            rgb.extend([p[2], p[1], p[0]])
                        }
                    }
                    let file =
                        std::fs::File::create(folder.join(format!("{theme:?}-{dpi}-{name}.png")))
                            .unwrap();
                    let mut png = png::Encoder::new(file, w, h);
                    png.set_color(png::ColorType::Rgb);
                    png.write_header().unwrap().write_image_data(&rgb).unwrap();
                }
            }
        }
        SelectObject(dc, old);
        DeleteObject(bitmap.into()).ok()?;
        DeleteDC(dc).ok()?;
        Ok(())
    }
}
