use super::*;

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

#[test]
fn preview_is_clipped_at_virtual_desktop_offset() -> Result<()> {
    use windows::Win32::{
        Graphics::{Direct2D::*, Imaging::*},
        System::Com::*,
    };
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
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _apt = Apartment;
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
