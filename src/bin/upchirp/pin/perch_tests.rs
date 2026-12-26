use super::*;

fn sample(id: u64) -> Image {
    let mut pixels = Vec::new();
    let wave = |x: f32| {
        let u = (x - 75.) / 36.;
        48. - 33. * (-u * u).exp() * (0.32 * x + 0.004 * x * x).sin()
    };
    let stroke: Vec<_> = (0..600)
        .map(|i| {
            let x = i as f32 / 4.;
            let a = wave(x - 0.8);
            let b = wave(x + 0.8);
            a.min(b) - 0.8..=a.max(b) + 0.8
        })
        .collect();
    for j in 0..384 {
        for (i, range) in stroke.iter().enumerate() {
            let (x, y) = (i as f32 / 4., j as f32 / 4.);
            let rgb: u32 = match id {
                1 => {
                    if range.contains(&y) {
                        0x28516e
                    } else {
                        0xffffff
                    }
                }
                2 => {
                    if (x - 75.).hypot(y - 48.) < 30. && (x - 79.).hypot(y - 45.5) > 29.5 {
                        0xf3e9d2
                    } else {
                        0x0d1014
                    }
                }
                _ => {
                    if y > 84. - (x / 28.).sin() * 11. {
                        0x2d434b
                    } else if y > 26. + (x - 92.).abs() * 0.8 && y > 40. - (x - 34.).abs() {
                        0x4c6a75
                    } else {
                        0xa9c4cf
                    }
                }
            };
            pixels.extend(rgb.to_le_bytes());
        }
    }
    Image {
        bounds: rect(0, 0, 600, 384),
        pixels,
    }
}

fn thin_lines() -> Image {
    let mut pixels = Vec::with_capacity(3840 * 2160 * 4);
    for y in 0..2160 {
        for x in 0..3840 {
            let ink = match x / 960 {
                0 => x % 2 == 0,
                1 => y % 4 == 0,
                2 => (x + y) % 8 == 0,
                _ => (x + 2 * y) % 97 == 0,
            };
            pixels.extend(if ink { [0; 4] } else { [255; 4] });
        }
    }
    Image {
        bounds: rect(0, 0, 3840, 2160),
        pixels,
    }
}

fn offscreen(w: i32, h: i32, draw: impl FnOnce(HDC, RECT) -> Result<()>) -> Result<Vec<u8>> {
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
    let mut bits = std::ptr::null_mut();
    unsafe {
        let dc = CreateCompatibleDC(None);
        let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(dc, dib.into());
        let result = draw(dc, rect(0, 0, w, h));
        GdiFlush().ok()?;
        let data = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
        SelectObject(dc, old);
        DeleteObject(dib.into()).ok()?;
        DeleteDC(dc).ok()?;
        result?;
        Ok(data)
    }
}

