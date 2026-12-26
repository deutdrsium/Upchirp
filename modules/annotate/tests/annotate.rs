use upchirp_annotate::*;
use windows::core::Result;

fn p(x: i32, y: i32) -> POINT {
    POINT { x, y }
}
fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
const RED: Rgb = Rgb(255, 0, 0);
const INK: Stroke = Stroke {
    color: RED,
    width: 3.,
};
fn pixel(v: &[u8], w: usize, x: usize, y: usize) -> &[u8] {
    let i = 4 * (y * w + x);
    &v[i..i + 4]
}

#[test]
fn capture_to_export() -> Result<()> {
    let mut doc = Document::new(r(-80, 20, -16, 52), vec![0; 64 * 32 * 4])?;
    let arrow = Mark::Arrow(doc.to_local(p(-79, 21))?, p(50, 20), INK);
    let screen = doc.preview(Some(&arrow))?;
    doc.add(arrow)?;
    let bgrx = doc.export()?;
    assert_eq!(screen, bgrx);
    assert_eq!(bgrx.len(), 64 * 32 * 4);
    assert_eq!(doc.to_desktop(p(63, 31))?, p(-17, 51));
    assert!(doc.undo());
    assert!(doc.marks().is_empty());
    Ok(())
}

#[test]
fn history_and_source() -> Result<()> {
    let mut doc = Document::new(
        r(0, 0, 2, 2),
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
    )?;
    let original = doc.export()?;
    assert_eq!(
        original,
        [1, 2, 3, 255, 5, 6, 7, 255, 9, 10, 11, 255, 13, 14, 15, 255]
    );
    let first = doc.add(Mark::Redact(r(0, 0, 1, 1), RED))?;
    let moved = doc.marks()[first].translated(1, 1)?;
    let drag = doc.preview_replace(first, &moved)?;
    assert_eq!(pixel(&drag, 2, 0, 0), [1, 2, 3, 255]);
    assert_ne!(drag, doc.export()?);
    doc.move_by(first, 1, 1)?;
    assert_eq!(drag, doc.export()?);
    assert_eq!(pixel(&doc.export()?, 2, 1, 1), [0, 0, 255, 255]);
    doc.replace(first, Mark::Redact(r(0, 0, 1, 2), Rgb(5, 6, 7)))?;
    doc.add(Mark::Mosaic(r(0, 0, 2, 2), 2))?;
    let saved = doc.export()?;
    doc.delete(first)?;
    assert_ne!(saved, doc.export()?);
    assert!(doc.undo());
    assert_eq!(saved, doc.export()?);
    for _ in 0..4 {
        assert!(doc.undo());
    }
    assert!(!doc.undo());
    assert_eq!(doc.export()?, original);
    for _ in 0..4 {
        assert!(doc.redo());
    }
    assert_eq!(doc.export()?, saved);
    doc.move_by(0, -1, 0)?;
    assert!(!doc.redo());
    Ok(())
}

#[test]
fn privacy_seals_before_sampling_and_after_drawing() -> Result<()> {
    let render = |secret: u8| -> Result<Vec<u8>> {
        let mut src = vec![0; 7 * 5 * 4];
        for y in 1..5 {
            src[y * 28..y * 28 + 12].fill(secret);
        }
        let mut doc = Document::new(r(0, 0, 7, 5), src)?;
        doc.add(Mark::Mosaic(r(-10, -2, 20, 9), 4))?;
        doc.add(Mark::Redact(r(-1, 1, 3, 6), Rgb(2, 3, 4)))?;
        doc.add(Mark::Line(p(-20, 3), p(30, 3), INK))?;
        assert_eq!(doc.preview(None)?, doc.export()?);
        doc.export()
    };
    let out = render(255)?;
    assert_eq!(out, render(0)?);
    for y in 1..5 {
        for x in 0..3 {
            assert_eq!(pixel(&out, 7, x, y), [4, 3, 2, 255]);
        }
    }
    assert_eq!(pixel(&out, 7, 3, 3), [0, 0, 255, 255]);
    assert_ne!(pixel(&out, 7, 1, 0), [4, 3, 2, 255]);
    Ok(())
}

