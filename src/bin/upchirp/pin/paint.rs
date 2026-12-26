use super::*;

pub(super) fn thumbnail(original: &Image) -> Image {
    let (w, h) = size(original.bounds);
    let ratio = (140.0 / w as f64).min(96.0 / h as f64).min(1.0);
    let (tw, th) = (
        ((w as f64 * ratio) as i32).max(1),
        ((h as f64 * ratio) as i32).max(1),
    );
    let mut pixels = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        for x in 0..tw {
            let i = ((y * h / th * w + x * w / tw) * 4) as usize;
            pixels.extend_from_slice(&original.pixels[i..i + 4]);
        }
    }
    Image {
        bounds: rect(0, 0, tw, th),
        pixels,
    }
}

pub(super) fn image(dc: HDC, src: &Image, dst: RECT) {
    let (w, h) = size(src.bounds);
    let (dw, dh) = size(dst);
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
    unsafe {
        StretchDIBits(
            dc,
            dst.left,
            dst.top,
            dw,
            dh,
            0,
            0,
            w,
            h,
            Some(src.pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub(super) fn rack(dc: HDC, board: &Board, client: RECT, frame: &motion::RackFrame) {
    unsafe {
        FillRect(dc, &client, GetSysColorBrush(COLOR_WINDOW));
    }
    for (pose, item) in frame.cards.iter().zip(&board.items[board.visible()]) {
        let (w, h) = board.card_size(item);
        let (s, c) = pose.angle.sin_cos();
        let scale = board.scale();
        let transform = XFORM {
            eM11: (c * scale) as f32,
            eM12: (s * scale) as f32,
            eM21: (-s * scale) as f32,
            eM22: (c * scale) as f32,
            eDx: (pose.x * scale) as f32,
            eDy: (pose.y * scale) as f32,
        };
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                continue;
            }
            SetGraphicsMode(dc, GM_ADVANCED);
            let _ = SetWorldTransform(dc, &transform);
            image(
                dc,
                &item.thumb,
                rect(
                    -(w.round() as i32) / 2,
                    motion::OFFSET as i32,
                    w.round() as i32,
                    h.round() as i32,
                ),
            );
            let _ = RestoreDC(dc, saved);
        }
    }
}
