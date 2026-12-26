use super::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
fn solid(bounds: RECT, value: u8) -> Image {
    let (w, h) = dimensions(bounds).unwrap();
    Image {
        bounds,
        pixels: vec![value; w * h * 4],
    }
}

#[test]
fn reverse_across_negative_portrait_and_gap() {
    let b = rect(-2, -1, 3, 3);
    let first = POINT { x: 2, y: 2 };
    let last = POINT { x: -2, y: -1 };
    let selection = |a, b, d| Drag::begin(a, None, false).at(b, d);
    assert_eq!(selection(first, last, b), Some(b));
    assert_eq!(selection(last, first, b), Some(b));
    assert_eq!(selection(first, first, b), Some(rect(2, 2, 3, 3)));
    assert_eq!(selection(POINT { x: -100, y: -100 }, first, b), Some(b));
    let screens = [solid(rect(-2, -1, 0, 3), 1), solid(rect(1, 0, 3, 2), 2)];
    let data = output::crop(&screens, b).unwrap();
    assert_eq!(
        data.pixels.iter().step_by(4).copied().collect::<Vec<_>>(),
        [1, 1, 0, 0, 0, 1, 1, 0, 2, 2, 1, 1, 0, 2, 2, 1, 1, 0, 0, 0]
    );
    assert!(output::crop(&screens, rect(0, 0, 1, 1)).is_err());
    assert_eq!(
        output::crop(&screens, rect(-1, 1, 2, 2)).unwrap().pixels,
        [1, 1, 1, 1, 0, 0, 0, 0, 2, 2, 2, 2]
    );
}

fn point(x: i32, y: i32) -> POINT {
    POINT { x, y }
}

#[test]
fn eight_handles_keep_opposite_edges_and_grab_offset() {
    let d = rect(-100, -100, 100, 100);
    let r = rect(-20, -10, 20, 10);
    for (x, l, right) in [(-18, -23, 20), (0, -20, 20), (18, -20, 17)] {
        for (y, t, bottom) in [(-9, -8, 10), (0, -10, 10), (8, -10, 12)] {
            let drag = Drag::begin(point(x, y), Some(r), false);
            let expected = if x == 0 && y == 0 {
                rect(-23, -8, 17, 12)
            } else {
                rect(l, t, right, bottom)
            };
            assert_eq!(drag.at(point(x - 3, y + 2), d), Some(expected));
        }
    }
    let new = Drag::begin(point(-19, -9), Some(r), true);
    assert_eq!(new.at(point(2, 6), d), Some(rect(-19, -9, 3, 7)));
}

#[test]
fn clamp_move_resize_and_single_pixel() {
    let d = rect(-50, -50, 50, 50);
    let r = rect(-10, -10, 10, 10);
    let drag = Drag::begin(point(0, 0), Some(r), false);
    assert_eq!(
        drag.at(point(i32::MAX, i32::MIN), d),
        Some(rect(30, -50, 50, -30))
    );
    let drag = Drag::begin(point(9, 9), Some(r), false);
    let pixel = rect(-10, -10, -9, -9);
    let grip = Drag::begin(point(-9, -9), Some(pixel), false);
    assert_eq!(grip.at(point(2, 2), d), Some(rect(-10, -10, 2, 2)));
    assert_eq!(drag.at(point(-100, -100), d), Some(pixel));
    assert_eq!(drag.at(point(100, 100), d), Some(rect(-10, -10, 50, 50)));
    assert_eq!(
        Drag::begin(point(-10, -10), Some(pixel), false).at(point(0, 0), d),
        Some(rect(0, 0, 1, 1))
    );
    assert_eq!(
        selection::nudge(pixel, d, VK_LEFT, false, true),
        Some(pixel)
    );
    assert_eq!(
        selection::nudge(pixel, d, VK_UP, true, false),
        Some(rect(-10, -11, -9, -9))
    );
    assert_eq!(
        selection::nudge(pixel, d, VK_RIGHT, false, true),
        Some(rect(-10, -10, -8, -9))
    );
    assert_eq!(
        selection::nudge(pixel, d, VK_DOWN, false, false),
        Some(rect(-10, -9, -9, -8))
    );
    assert_eq!(selection::nudge(d, d, VK_LEFT, false, false), Some(d));
}

