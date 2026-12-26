use super::*;

#[path = "perch.rs"]
mod perch;
#[allow(unused_imports)]
pub(super) use perch::Rack;

// Temporary contract until pin::motion lands.
#[allow(dead_code)]
pub(super) enum Phase {
    Landing,
    Perched,
    Leaving,
}

pub(super) struct CardPose {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub phase: Phase,
    pub progress: f64,
}

pub(super) struct RackFrame {
    pub nodes: [(f64, f64); 97],
    pub cards: Vec<CardPose>,
}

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

pub(super) fn rack(dc: HDC, board: &Board, client: RECT) {
    unsafe {
        FillRect(dc, &client, GetSysColorBrush(COLOR_WINDOW));
    }
    let slot = board.slot_width(client);
    for (i, item) in board.items[..board.count].iter().enumerate() {
        let (w, h) = size(item.thumb.bounds);
        let dw = w.min(slot);
        let dh = (h * dw / w).max(1);
        image(
            dc,
            &item.thumb,
            rect(
                i as i32 * slot + (slot - dw) / 2,
                (client.bottom - dh) / 2,
                dw,
                dh,
            ),
        );
    }
}
