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
        for i in 0..600 {
            let (x, y) = (i as f32 / 4., j as f32 / 4.);
            let rgb: u32 = match id {
                1 => {
                    if stroke[i].contains(&y) {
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
                3 => {
                    if y > 84. - (x / 28.).sin() * 11. {
                        0x2d434b
                    } else if y > 26. + (x - 92.).abs() * 0.8 && y > 40. - (x - 34.).abs() {
                        0x4c6a75
                    } else {
                        0xa9c4cf
                    }
                }
                _ => {
                    if (20. ..135.).contains(&x) && (y + x * 0.52 - 89.).abs() < 1.5 {
                        0x28516e
                    } else {
                        0xffffff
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
            }
        })
        .collect();
    let frame = RackFrame { nodes, cards };
    let images = [1, 2, 3, 4].map(sample);
    for (dark, name, background) in [(false, "light", 0xb9c6cbu32), (true, "dark", 0x20282d)] {
        for scale in [1, 2] {
            let dpi = 96 * scale as u32;
            let (w, h) = (860 * scale, 210 * scale);
            let mut rack = Rack::new(dpi, dark)?;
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
            let mut data = unsafe {
                let dc = CreateCompatibleDC(None);
                let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let old = SelectObject(dc, dib.into());
                let client = rect(0, 0, w, h);
                rack.draw(dc, client, &frame, |id| images.get(id as usize - 1))?;
                rack.draw(dc, client, &frame, |_| panic!("cached card reloaded"))?;
                GdiFlush().ok()?;
                let data =
                    std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
                SelectObject(dc, old);
                DeleteObject(dib.into()).ok()?;
                DeleteDC(dc).ok()?;
                data
            };
            assert_eq!(data[3], 0);
            let at = |x: i32, y: i32| data[((y * w + x) * scale * 4 + 3) as usize];
            assert!(at(151, 56) > 0);
            assert_eq!(at(151, 110), 255);
            assert!((1..128).contains(&at(151, 156)));
            let wing = ((45 * w + 154) * scale * 4) as usize;
            assert_eq!(&data[wing..wing + 4], &[0x30, 0xc2, 0xf2, 255]);
            assert!(at(511, 120) > 0 && at(511, 120) < 255);
            for p in data.chunks_exact_mut(4) {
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