#[test]
fn screen_toggle_and_restoration_reject_missing_or_gap_only_areas() {
    let a = rect(-30, -10, -10, 30);
    let b = rect(0, 0, 40, 20);
    let d = rect(-30, -10, 40, 30);
    let screens = [solid(a, 10), solid(b, 20)];
    let at = point(-11, 29);
    assert_eq!(selection::select_all(None, at, d, &screens), Some(a));
    assert_eq!(selection::select_all(Some(a), at, d, &screens), Some(d));
    assert_eq!(
        selection::select_all(Some(d), point(0, 0), d, &screens),
        Some(b)
    );
    assert_eq!(
        selection::select_all(None, point(-10, 0), d, &screens),
        None
    );
    assert!(selection::valid(rect(-12, 2, 3, 5), d, &screens));
    assert!(!selection::valid(rect(-10, 2, 0, 5), d, &screens));
    assert!(!selection::valid(rect(0, 0, 41, 1), d, &screens));
    assert!(!selection::valid(a, b, &screens[1..]));
    assert!(!selection::valid(rect(-5, 1, 2, 4), b, &screens[1..]));
    assert!(selection::valid(b, b, &screens[1..]));
}

#[test]
fn desktop_limits_checked_before_capture() {
    let monitor = |bounds| Monitor {
        handle: HMONITOR::default(),
        bounds,
    };
    let a = monitor(rect(-8192, 0, 0, 1));
    assert_eq!(
        desktop(&[a, monitor(rect(0, 0, 8192, 1))]).unwrap(),
        rect(-8192, 0, 8192, 1)
    );
    assert!(desktop(&[a, monitor(rect(0, 0, 8193, 1))]).is_err());
    assert!(
        desktop(&[
            monitor(rect(i32::MIN, 0, i32::MIN + 1, 1)),
            monitor(rect(0, 0, 1, 1))
        ])
        .is_err()
    );
    assert!(desktop(&[]).is_err());
}

fn window_hit_and_alt_taps(hwnd: HWND, s: &mut Shot) {
    let front = rect(-14, 1, -4, 20);
    let back = rect(-10, 0, 14, 28);
    let rack = HWND(1 as _);
    let pin = HWND(2 as _);
    let app = HWND(3 as _);
    let p = point(-8, 10);
    for (host, open) in [(HWND::default(), false), (rack, false), (rack, true)] {
        let mut frames = vec![(hwnd, s.bounds)];
        if open {
            frames.push((host, rect(-16, 0, 16, 12)));
        }
        frames.extend([(pin, front), (app, back)]);
        s.windows = frames
            .into_iter()
            .filter(|&(id, _)| !selection::excluded(id, hwnd, host))
            .map(|(_, frame)| frame)
            .collect();
        assert_eq!(s.window_at(point(-4, 10)), Some(back));
        assert_eq!(s.window_at(p), Some(front));
    }
    assert_eq!(s.window_at(point(14, 10)), None);
    assert_eq!(s.window_at(point(1, 28)), None);
    let down = MSG {
        hwnd,
        message: WM_SYSKEYDOWN,
        wParam: WPARAM(VK_MENU.0 as usize),
        pt: p,
        ..Default::default()
    };
    let up = MSG {
        message: WM_SYSKEYUP,
        ..down
    };
    let repeated = MSG {
        lParam: LPARAM(1 << 30),
        ..down
    };
    s.selected = None;
    // A carried Alt (including any repeats) cannot toggle the new shot.
    assert!(s.alt_key(&repeated, || true));
    assert!(s.alt_key(&up, || true));
    assert!(!s.picking);
    for other in [
        WM_SYSKEYDOWN,
        WM_LBUTTONDOWN,
        WM_MOUSEWHEEL,
        LOST,
        WM_IME_STARTCOMPOSITION,
    ] {
        assert!(s.alt_key(&down, || true));
        assert!(!s.alt_key(
            &MSG {
                message: other,
                wParam: WPARAM(VK_TAB.0 as usize),
                ..down
            },
            || true
        ));
        s.alt_key(&up, || true);
        assert_eq!(s.selected, None);
    }
    s.alt_key(&down, || false);
    s.alt_key(&up, || true);
    assert!(!s.picking);
    s.alt_key(&down, || true);
    s.alt_key(&repeated, || true);
    assert_eq!(s.selected, None);
    s.alt_key(&up, || true);
    assert!(s.picking);
    assert_eq!(s.selected, Some(front));
    s.pick(hwnd, point(1, 10));
    assert_eq!(s.selected, Some(back));
    assert_eq!(s.final_image().unwrap().bounds, back);
    s.alt_key(&down, || true);
    s.alt_key(&up, || true);
    assert!(!s.picking);
    assert_eq!(s.selected, None);
    // Alt+click after the long hold consumes the tap, including its release.
    s.alt_key(&down, || true);
    s.alt_key(
        &MSG {
            message: WM_LBUTTONDOWN,
            ..down
        },
        || true,
    );
    s.pick(hwnd, p);
    s.alt_key(&up, || true);
    assert!(s.picking);
    assert_eq!(s.selected, Some(front));
    s.pick(hwnd, point(15, 31));
    assert!(!s.picking);
    assert_eq!(s.selected, None);
    s.selected = Some(s.bounds);
}

