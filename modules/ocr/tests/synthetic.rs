use std::{ptr, slice, time::Instant};
use upchirp_ocr::recognize;
use windows::{
    Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, E_INVALIDARG, ERROR_NOT_SUPPORTED},
        Graphics::Gdi::*,
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    },
    core::w,
};

const W: u32 = 720;
const H: u32 = 128;
const EN: &str = "en-US";
const ZH: &str = "zh-Hans-CN";
const DEV: &[(&str, i32, bool, &str)] = &[
    (EN, 44, false, "Hello Windows 2026"),
    (ZH, 44, false, "你好世界截图识别"),
    (ZH, 44, false, "中文 Windows 2026"),
    (ZH, 12, false, "截图已保存，共 12 张。"),
    (ZH, 14, true, "文件名：测试 2026.png"),
    (EN, 14, false, "Open file  Ctrl + O"),
    (EN, 16, true, "Save as\nNew folder"),
    (ZH, 16, false, "编辑 Edit 100%"),
    (ZH, 18, true, "是否删除？剩余 3 项。"),
    (EN, 12, true, "Settings 2026"),
];
const HOLDOUT: &[(&str, i32, bool, &str)] = &[
    (ZH, 12, true, "已复制到剪贴板。"),
    (EN, 13, false, "Capture window"),
    (ZH, 14, false, "版本 3.2，更新于 10:30"),
    (EN, 15, true, "Undo  Ctrl + Z"),
    (ZH, 16, true, "导出 PNG 800 x 600"),
    (ZH, 18, false, "关闭窗口\n取消操作"),
    (EN, 20, false, "Image size\n1920 x 1080"),
    (ZH, 36, true, "本地文件共 28 个！"),
];

fn render(text: &str, px: i32, dark: bool) -> Vec<u8> {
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
            -px,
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
        for (row, line) in text.lines().enumerate() {
            let y = 12 + row as i32 * (px + 10);
            assert!(TextOutW(dc, 24, y, &line.encode_utf16().collect::<Vec<_>>()).as_bool());
        }
        assert!(GdiFlush().as_bool());
        let mut pixels = slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
        for p in pixels.as_chunks_mut::<4>().0 {
            if dark {
                for v in &mut p[..3] {
                    *v = !*v;
                }
            }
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
#[ignore = "requires unpackaged Windows with en-US OCR"]
fn interface() {
    assert_eq!(
        unsafe { GetCurrentPackageFullName(&mut 0, None) },
        APPMODEL_ERROR_NO_PACKAGE
    );
    let pixels = render("Hello Windows 2026", 44, false);
    std::thread::scope(|scope| {
        let pixels = &pixels;
        for tag in ["", "und"] {
            let error = scope
                .spawn(move || recognize(W, H, pixels, tag))
                .join()
                .unwrap()
                .unwrap_err();
            assert_eq!(error.code(), ERROR_NOT_SUPPORTED.to_hresult());
        }
    });
    let wide = vec![0; 65536 * 4];
    assert_eq!(
        recognize(65536, 1, &wide, EN).unwrap_err().code(),
        E_INVALIDARG
    );
    let result = recognize(W, H, &pixels, EN).unwrap();
    assert_eq!(result.lines.len(), 1);
    let line = &result.lines[0];
    assert_eq!(line.text, result.text);
    assert!(!line.words.is_empty());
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
}

fn edits(expected: &str, actual: &str) -> usize {
    let mut row: Vec<_> = (0..=actual.chars().count()).collect();
    for (i, a) in expected.chars().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, b) in actual.chars().enumerate() {
            let cost = (row[j].min(row[j + 1]) + 1).min(diagonal + usize::from(a != b));
            diagonal = row[j + 1];
            row[j + 1] = cost;
        }
    }
    *row.last().unwrap()
}

#[test]
fn whitespace_counts() {
    assert_eq!(edits("中 A B\n文", "中AB文"), 3);
    assert_eq!(edits("识别", "识另刂"), 2);
    assert_eq!(edits("A B\n", "A B\n"), 0);
}

#[test]
#[ignore = "full text evaluation with en-US and zh-Hans-CN OCR"]
fn accuracy() {
    let mut failures = Vec::new();
    for (name, samples) in [("dev", DEV), ("holdout", HOLDOUT)] {
        let mut counts = [(0, 0, 0); 3];
        let mut elapsed = 0;
        let compact = |s: &str| s.split_whitespace().collect::<String>();
        for &(tag, px, dark, expected) in samples {
            let pixels = render(expected, px, dark);
            let start = Instant::now();
            let result = recognize(W, H, &pixels, tag).unwrap();
            let us = start.elapsed().as_micros();
            let plain = result.plain_text();
            let text = &result.text;
            let compact_expected = compact(expected);
            let diagnostic = compact(text);
            let pairs = [
                (expected, text.as_str()),
                (expected, plain.as_str()),
                (compact_expected.as_str(), diagnostic.as_str()),
            ];
            let distances = pairs.map(|(reference, actual)| edits(reference, actual));
            println!(
                "{name} {tag} {px}px dark={dark} {expected:?} => raw={text:?} plain={plain:?} diagnostic={diagnostic:?} edits={distances:?} {us}us"
            );
            for (i, (reference, actual)) in pairs.into_iter().enumerate() {
                counts[i].0 += usize::from(reference == actual);
                counts[i].1 += distances[i];
                counts[i].2 += reference.chars().count();
            }
            if text != expected || plain != expected {
                failures.push((expected, result.text, plain));
            }
            elapsed += us;
        }
        for (label, (exact, errors, chars)) in
            ["raw", "plain", "diagnostic"].into_iter().zip(counts)
        {
            println!(
                "{name} {label} exact={exact}/{} CER={errors}/{chars} ({:.2}%) OCR={elapsed}us",
                samples.len(),
                errors as f64 * 100. / chars as f64
            );
        }
    }
    assert!(failures.is_empty(), "full text mismatches: {failures:?}");
}

#[path = "synthetic/interpolation.rs"]
mod interpolation;
