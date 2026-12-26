use super::*;
use windows::Win32::System::Com::*;

#[test]
fn review_redact_hit_order() -> Result<()> {
    let screens = [-64, 0].map(|left| Image {
        bounds: RECT {
            left,
            right: left + 64,
            ..B
        },
        pixels: vec![121; 64 * 64 * 4],
    });
    let mut e = Editor::new(output::crop(&screens, B)?, VK_8)?;
    let p = |x, y| POINT { x, y };
    e.begin(p(-8, 20))?;
    e.finish(p(7, 35))?;
    e.key(VK_9, false, false)?;
    e.begin(p(-16, 16))?;
    e.finish(p(15, 39))?;
    let pixel = |pixels: &[u8], x: usize| pixels[4 * (128 * 12 + x)];
    assert_eq!(pixel(&e.doc.export()?, 64), 0);
    e.key(VK_0, false, false)?;
    e.begin(p(0, 24))?;
    e.update(p(32, 24))?;
    e.key(VK_ESCAPE, false, false)?;
    assert_eq!(pixel(&e.doc.export()?, 64), 0);
    e.begin(p(0, 24))?;
    e.finish(p(32, 24))?;
    let out = final_image(Some(&e), &screens, B)?;
    assert_eq!((pixel(&out.pixels, 64), pixel(&out.pixels, 96)), (121, 0));
    e.key(VK_Z, true, false)?;
    assert_eq!(pixel(&e.doc.export()?, 64), 0);
    e.key(VK_Y, true, false)?;
    assert_eq!(e.doc.export()?, out.pixels);
    Ok(())
}

#[test]
fn grouped_hit_order_and_delete() -> Result<()> {
    let mut e = Editor::new(sample(), VK_0)?;
    for key in [VK_8, VK_3, VK_9, VK_8, VK_5, VK_9] {
        e.key(key, false, false)?;
        e.begin(A)?;
        e.finish(Z)?;
    }
    e.key(VK_0, false, false)?;
    for index in [3, 0, 2, 0, 1, 0] {
        e.begin(POINT { x: -14, y: 35 })?;
        assert_eq!(e.selected, Some(index));
        e.key(VK_ESCAPE, false, false)?;
        let mut remaining = e.doc.marks().to_vec();
        remaining.remove(index);
        e.key(VK_DELETE, false, false)?;
        assert_eq!(e.doc.marks(), remaining);
    }
    Ok(())
}

