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
    assert_eq!(selection(first, last, b), Some(b));
    assert_eq!(selection(last, first, b), Some(b));
    assert_eq!(selection(first, first, b), None);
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
            screens,
            bounds: b,
            view,
            anchor: None,
            selected: Some(b),
        });
        if retry {
            assert!(complete(hwnd, &mut shot, Err(E_ACCESSDENIED.into())).is_err());
            complete(hwnd, &mut shot, Ok(false))?;
            assert_eq!(shot.as_ref().unwrap().selected, Some(b));
            complete(hwnd, &mut shot, Ok(true))?;
        } else {
            cancel(hwnd, &mut shot);
        }
        assert!(shot.is_none());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
    }
    unsafe {
        DestroyWindow(hwnd)?;
    }
    Ok(())
}