#[test]
#[ignore = "manual release timing"]
fn rack_six_4k() -> Result<()> {
    use std::time::Instant;
    let nodes = std::array::from_fn(|i| (i as f64 * 20., 64.));
    let cards = (0..6)
        .map(|i| CardPose {
            id: i,
            x: 160. + 320. * i as f64,
            y: 64.,
            angle: 0.08,
            phase: Phase::Perched,
            progress: 1.,
            ..Default::default()
        })
        .collect();
    let mut frame = RackFrame {
        nodes,
        cards,
        offset: 0.,
    };
    let images: Vec<_> = (0..6).map(|_| thin_lines()).collect();
    let mut rack = Rack::new(192, false)?;
    offscreen(3840, 420, |dc, r| {
        let start = Instant::now();
        rack.draw(dc, r, &frame, |id| images.get(id as usize))?;
        let cold = start.elapsed();
        let sixth = frame.cards.pop().unwrap();
        rack.draw(dc, r, &frame, |_| panic!("cache miss"))?;
        assert_eq!(rack.images.len(), 5);
        frame.cards.push(sixth);
        let start = Instant::now();
        rack.draw(dc, r, &frame, |id| {
            assert_eq!(id, 5);
            images.get(id as usize)
        })?;
        let add = start.elapsed();
        let start = Instant::now();
        rack.draw(dc, r, &frame, |_| panic!("reopened page reloaded"))?;
        let reopen = start.elapsed();
        let mut times = Vec::with_capacity(120);
        for _ in 0..120 {
            let start = Instant::now();
            rack.draw(dc, r, &frame, |_| panic!("cache miss"))?;
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "first {cold:?}, add sixth {add:?}, reopen {reopen:?}, cached median {:?}, p95 {:?}",
            times[60], times[113]
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn absent_and_removed_sources_are_not_cached() -> Result<()> {
    let mut rack = Rack::new(144, true)?;
    let mut frame = RackFrame {
        offset: 0.,
        nodes: std::array::from_fn(|i| (i as f64 * 4., 34.)),
        cards: vec![CardPose {
            id: 1,
            x: 192.,
            y: 34.,
            phase: Phase::Leaving,
            progress: 0.3,
            ..Default::default()
        }],
    };
    let image = sample(1);
    offscreen(576, 306, |dc, r| {
        rack.draw(dc, r, &frame, |_| None)?;
        assert!(rack.images.is_empty());
        frame.cards[0].phase = Phase::Perched;
        rack.draw(dc, r, &frame, |_| Some(&image))?;
        assert_eq!(rack.images.len(), 1);
        frame.cards.clear();
        rack.draw(dc, r, &frame, |_| None)?;
        assert!(rack.images.is_empty());
        Ok(())
    })?;
    Ok(())
}

#[test]
fn page_alpha_and_hit_area() -> Result<()> {
    for (dpi, dark) in [(96, false), (144, true), (192, false)] {
        let scale = dpi as f32 / 96.;
        let (w, h) = (384 * dpi as i32 / 96, 220 * dpi as i32 / 96);
        let mut rack = Rack::new(dpi, dark)?;
        let frame = RackFrame {
            offset: 0.,
            nodes: std::array::from_fn(|i| (i as f64 * 4., 34.)),
            cards: vec![],
        };
        rack.page = Some(Page {
            current: 2,
            total: 3,
            rest_y: 34.,
        });
        let pixels = offscreen(w, h, |dc, r| rack.draw(dc, r, &frame, |_| None))?;
        let y = 34. + rack.theme.top + rack.theme.height + 14. + 12.;
        let alpha =
            |x: f32| pixels[4 * ((y * scale) as usize * w as usize + (x * scale) as usize) + 3];
        assert_eq!(alpha(192.), 255);
        assert!(rack.on_indicator(192., y));
        let bounds = rack.indicator.as_ref().unwrap().bounds;
        for x in [bounds.left - 2., bounds.right + 2.] {
            assert_eq!(alpha(x), 0);
            assert!(!rack.on_indicator(x, y));
        }
        assert!(alpha(bounds.left + 10.) > 0 && alpha(bounds.left + 10.) < 255);
    }
    Ok(())
}

#[test]
fn one_page_matches_unlabelled_rack() -> Result<()> {
    let frame = RackFrame {
        offset: 0.,
        nodes: std::array::from_fn(|i| (i as f64 * 4., 34.)),
        cards: vec![CardPose {
            id: 1,
            x: 192.,
            y: 34.,
            ..Default::default()
        }],
    };
    let image = sample(1);
    let mut rack = Rack::new(96, false)?;
    let mut render = |page| {
        offscreen(384, 204, |dc, client| {
            rack.page = page;
            rack.draw(dc, client, &frame, |_| Some(&image))?;
            assert_eq!(rack.indicator.is_some(), page.is_some_and(|p| p.total > 1));
            Ok(())
        })
    };
    let original = render(None)?;
    let page = Page {
        current: 1,
        total: 2,
        rest_y: 34.,
    };
    assert!(original != render(Some(page))?);
    assert!(original == render(Some(Page { total: 1, ..page }))?);
    Ok(())
}

#[test]
fn hidden_rack_reveal() -> Result<()> {
    let window = Window(unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )?
    });
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    for (count, dpi) in [(0, 96), (1, 144), (4, 192)] {
        let mut board = Board::default();
        board.dpi = dpi;
        let (w, h) = (600 * dpi as i32 / 96, 288 * dpi as i32 / 96);
        let r = rect(-w, -80, w, h);
        board.rack = Some(r);
        for id in 1..=count {
            board.hang(Item::new(Window(HWND::default()), sample(id)));
        }
        board.page = 0;
        let mut cache = None;
        let mut render = |m: &Motion, name: &str| -> Result<Vec<u8>> {
            Surface::present(&mut cache, window.0, r, &board, m, false)?;
            let s = cache.as_ref().unwrap();
            let mut bm = BITMAP::default();
            let mut data = vec![0; (w * h * 4) as usize];
            unsafe {
                assert!(!IsWindowVisible(window.0).as_bool());
                GdiFlush().ok()?;
                assert_ne!(
                    GetObjectW(
                        s.bitmap.into(),
                        size_of::<BITMAP>() as i32,
                        Some((&raw mut bm).cast())
                    ),
                    0
                );
                std::ptr::copy_nonoverlapping(
                    bm.bmBits.cast(),
                    data.as_mut_ptr(),
                    (w * s.height * 4) as usize,
                );
            }
            for p in data.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
                for c in 0..3 {
                    p[c] += ((255 - p[3]) as u16 * 205 / 255) as u8;
                }
                p[3] = 255;
            }
            let file = std::fs::File::create(dir.join(format!("reveal-{count}-{dpi}-{name}.png")))
                .unwrap();
            let mut encoder = png::Encoder::new(file, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&data)
                .unwrap();
            Ok(data)
        };
        let mut m = Motion::default();
        let mut now = Instant::now();
        m.sync(&board, true, now);
        assert!(m.active());
        let first = render(&m, "start")?;
        assert!(
            first
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [205, 205, 205, 255])
        );
        for ms in [500, 32, 30, 30] {
            now += Duration::from_millis(ms);
            m.advance(now);
        }
        let middle = render(&m, "mid")?;
        assert!(middle != first);
        let offset = m.frame.offset;
        if let Some(c) = m.frame.cards.first() {
            let p = POINT {
                x: r.left + (c.x * board.scale()) as i32,
                y: r.top + ((c.y + offset + 25.) * board.scale()) as i32,
            };
            assert_eq!(m.frame.hit(&board, p), Some(0));
        }
        m.closing = true;
        m.sync(&board, true, now);
        assert_eq!(offset, m.frame.offset);
        now += Duration::from_millis(20);
        m.advance(now);
        assert!(m.frame.offset < offset);
        m.closing = false;
        m.sync(&board, true, now);
        for i in 0..=15 {
            now += Duration::from_millis(20);
            m.advance(now);
            if i == 0 {
                assert!(render(&m, "reverse")? == middle);
            }
        }
        assert!(!m.active());
        let end = render(&m, "end")?;
        assert!(end != middle && end != first);
        m.closing = true;
        m.sync(&board, true, now);
        for _ in 0..10 {
            now += Duration::from_millis(25);
            m.advance(now);
        }
        assert!(!m.active() && render(&m, "closed")? == first);
        m.sync(&Board::default(), true, now);
        m.sync(&board, true, now);
        assert!(m.active() && render(&m, "reopen")? == first);
        for _ in 0..5 {
            now += Duration::from_millis(25);
            m.advance(now);
        }
        assert!(render(&m, "reopen-mid")? == middle);
        m.sync(&board, false, now);
        assert!(!m.active() && render(&m, "disabled")? == end);
    }
    Ok(())
}