#[test]
fn review_hidden_outputs() -> Result<()> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            128,
            64,
            None,
            None,
            None,
            None,
        )?
    };
    let screens = vec![
        Image {
            bounds: RECT { right: 0, ..B },
            pixels: vec![17; 64 * 64 * 4],
        },
        Image {
            bounds: RECT { left: 0, ..B },
            pixels: vec![199; 64 * 64 * 4],
        },
    ];
    let view = view::View::new(hwnd, B, &screens)?;
    let mut e = Editor::new(output::crop(&screens, B)?, VK_9)?;
    e.begin(A)?;
    e.finish(Z)?;
    e.key(VK_8, false, false)?;
    e.begin(POINT { x: -10, y: 20 })?;
    e.finish(POINT { x: 10, y: 40 })?;
    e.ink = Rgb(13, 47, 93);
    e.begin(POINT { x: -32, y: 20 })?;
    e.finish(POINT { x: -25, y: 40 })?;
    let mut s = Shot {
        motion: false,
        settling: None,
        pressed: None,
        editor: Some(e),
        #[cfg(feature = "ocr")]
        review: None,
        screens,
        bounds: B,
        view,
        drag: None,
        windows: vec![RECT { right: 0, ..B }],
        picking: false,
        alt: false,
        selected: Some(B),
    };
    for message in [WM_SYSKEYDOWN, WM_SYSKEYUP] {
        s.alt_key(
            &MSG {
                hwnd,
                message,
                wParam: WPARAM(VK_MENU.0 as usize),
                pt: A,
                ..Default::default()
            },
            || true,
        );
    }
    s.pick(hwnd, A);
    assert!(!s.picking);
    assert_eq!(s.selected, Some(B));
    s.redraw()?;
    let expected = s.final_image()?;
    for x in 54..=74 {
        let i = 4 * (128 * 12 + x);
        assert_eq!(&expected.pixels[i..i + 4], &[0, 0, 0, 255]);
    }
    let actions = [
        Action::Copy,
        Action::Save,
        Action::Pin,
        Action::Hang,
        Action::Ocr,
    ];
    let mut delivered = 0;
    for a in actions.into_iter().filter(controls::available) {
        s.deliver(a, |action, mut image| {
            assert_eq!(action, a);
            assert_eq!(image.bounds, B);
            assert_eq!(image.pixels, expected.pixels);
            delivered += 1;
            if action == Action::Save {
                let bytes = output::encoded_pixels(&mut image);
                let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
                    .read_info()
                    .unwrap();
                let mut rgba = vec![0; image.pixels.len()];
                let info = reader.next_frame(&mut rgba).unwrap();
                assert_eq!((info.width, info.height), (128, 64));
                for (actual, [b, g, r, _]) in rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.pixels.as_chunks::<4>().0)
                {
                    assert_eq!(*actual, [*r, *g, *b, 255]);
                }
                for (x, pixel) in [
                    (0, [17, 17, 17, 255]),
                    (34, [13, 47, 93, 255]),
                    (54, [0, 0, 0, 255]),
                    (64, [0, 0, 0, 255]),
                    (74, [0, 0, 0, 255]),
                    (127, [199, 199, 199, 255]),
                ] {
                    let i = 4 * (128 * 12 + x);
                    assert_eq!(&rgba[i..i + 4], &pixel);
                }
            }
            Ok(())
        })?;
    }
    assert_eq!(
        delivered,
        2 + 2 * usize::from(cfg!(feature = "pin")) + usize::from(cfg!(feature = "ocr"))
    );
    #[cfg(feature = "ocr")]
    {
        s.review = Some(ocr::Review::new(hwnd, expected)?);
    }
    s.selected = Some(RECT { left: -20, ..B });
    #[cfg(feature = "ocr")]
    {
        let mut shot = Some(s);
        assert!(!ocr::handle(hwnd, &mut shot, &mut None, &MSG::default()));
        s = shot.unwrap();
        assert!(s.review.is_none());
    }
    assert!(s.redraw().is_err());
    for a in actions.into_iter().filter(controls::available) {
        assert!(s.deliver(a, |_, _| -> Result<()> { panic!() }).is_err());
    }
    drop(s);
    unsafe {
        DestroyWindow(hwnd)?;
    }
    Ok(())
}

#[test]
fn review_sparse_pen_hit() -> Result<()> {
    let mut e = Editor::new(sample(), VK_5)?;
    e.begin(POINT { x: -40, y: 30 })?;
    e.finish(POINT { x: 40, y: 30 })?;
    e.key(VK_0, false, false)?;
    e.begin(POINT { x: 0, y: 30 })?;
    assert_eq!(e.selected, Some(0));
    let before = e.doc.marks()[0].clone();
    e.finish(POINT { x: -12, y: 42 })?;
    assert_eq!(e.doc.marks(), [before.translated(-12, 12)?]);
    e.begin(POINT { x: -12, y: 30 })?;
    assert_eq!(e.selected, None);
    e.begin(POINT { x: 40, y: 42 })?;
    assert_eq!(e.selected, None);
    e.begin(POINT { x: -12, y: 42 })?;
    e.key(VK_ESCAPE, false, false)?;
    e.key(VK_DELETE, false, false)?;
    assert!(e.doc.marks().is_empty());
    e.key(VK_Z, true, false)?;
    assert_eq!(e.doc.marks(), [before.translated(-12, 12)?]);
    e.key(VK_Y, true, false)?;
    assert!(e.doc.marks().is_empty());
    Ok(())
}

#[test]
fn stroke_width_and_degenerate_segments() {
    let s = Stroke {
        color: Rgb(0, 0, 0),
        width: 24.,
    };
    let p = |x, y| POINT { x, y };
    let a = Sample {
        at: p(10, 10),
        pressure: None,
    };
    let b = Sample {
        at: p(90, 10),
        pressure: None,
    };
    for path in [vec![a], vec![a, a]] {
        let dot = Mark::Pen(path, s);
        assert!(hit(&dot, p(10, 21)));
        assert!(!hit(&dot, p(20, 20)));
    }
    for mark in [
        Mark::Pen(vec![a, a, b], s),
        Mark::Highlight(vec![a.at, b.at], s),
    ] {
        assert!(hit(&mark, p(50, 21)));
        assert!(!hit(&mark, p(50, 24)));
        assert!(!hit(&mark, p(105, 10)));
    }
}

