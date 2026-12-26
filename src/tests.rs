use super::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn mixed_scale_selection_is_already_physical() {
    // 1280x720 logical at 150% on the left, 1920x1080 at 100% on the right.
    let left = rect(-1280 * 3 / 2, -180, 0, 900);
    let right = rect(0, 0, 1920, 1080);
    let selection = rect(-150, -30, 100, 300);
    let a = crop(left, selection).unwrap();
    let b = crop(right, selection).unwrap();
    assert_eq!((a.left, a.top, a.right, a.bottom), (1770, 150, 1920, 480));
    assert_eq!((b.left, b.top, b.right, b.bottom), (0, 0, 100, 300));
}

#[test]
fn clipping_excludes_empty_or_invalid_rectangles() {
    let bounds = rect(-10, -10, 10, 10);
    for r in [rect(10, 0, 20, 1), rect(2, 2, 1, 3), rect(-2, 1, 0, 1)] {
        assert!(crop(bounds, r).is_err());
    }
    let b = crop(bounds, rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX)).unwrap();
    assert_eq!((b.left, b.top, b.right, b.bottom), (0, 0, 20, 20));
    assert!(size(rect(i32::MIN, 0, i32::MAX, 1)).is_err());
}

#[test]
fn rotated_selection_with_padding() {
    let b = crop(rect(0, 0, 10, 20), rect(1, 3, 3, 6)).unwrap();
    let a = raw_box(b, 10, 20, DXGI_MODE_ROTATION_ROTATE90);
    assert_eq!((a.left, a.top, a.right, a.bottom), (3, 7, 6, 9));
    let pixels = [1u32, 2, 3, 99, 4, 5, 6, 99];
    for (r, expected) in [
        (DXGI_MODE_ROTATION_ROTATE90, [4, 1, 5, 2, 6, 3]),
        (DXGI_MODE_ROTATION_ROTATE270, [3, 6, 2, 5, 1, 4]),
    ] {
        let data = unsafe { oriented_rows(pixels.as_ptr().cast(), 16, 2, 3, r) }.unwrap();
        assert_eq!(
            data.iter().step_by(4).copied().collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn impossible_pixel_allocations_return_errors() {
    for h in [u32::MAX, 1 << 30] {
        assert_eq!(pixel_buffer(u32::MAX, h).unwrap_err().code(), E_OUTOFMEMORY);
    }
}

#[test]
fn padded_rows_with_nonzero_offset() {
    let pixels = [
        0u8, 0, 0, 0, 1, 2, 3, 4, 99, 99, 99, 99, 0, 0, 0, 0, 5, 6, 7, 8,
    ];
    assert_eq!(
        unsafe { rows(pixels.as_ptr().add(4), 12, 1, 2) }.unwrap(),
        [1, 2, 3, 4, 5, 6, 7, 8]
    );
}
