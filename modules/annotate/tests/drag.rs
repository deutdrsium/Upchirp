use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Instant,
};
use upchirp_annotate::*;
use windows::Win32::{
    Graphics::{Direct2D::*, Imaging::*},
    System::Com::*,
};
use windows::core::Result;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
fn target(w: u32, h: u32) -> Result<(IWICBitmap, ID2D1RenderTarget)> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap =
            wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = factory.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        Ok((bitmap, rt))
    }
}
#[test]
fn cached_matches_flat() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }
    let _apt = Apartment;
    let (bitmap, rt) = target(64, 48)?;
    let mut doc = Document::new(
        RECT {
            left: -30,
            top: 0,
            right: 34,
            bottom: 48,
        },
        vec![60; 64 * 48 * 4],
    )?;
    let ink = Stroke {
        width: 3.,
        color: Rgb(240, 16, 25),
    };
    let a = POINT { x: -4, y: 2 };
    let b = POINT { x: 50, y: 30 };
    let r = RECT {
        left: 2,
        top: 2,
        right: 19,
        bottom: 40,
    };
    let mut pixels = vec![0; 64 * 48 * 4];
    let mut check = |doc: &mut Document, draft: Option<(usize, &Mark)>| -> Result<()> {
        unsafe {
            rt.BeginDraw();
            doc.draw_preview(&rt, POINT::default(), draft)?;
            rt.EndDraw(None, None)?;
            bitmap.CopyPixels(std::ptr::null(), 256, &mut pixels)?;
        }
        let flat = match draft {
            Some((i, m)) if i < doc.marks().len() => doc.preview_replace(i, m)?,
            _ => doc.preview(draft.map(|(_, m)| m))?,
        };
        assert!(
            pixels == flat,
            "mismatch {draft:?} first={:?}",
            pixels.iter().zip(flat.iter()).position(|(x, y)| x != y)
        );
        Ok(())
    };
    for m in [
        Mark::Redact(r, Rgb(0, 1, 2)),
        Mark::Arrow(a, b, ink),
        Mark::Rectangle(r, ink),
        Mark::Ellipse(r, ink),
        Mark::Highlight(vec![a, b], ink),
        Mark::Pen(
            vec![Sample {
                at: b,
                pressure: None,
            }],
            ink,
        ),
        Mark::Text {
            bounds: r,
            text: "啾".into(),
            size: 12.,
            color: ink.color,
        },
        Mark::Mosaic(r, 5),
        Mark::Redact(r, Rgb(15, 0, 0)),
    ] {
        let i = doc.marks().len();
        check(&mut doc, Some((i, &m)))?;
        doc.add(m)?;
        check(&mut doc, None)?;
        assert!(doc.undo());
        check(&mut doc, None)?;
        assert!(doc.redo());
        check(&mut doc, None)?;
        check(&mut doc, Some((0, &Mark::Line(a, b, ink))))?;
    }
    Ok(())
}

struct Count;
static CALLS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOC: Count = Count;
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        BYTES.fetch_add(l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcessHandleCount(process: isize, count: *mut u32) -> i32;
}
fn handles() -> u32 {
    let mut n = 0;
    assert_ne!(unsafe { GetProcessHandleCount(-1, &mut n) }, 0);
    n
}

#[test]
#[ignore = "synthetic release timing, run alone"]
fn drag() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }
    let _apt = Apartment;
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        let (_bitmap, rt) = target(w as u32, h as u32)?;
        let mut doc = Document::new(
            RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            vec![90; (w * h * 4) as usize],
        )?;
        let ink = Stroke {
            width: 4.,
            color: Rgb(220, 33, 45),
        };
        doc.add(Mark::Line(POINT { x: 0, y: 0 }, POINT { x: w, y: h }, ink))?;
        for cached in [false, true] {
            for kind in ["rect", "arrow", "pen"] {
                let mut times = Vec::with_capacity(60);
                let mut pen = Vec::with_capacity(128);
                let mut start = 0;
                for i in 0..65 {
                    let a = POINT { x: 80, y: 80 };
                    let b = POINT {
                        x: w / 2 + i * 5,
                        y: h / 2 + i * 2,
                    };
                    pen.push(Sample {
                        at: b,
                        pressure: None,
                    });
                    let mark = match kind {
                        "rect" => Mark::Rectangle(
                            RECT {
                                left: a.x,
                                top: a.y,
                                right: b.x,
                                bottom: b.y,
                            },
                            ink,
                        ),
                        "arrow" => Mark::Arrow(a, b, ink),
                        _ => Mark::Pen(std::mem::take(&mut pen), ink),
                    };
                    if i == 5 {
                        start = handles();
                        CALLS.store(0, Relaxed);
                        BYTES.store(0, Relaxed);
                    }
                    let now = Instant::now();
                    if cached {
                        unsafe {
                            rt.BeginDraw();
                            doc.draw_preview(&rt, POINT::default(), Some((1, &mark)))?;
                            rt.EndDraw(None, None)?;
                        }
                    } else {
                        drop(std::hint::black_box(doc.preview(Some(&mark))?));
                    }
                    if i >= 5 {
                        times.push(now.elapsed());
                    }
                    if let Mark::Pen(v, _) = mark {
                        pen = v;
                    }
                }
                times.sort_unstable();
                println!(
                    "{w} {kind} cached={cached} p50={:?} p95={:?} Rust alloc/frame={} bytes/frame={} handles={start}->{}",
                    times[29],
                    times[56],
                    CALLS.load(Relaxed) / 60,
                    BYTES.load(Relaxed) / 60,
                    handles()
                );
            }
        }
    }
    for i in 0..=100 {
        if i % 25 == 0 {
            println!("{i} sessions closed, handles={}", handles());
        }
        let (_bitmap, rt) = target(320, 180)?;
        let mut doc = Document::new(
            RECT {
                left: 0,
                top: 0,
                right: 320,
                bottom: 180,
            },
            vec![0; 320 * 180 * 4],
        )?;
        doc.add(Mark::Line(
            POINT::default(),
            POINT { x: 250, y: 80 },
            Stroke {
                width: 2.,
                color: Rgb(0, 0, 0),
            },
        ))?;
        unsafe {
            rt.BeginDraw();
            doc.draw_preview(&rt, POINT::default(), None)?;
            rt.EndDraw(None, None)?;
        }
    }
    Ok(())
}