const B: RECT = RECT {
    left: -64,
    top: 12,
    right: 64,
    bottom: 76,
};
const A: POINT = POINT { x: -62, y: 13 };
const Z: POINT = POINT { x: 35, y: 58 };
fn sample() -> Image {
    Image {
        bounds: B,
        pixels: vec![121; 128 * 64 * 4],
    }
}

pub(crate) fn shared_outputs(hwnd: HWND, s: &mut Shot) -> Result<()> {
    let click = |s: &mut Shot, a| {
        handle(
            s,
            &MSG {
                hwnd,
                message: WM_LBUTTONUP,
                ..Default::default()
            },
            Some(a),
        )
    };
    #[cfg(feature = "ocr")]
    {
        s.review = Some(ocr::Review::new(hwnd, s.final_image()?)?);
    }
    assert!(click(s, Action::Line)?);
    #[cfg(feature = "ocr")]
    assert!(s.review.is_none());
    assert!(click(s, Action::Color(2))?);
    assert!(click(s, Action::Width(2))?);
    assert!(click(s, Action::Redact)?);
    assert_eq!(s.view.ui.color, 4);
    assert!(click(s, Action::Color(3))?);
    assert!(click(s, Action::Mosaic)?);
    assert!(click(s, Action::Width(0))?);
    let e = s.editor.as_mut().unwrap();
    for (key, a, width, color) in [
        (VK_3, Action::Line, 2, 2),
        (VK_9, Action::Mosaic, 0, 0),
        (VK_8, Action::Redact, 1, 3),
    ] {
        assert_eq!(tool_key(a), Some(key));
        assert!(e.key(key, false, false)?);
        e.sync(&mut s.view.ui, None);
        assert_eq!(
            (s.view.ui.active, s.view.ui.width, s.view.ui.color),
            (Some(a), width, color)
        );
    }
    e.begin(POINT { x: -12, y: 4 })?;
    assert!(
        s.deliver(Action::Copy, |_, _| -> Result<()> { panic!() })
            .is_err()
    );
    let e = s.editor.as_mut().unwrap();
    e.finish(POINT { x: 10, y: 20 })?;
    e.sync(&mut s.view.ui, None);
    assert!(click(s, Action::Undo)?);
    assert_eq!(s.final_image()?.pixels[4 * (32 * 8 + 8)], 70);
    s.editor.as_mut().unwrap().key(VK_Y, true, false)?;
    s.redraw()?;
    let expected = s.final_image()?;
    let opaque = (s.view.ui.palette()[3] | 0xff000000).to_le_bytes();
    let i = 4 * (32 * 8 + 8);
    assert_eq!(&expected.pixels[i..i + 4], &opaque);
    for corner in [0, 31, 992, 1023] {
        assert_eq!(&expected.pixels[corner * 4..corner * 4 + 3], &[70; 3]);
    }
    for a in [
        Action::Copy,
        Action::Save,
        Action::Pin,
        Action::Ocr,
        Action::Hang,
    ]
    .into_iter()
    .filter(controls::available)
    {
        s.deliver(a, |action, image| {
            assert_eq!(action, a);
            assert_eq!(image.pixels, expected.pixels);
            assert_eq!(image.bounds, s.bounds);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn keyboard_tools_commit_once_and_share_flat_output() -> Result<()> {
    let screens = [sample()];
    let image = final_image(None, &screens, B)?;
    let mut e = Editor::new(image, VK_0)?;
    for (i, key) in [VK_1, VK_2, VK_3, VK_4, VK_5, VK_6, VK_7, VK_8, VK_9]
        .into_iter()
        .enumerate()
    {
        assert!(e.key(key, false, false)?);
        e.begin(A)?;
        for x in -60..30 {
            e.update(POINT { x, y: 40 })?;
        }
        assert_eq!(e.doc.marks().len(), i);
        assert!(final_image(Some(&e), &screens, B).is_err());
        e.finish(Z)?;
        if key == VK_6 {
            for u in "啁啾🐦".encode_utf16() {
                e.character(u);
            }
            e.key(VK_BACK, false, false)?;
            e.key(VK_RETURN, false, false)?;
            assert!(matches!(&e.doc.marks()[i], Mark::Text{text,..} if text=="啁啾"));
        }
        assert_eq!(e.doc.marks().len(), i + 1);
        if key == VK_5 {
            assert!(matches!(&e.doc.marks()[i],Mark::Pen(v,_) if v.len()==92));
        }
        e.key(VK_Z, true, false)?;
        assert_eq!(e.doc.marks().len(), i);
        e.key(VK_Y, true, false)?;
    }
    for (key, ctrl) in [
        (VK_P, false),
        (VK_O, false),
        (VK_C, true),
        (VK_S, true),
        (VK_RETURN, false),
    ] {
        assert!(!e.key(key, ctrl, false)?);
    }
    for (key, ctrl) in [(VK_W, false), (VK_A, true), (VK_R, true)] {
        assert!(e.key(key, ctrl, false)?);
    }
    let out = final_image(Some(&e), &screens, B)?;
    assert_eq!(out.bounds, B);
    assert_eq!(out.pixels, e.doc.preview(None)?);
    for y in 1..=46 {
        for x in 2..=99 {
            let i = 4 * (128 * y + x);
            assert_eq!(&out.pixels[i..i + 4], &[0, 0, 0, 255]);
        }
    }
    assert_eq!(screens[0].pixels, sample().pixels);
    assert!(final_image(Some(&e), &screens, RECT { right: 63, ..B }).is_err());
    CANCEL.set(true);
    let aborted = final_image(Some(&e), &screens, B);
    CANCEL.set(false);
    assert!(aborted.is_err());
    Ok(())
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

#[test]
fn preview_and_export_sessions_on_one_thread() -> Result<()> {
    for _ in 0..3 {
        preview_is_clipped_at_virtual_desktop_offset()?;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _apt = Apartment;
        keyboard_tools_commit_once_and_share_flat_output()?;
    }
    Ok(())
}

#[test]
fn preview_is_clipped_at_virtual_desktop_offset() -> Result<()> {
    use windows::Win32::Graphics::{Direct2D::*, Imaging::*};
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _apt = Apartment;
    let mut e = Editor::new(sample(), VK_8)?;
    e.begin(A)?;
    e.update(POINT { x: 180, y: 140 })?;
    let desktop = RECT {
        left: -72,
        top: 0,
        right: 88,
        bottom: 96,
    };
    let mut pixels = vec![0; 160 * 96 * 4];
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = wic.CreateBitmap(
            160,
            96,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = factory.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        rt.BeginDraw();
        rt.Clear(None);
        assert!(e.draw(&rt, desktop, None).is_err());
        e.draw(&rt, desktop, Some(B))?;
        rt.EndDraw(None, None)?;
        bitmap.CopyPixels(std::ptr::null(), 640, &mut pixels)?;
    }
    e.finish(POINT { x: 180, y: 140 })?;
    let image = final_image(Some(&e), &[], B)?;
    for y in 0..96 {
        for x in 0..160 {
            let offset = 4 * (y * 160 + x);
            let expected = if (8..136).contains(&x) && (12..76).contains(&y) {
                let i = 4 * ((y - 12) * 128 + x - 8);
                &image.pixels[i..i + 4]
            } else {
                &[0u8; 4]
            };
            assert_eq!(&pixels[offset..offset + 4], expected);
        }
    }
    Ok(())
}

#[test]
fn edit_cancel_drag_delete_redo() -> Result<()> {
    let mut e = Editor::new(sample(), VK_6)?;
    e.begin(A)?;
    e.finish(Z)?;
    e.character('文' as u16);
    e.key(VK_RETURN, false, false)?;
    e.key(VK_F2, false, false)?;
    e.character('字' as u16);
    e.key(VK_RETURN, false, false)?;
    e.key(VK_OEM_PLUS, false, false)?;
    assert!(matches!(&e.doc.marks()[0],Mark::Text{text,size,..} if text=="文字" && *size==25.));
    e.key(VK_0, false, false)?;
    let before = e.doc.marks()[0].clone();
    e.begin(A)?;
    e.update(Z)?;
    e.key(VK_ESCAPE, false, false)?;
    assert_eq!(e.doc.marks(), std::slice::from_ref(&before));
    e.begin(A)?;
    e.finish(POINT { x: -60, y: 15 })?;
    e.key(VK_RIGHT, false, true)?;
    assert_eq!(e.doc.marks(), [before.translated(12, 2)?]);
    e.key(VK_DELETE, false, false)?;
    assert!(e.doc.marks().is_empty());
    e.key(VK_Z, true, false)?;
    assert_eq!(e.doc.marks(), [before.translated(12, 2)?]);
    e.key(VK_Z, true, true)?;
    assert!(e.doc.marks().is_empty());
    for (key, ctrl) in [(VK_W, false), (VK_A, true), (VK_R, true)] {
        assert!(!e.key(key, ctrl, false)?);
    }
    Ok(())
}
