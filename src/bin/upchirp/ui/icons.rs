use super::*;

// Unit square outside a quarter circle. Reflect at each corner for the dim.
pub(super) fn cutout(f: &ID2D1Factory) -> Result<ID2D1PathGeometry> {
    unsafe {
        let point = |x, y| {
            let mut p = D2D1_ELLIPSE::default().point;
            p.X = x;
            p.Y = y;
            p
        };
        let geometry = f.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(0., 0.), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(point(1., 0.));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: point(0.447715, 0.),
            point2: point(0., 0.447715),
            point3: point(0., 1.),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

fn path(
    factory: &ID2D1Factory,
    lines: &[&[(f32, f32)]],
    curves: &[[f32; 8]],
) -> Result<ID2D1PathGeometry> {
    unsafe {
        let point = |x, y| {
            let mut p = D2D1_ELLIPSE::default().point;
            p.X = x;
            p.Y = y;
            p
        };
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        for line in lines {
            let &(x, y) = &line[0];
            sink.BeginFigure(point(x, y), D2D1_FIGURE_BEGIN_HOLLOW);
            for &(x, y) in &line[1..] {
                sink.AddLine(point(x, y));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        for &[x, y, a, b, c, d, u, v] in curves {
            sink.BeginFigure(point(x, y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point(a, b),
                point2: point(c, d),
                point3: point(u, v),
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geometry)
    }
}
// Absolute SVG coordinates in ACTIONS order. The two ellipses are D2D primitives.
pub(super) fn build(f: &ID2D1Factory, t: &Design) -> Result<Vec<ID2D1PathGeometry>> {
    let lines = |l: &[&[(f32, f32)]]| path(f, l, &[]);
    let r = t.radius;
    let a = r + t.arm;
    Ok(vec![
        lines(&[&[(3., 5.), (17., 5.), (17., 15.), (3., 15.), (3., 5.)]])?,
        lines(&[])?,
        lines(&[&[(4., 16.), (16., 4.)]])?,
        lines(&[
            &[(4., 16.), (16., 4.)],
            &[(8.5, 4.), (16., 4.), (16., 11.5)],
        ])?,
        path(
            f,
            &[],
            &[
                [3., 13., 6., 6., 8., 5., 9., 7.],
                [9., 7., 10., 9., 6., 14., 8., 15.],
                [8., 15., 10., 16., 12., 9., 14., 9.],
                [14., 9., 16., 9., 14., 14., 17., 13.],
            ],
        )?,
        lines(&[
            &[
                (6., 11.5),
                (13., 3.5),
                (16.5, 6.5),
                (9.5, 14.5),
                (6., 11.5),
                (3.5, 16.5),
                (7.5, 16.5),
                (9.5, 14.5),
            ],
            &[(12., 17.), (17., 17.)],
        ])?,
        lines(&[
            &[(4., 6.), (4., 4.), (16., 4.), (16., 6.)],
            &[(10., 4.), (10., 16.)],
            &[(7.5, 16.), (12.5, 16.)],
        ])?,
        lines(&[&[(8.6, 7.8), (10.4, 6.5), (10.4, 13.5)]])?,
        lines(&[
            &[(3., 3.), (17., 3.), (17., 17.), (3., 17.), (3., 3.)],
            &[(3., 7.7), (17., 7.7)],
            &[(3., 12.3), (17., 12.3)],
            &[(7.7, 3.), (7.7, 17.)],
            &[(12.3, 3.), (12.3, 17.)],
        ])?,
        lines(&[&[(3., 4.5), (17., 4.5)], &[(3., 15.5), (12., 15.5)]])?,
        path(
            f,
            &[
                &[(7., 4.), (3.5, 7.5), (7., 11.)],
                &[(3.5, 7.5), (12., 7.5)],
                &[(12., 16.), (8., 16.)],
            ],
            &[
                [12., 7.5, 14.35, 7.5, 16.25, 9.4, 16.25, 11.75],
                [16.25, 11.75, 16.25, 14.1, 14.35, 16., 12., 16.],
            ],
        )?,
        lines(&[
            &[(3., 7.), (3., 3.), (7., 3.)],
            &[(13., 3.), (17., 3.), (17., 7.)],
            &[(17., 13.), (17., 17.), (13., 17.)],
            &[(7., 17.), (3., 17.), (3., 13.)],
            &[(7., 7.5), (13., 7.5)],
            &[(10., 7.5), (10., 13.)],
        ])?,
        lines(&[
            &[(7., 3.), (13., 3.)],
            &[
                (8., 3.),
                (8., 8.),
                (5.5, 11.5),
                (14.5, 11.5),
                (12., 8.),
                (12., 3.),
            ],
            &[(10., 11.5), (10., 17.)],
        ])?,
        path(
            f,
            &[
                &[(6., 5.8), (6., 15.8), (14., 15.8), (14., 5.8)],
                &[(6., 8.8), (14., 8.8)],
            ],
            &[[2., 4., 7., 7., 13., 7., 18., 4.]],
        )?,
        lines(&[
            &[(10., 3.), (10., 12.)],
            &[(6.5, 8.5), (10., 12.), (13.5, 8.5)],
            &[(3.5, 13.), (3.5, 17.), (16.5, 17.), (16.5, 13.)],
        ])?,
        lines(&[&[(5., 5.), (15., 15.)], &[(15., 5.), (5., 15.)]])?,
        lines(&[&[(3.5, 10.5), (8., 15.), (16.5, 5.)]])?,
        path(
            f,
            &[&[(0., a), (0., r)], &[(r, 0.), (a, 0.)]],
            &[[0., r, 0., r / 3., r / 3., 0., r, 0.]],
        )?,
    ])
}
