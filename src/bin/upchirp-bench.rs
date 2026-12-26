use std::time::{Duration, Instant};
use upchirp::{Capture, Method, Monitor, monitors};
use windows::{
    Win32::{Foundation::RECT, System::WinRT::*},
    core::Result,
};

const WAIT: Duration = Duration::from_millis(150);
#[derive(Default)]
struct Stats {
    samples: Vec<[Duration; 3]>,
    timeout: usize,
    errors: usize,
}
fn pair(mut values: Vec<Duration>) -> String {
    if values.is_empty() {
        return "-".into();
    }
    values.sort_unstable();
    let at = |p: usize| values[(values.len() * p).div_ceil(100) - 1].as_micros();
    format!("{}/{}", at(50), at(95))
}
fn observe(m: Monitor) -> Option<Vec<u8>> {
    Capture::open(m, Method::Gdi)
        .ok()?
        .capture(WAIT)
        .ok()??
        .read_region(m.bounds)
        .ok()
}
fn run(m: Monitor, method: Method, deadline: Instant) {
    let b = m.bounds;
    let region = RECT {
        right: b.left + 256,
        bottom: b.top + 256,
        ..b
    };
    let mut session = None;
    for (phase, n) in [("cold", 4), ("hot", 20), ("idle", 4)] {
        let mut stats: [Stats; 3] = Default::default();
        for _ in 0..n {
            if Instant::now() >= deadline {
                break;
            }
            if phase == "cold" {
                session = None;
            }
            if phase == "idle" {
                std::thread::sleep(Duration::from_millis(500));
            }
            let before = observe(m);
            let start = Instant::now();
            if session.is_none() {
                session = match Capture::open(m, method) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        println!("{method:?} open {:?}", e.code());
                        return;
                    }
                }
            }
            let setup = start.elapsed();
            let result = session.as_mut().unwrap().capture(WAIT).and_then(|f| {
                let Some(frame) = f else { return Ok(None) };
                let ready = start.elapsed();
                let read = Instant::now();
                let pixels = frame.read_region(region)?;
                std::hint::black_box(&pixels);
                Ok(Some([setup + frame.submitted, ready, read.elapsed()]))
            });
            let group = match (before, observe(m)) {
                (Some(a), Some(b)) => usize::from(a != b),
                _ => 2,
            };
            let s = &mut stats[group];
            match result {
                Ok(Some(sample)) => s.samples.push(sample),
                Ok(None) => s.timeout += 1,
                Err(e) => {
                    if s.errors == 0 {
                        println!("{method:?} {phase} {:?}", e.code())
                    }
                    s.errors += 1;
                }
            }
        }
        for (label, s) in ["unchanged", "changed", "unknown"].into_iter().zip(stats) {
            if s.samples.len() + s.errors + s.timeout == 0 {
                continue;
            }
            let p = |i: usize| pair(s.samples.iter().map(|a| a[i]).collect());
            println!(
                "{method:?} {phase} {label} {} {} {} {} {} {}",
                s.samples.len(),
                s.timeout,
                s.errors,
                p(0),
                p(1),
                p(2)
            );
        }
    }
}
fn main() -> Result<()> {
    let screens = monitors()?;
    let runtime = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let deadline = Instant::now() + Duration::from_secs(40);
    println!("method phase observed ok timeout error submit_us ready_us read256_us (p50/p95)");
    for m in screens {
        let b = m.bounds;
        println!(
            "({}, {}) {}x{}",
            b.left,
            b.top,
            b.right - b.left,
            b.bottom - b.top
        );
        for method in [Method::Gdi, Method::Duplication, Method::Wgc] {
            if matches!(method, Method::Wgc)
                && let Err(e) = &runtime
            {
                println!("WinRT {:?}", e.code());
                continue;
            }
            if Instant::now() >= deadline {
                println!("{method:?} budget exhausted");
                continue;
            }
            run(m, method, deadline);
        }
    }
    if runtime.is_ok() {
        unsafe { RoUninitialize() }
    }
    Ok(())
}

#[test]
fn nearest_rank() {
    assert_eq!(pair(vec![]), "-");
    assert_eq!(
        pair((1..=20).rev().map(Duration::from_micros).collect()),
        "10/19"
    );
}