#[test]
fn rack_offscreen() -> Result<()> {
    let nodes = std::array::from_fn(|i| {
        let x = i as f64 * 9. - 2.;
        (x, 34. + 0.00021 * (860. - x) * x)
    });
    let cards = [17, 37, 57, 77]
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            let (x, y) = nodes[n];
            let (phase, progress, angle) = match i {
                1 => (Phase::Landing, 0.11, 0.11),
                2 => (Phase::Leaving, 0.24, -0.12),
                _ => (Phase::Perched, 1., 0.),
            };
            CardPose {
                id: i as u64 + 1,
                x,
                y,
                angle,
                phase,
                progress,
                ..Default::default()
            }
        })
        .collect();
    let frame = RackFrame {
        nodes,
        cards,
        offset: 0.,
    };
    let images = [sample(1), sample(2), sample(3), thin_lines()];
    for (dark, name, background) in [(false, "light", 0xb9c6cbu32), (true, "dark", 0x20282d)] {
        for scale in [1, 2] {
            let dpi = 96 * scale as u32;
            let (w, h) = (860 * scale, 210 * scale);
            let mut rack = Rack::new(dpi, dark)?;
            let mut data = offscreen(w, h, |dc, client| {
                rack.draw(dc, client, &frame, |id| images.get(id as usize - 1))?;
                rack.draw(dc, client, &frame, |_| panic!("cached card reloaded"))
            })?;
            for (x, expected) in [(643, 128), (666, 191), (711, 223)] {
                for y in 87..137 {
                    let index = ((y * w + x) * scale * 4) as usize;
                    assert!(data[index].abs_diff(expected) <= 1);
                }
            }
            assert_eq!(data[3], 0);
            assert!(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[..3].iter().all(|&c| c <= p[3]))
            );
            let at = |x: i32, y: i32| data[((y * w + x) * scale * 4 + 3) as usize];
            assert!(at(151, 56) > 0);
            assert_eq!(at(151, 110), 255);
            assert!((1..128).contains(&at(151, 156)));
            let wing = ((45 * w + 154) * scale * 4) as usize;
            assert_eq!(&data[wing..wing + 4], &[0x30, 0xc2, 0xf2, 255]);
            assert!(at(511, 120) > 0 && at(511, 120) < 255);
            for p in data.as_chunks_mut::<4>().0 {
                let inverse = 255 - p[3] as u16;
                for (v, bg) in p[..3].iter_mut().zip(background.to_le_bytes()) {
                    *v += (bg as u16 * inverse / 255) as u8;
                }
                p.swap(0, 2);
                p[3] = 255;
            }
            let path = std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join(format!("perch-{name}-{dpi}.png"));
            let mut encoder =
                png::Encoder::new(std::fs::File::create(path).unwrap(), w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&data)
                .unwrap();
        }
    }
    Ok(())
}