#[test]
fn hidden_swap_chain_cancel_retry_and_release() -> Result<()> {
    let hwnd = window()?;
    let b = rect(-16, 0, 16, 32);
    for retry in [false, true] {
        let screens = vec![solid(b, 70)];
        let view = view::View::new(hwnd, b, &screens)?;
        view.draw(None)?;
        view.draw(Some(b))?;
        let mut shot = Some(Shot {
            motion: false,
            settling: None,
            pressed: None,
            #[cfg(feature = "annotate")]
            editor: None,
            #[cfg(feature = "ocr")]
            review: None,
            screens,
            bounds: b,
            view,
            drag: None,
            windows: Vec::new(),
            picking: false,
            alt: false,
            selected: Some(b),
        });
        window_hit_and_alt_taps(hwnd, shot.as_mut().unwrap());
        #[cfg(feature = "ocr")]
        {
            let mut last = None;
            let mut key = MSG {
                hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_O.0 as usize),
                ..Default::default()
            };
            shot.as_mut().unwrap().drag = Some(Drag::begin(point(0, 0), None, false));
            assert!(!ocr::handle(hwnd, &mut shot, &mut last, &key));
            shot.as_mut().unwrap().drag = None;
            let review = || ocr::Review::new(hwnd, solid(b, 70));
            shot.as_mut().unwrap().review = Some(review()?);
            shot.as_mut().unwrap().selected = Some(rect(0, 0, 1, 1));
            key.wParam = WPARAM(VK_RETURN.0 as usize);
            assert!(!ocr::handle(hwnd, &mut shot, &mut last, &key));
            assert!(shot.as_ref().unwrap().review.is_none());
            shot.as_mut().unwrap().selected = Some(b);
            shot.as_mut().unwrap().review = Some(review()?);
            key.wParam = WPARAM(VK_ESCAPE.0 as usize);
            assert!(ocr::handle(hwnd, &mut shot, &mut last, &key));
            assert!(shot.as_ref().unwrap().review.is_none());
            assert_eq!(last, None);
            if !retry {
                shot.as_mut().unwrap().review = Some(review()?);
            }
        }
        let s = shot.as_mut().unwrap();
        s.phase(hwnd, Phase::Settling(Duration::ZERO));
        assert_eq!(s.view.ui.phase, Phase::Settled);
        s.motion = true;
        for style in [Style::Glow, Style::Plain] {
            s.view.ui.style = style;
            s.phase(hwnd, Phase::Settling(Duration::ZERO));
            let t = s.settling.unwrap();
            assert!(s.tick(hwnd, t + Duration::from_millis(110)));
            s.phase(hwnd, Phase::Dragging);
            assert!(!s.tick(hwnd, t + Duration::from_secs(1)));
            s.phase(hwnd, Phase::Settling(Duration::ZERO));
            assert!(s.tick(hwnd, s.settling.unwrap() + s.view.ui.duration()));
            assert_eq!(s.view.ui.phase, Phase::Settled);
            assert!(!s.tick(hwnd, Instant::now()));
        }
        #[cfg(feature = "annotate")]
        if retry {
            annotate::tests::shared_outputs(hwnd, s)?;
        }
        if retry {
            let mut last = None;
            assert!(complete(hwnd, &mut shot, &mut last, Err(E_ACCESSDENIED.into())).is_err());
            complete(hwnd, &mut shot, &mut last, Ok(false))?;
            assert_eq!(last, None);
            assert_eq!(shot.as_ref().unwrap().selected, Some(b));
            let device = shot.as_ref().unwrap().view.device()?;
            complete(hwnd, &mut shot, &mut last, Ok(true))?;
            assert_eq!(last, Some(b));
            let next = view::View::new(hwnd, b, &[solid(b, 180)])?;
            assert_eq!(next.device()?, device);
            next.draw(None)?;
        } else {
            // A nested message pump consumes both wake-ups while the shot is borrowed.
            unsafe {
                let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
                SendMessageW(hwnd, WM_DISPLAYCHANGE, None, None);
                SendMessageW(hwnd, restart, None, None);
                for _ in 0..2 {
                    let mut msg = MSG::default();
                    assert!(PeekMessageW(&mut msg, Some(hwnd), WAKE, WAKE, PM_REMOVE).as_bool());
                    DispatchMessageW(&msg);
                }
            }
            assert!(cancelled());
            assert!(
                matches!(selected_pixels(&shot.as_ref().unwrap().screens,b),Err(e) if e.code()==E_ABORT)
            );
            assert!(RESTORE_TRAY.replace(false)); // Never install a real tray icon in tests.
            pending(hwnd, &mut shot, &NOTIFYICONDATAW::default())?;
            assert!(!CANCEL.get());
        }
        assert!(shot.is_none());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
    }
    unsafe {
        DestroyWindow(hwnd)?;
    }
    Ok(())
}