#[test]
fn mosaic_clips_partial_blocks() -> Result<()> {
    let mut doc = Document::new(
        r(0, 0, 4, 1),
        (0..4).flat_map(|i| [i * 10, 0, 0, 0]).collect(),
    )?;
    doc.add(Mark::Mosaic(r(1, -2, 10, 12), 2))?;
    assert_eq!(
        doc.export()?,
        [0, 0, 0, 255, 15, 0, 0, 255, 15, 0, 0, 255, 30, 0, 0, 255]
    );
    Ok(())
}

#[test]
fn native_shapes_and_chinese_text_are_clipped() -> Result<()> {
    let doc = Document::new(r(0, 0, 80, 40), vec![0; 80 * 40 * 4])?;
    let bounds = r(-2, -1, 64, 35);
    for mark in [
        Mark::Rectangle(bounds, INK),
        Mark::Ellipse(bounds, INK),
        Mark::Text {
            bounds,
            text: "啁啾".into(),
            size: 24.,
            color: RED,
        },
    ] {
        let out = doc.preview(Some(&mark))?;
        assert!(out.as_chunks::<4>().0.iter().filter(|v| v[2] > 100).count() > 50);
        for y in 0..40 {
            for x in 0..80 {
                if x >= 64 || y >= 35 {
                    assert_eq!(pixel(&out, 80, x, y), [0, 0, 0, 255]);
                }
            }
        }
    }
    let line = doc.preview(Some(&Mark::Line(p(2, 20), p(60, 20), INK)))?;
    let arrow = doc.preview(Some(&Mark::Arrow(p(2, 20), p(60, 20), INK)))?;
    assert_ne!(line, arrow);
    assert_eq!(pixel(&arrow, 80, 30, 20), [0, 0, 255, 255]);
    Ok(())
}

#[test]
fn pressure_and_highlight_opacity() -> Result<()> {
    let doc = Document::new(r(0, 0, 40, 20), vec![0; 40 * 20 * 4])?;
    let s = Stroke {
        width: 10.,
        color: RED,
    };
    let highlight = doc.preview(Some(&Mark::Highlight(
        vec![p(1, 10), p(30, 10), p(15, 10)],
        s,
    )))?;
    for x in [5, 18, 25] {
        assert!((100..=104).contains(&pixel(&highlight, 40, x, 10)[2]));
    }
    let sample = |x, pressure| Sample {
        at: p(x, 10),
        pressure,
    };
    let pen = doc.preview(Some(&Mark::Pen(
        vec![
            sample(4, Some(0.2)),
            sample(15, Some(0.2)),
            sample(30, None),
        ],
        s,
    )))?;
    assert_eq!(pixel(&pen, 40, 8, 13)[2], 0);
    assert_eq!(pixel(&pen, 40, 30, 13)[2], 255);
    Ok(())
}

#[test]
fn invalid_input_cannot_change_history() -> Result<()> {
    assert!(Document::new(r(0, 0, 2, 2), vec![0; 15]).is_err());
    assert!(Document::new(r(1, 1, 1, 2), vec![]).is_err());
    let mut doc = Document::new(r(0, 0, 1, 1), vec![0; 4])?;
    assert!(doc.add(Mark::Mosaic(r(0, 0, 1, 1), 0)).is_err());
    assert!(
        doc.add(Mark::Pen(
            vec![Sample {
                at: p(0, 0),
                pressure: Some(f32::NAN)
            }],
            INK
        ))
        .is_err()
    );
    assert!(doc.delete(0).is_err());
    assert!(!doc.undo());
    doc.add(Mark::Redact(r(0, 0, 1, 1), RED))?;
    assert!(doc.move_by(0, i32::MAX, 0).is_err());
    assert!(doc.undo());
    assert!(doc.marks().is_empty());
    Ok(())
}
