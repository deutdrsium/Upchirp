use std::{ptr, slice, time::Instant};
use upchirp_ocr::recognize;
use windows::{
    Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_NOT_SUPPORTED},
        Graphics::Gdi::*,
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    },
    core::w,
};

const W: u32 = 720;
const H: u32 = 128;

fn render(text: &str) -> Vec<u8> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: W as i32,
            biHeight: -(H as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let mut data = ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut data, None, 0).unwrap();
        let font = CreateFontW(
            -44,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei"),
        );
        assert!(!font.is_invalid());
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font.into());
        let len = (W * H * 4) as usize;
        ptr::write_bytes(data.cast::<u8>(), 255, len);
        assert!(TextOutW(dc, 24, 12, &text.encode_utf16().collect::<Vec<_>>()).as_bool());
        assert!(GdiFlush().as_bool());
        let mut pixels = slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
        for p in pixels.chunks_exact_mut(4) {
            p[3] = 0;
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        DeleteObject(font.into()).unwrap();
        DeleteObject(bitmap.into()).unwrap();
        DeleteDC(dc).unwrap();
        pixels
    }
}

#[test]
#[ignore = "requires unpackaged Windows with en-US and zh-Hans-CN OCR"]
fn synthetic() {
    let status = unsafe { GetCurrentPackageFullName(&mut 0, None) };
    assert_eq!(status, APPMODEL_ERROR_NO_PACKAGE);
    println!("package status {}", status.0);
    for (tag, expected) in [
        ("en-US", "Hello Windows 2026"),
        ("zh-Hans-CN", "你好世界截图识别"),
        ("zh-Hans-CN", "中文 Windows 2026"),
    ] {
        let pixels = render(expected);
        let mut times = Vec::new();
        for i in 0..6 {
            let start = Instant::now();
            let result = recognize(W, H, &pixels, tag).unwrap();
            times.push(start.elapsed().as_micros());
            if i == 0 {
                println!(
                    "{expected:?} => {:?}, {} lines, {} words",
                    result.text,
                    result.lines.len(),
                    result.lines.iter().map(|l| l.words.len()).sum::<usize>()
                );
            }
            assert_eq!(result.lines.len(), 1);
            let line = &result.lines[0];
            let bounds = line.bounds.unwrap();
            assert!(bounds.Y < 64. && bounds.X < 60.);
            for word in &line.words {
                let r = word.bounds;
                assert!(
                    r.Width > 0.
                        && r.Height > 0.
                        && r.X >= bounds.X
                        && r.Y >= bounds.Y
                        && r.X + r.Width <= bounds.X + bounds.Width
                        && r.Y + r.Height <= bounds.Y + bounds.Height
                );
            }
            let compact = result.text.replace(' ', "");
            if expected == "你好世界截图识别" {
                assert!(compact.starts_with("你好世界截图识"));
            } else {
                assert_eq!(compact, expected.replace(' ', ""));
            }
        }
        println!("us {times:?}");
    }
    let error = recognize(W, H, &render("Hello"), "und").unwrap_err();
    assert_eq!(error.code(), ERROR_NOT_SUPPORTED.to_hresult());
}
