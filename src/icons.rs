//! Line icons painted by hand on a 16×16 grid: no embedded font has the glyphs.
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Bell,
    Calendar,
    Clipboard,
    Clock,
    Close,
    Convert,
    Download,
    Left,
    Note,
    Page,
    Pin,
    Pulse,
    Right,
    Spark,
    Trash,
}

type Line = &'static [(f32, f32)];
/// Center and radius.
type Circle = (f32, f32, f32);

impl Icon {
    #[rustfmt::skip]
    fn strokes(self) -> (&'static [Line], &'static [Circle]) {
        match self {
            Icon::Bell => (&[
                &[(2.5, 12.0), (13.5, 12.0), (12.0, 9.8), (12.0, 6.5), (10.8, 3.7), (8.0, 2.5), (5.2, 3.7), (4.0, 6.5), (4.0, 9.8), (2.5, 12.0)],
                &[(6.5, 14.0), (9.5, 14.0)],
            ], &[]),
            Icon::Calendar => (&[
                &[(2.0, 3.5), (14.0, 3.5), (14.0, 14.0), (2.0, 14.0), (2.0, 3.5)],
                &[(2.0, 7.0), (14.0, 7.0)],
                &[(5.0, 1.8), (5.0, 4.8)],
                &[(11.0, 1.8), (11.0, 4.8)],
            ], &[]),
            Icon::Clipboard => (&[
                &[(5.5, 3.0), (3.0, 3.0), (3.0, 14.5), (13.0, 14.5), (13.0, 3.0), (10.5, 3.0)],
                &[(5.5, 1.5), (10.5, 1.5), (10.5, 4.5), (5.5, 4.5), (5.5, 1.5)],
            ], &[]),
            Icon::Clock => (&[&[(8.0, 4.5), (8.0, 8.0), (10.8, 9.6)]], &[(8.0, 8.0, 6.3)]),
            Icon::Close => (&[&[(4.0, 4.0), (12.0, 12.0)], &[(12.0, 4.0), (4.0, 12.0)]], &[]),
            Icon::Convert => (&[
                &[(2.0, 5.5), (13.5, 5.5)],
                &[(10.5, 2.5), (13.5, 5.5), (10.5, 8.5)],
                &[(14.0, 11.0), (2.5, 11.0)],
                &[(5.5, 8.0), (2.5, 11.0), (5.5, 14.0)],
            ], &[]),
            Icon::Download => (&[
                &[(8.0, 2.0), (8.0, 10.5)],
                &[(4.5, 7.0), (8.0, 10.5), (11.5, 7.0)],
                &[(2.5, 13.8), (13.5, 13.8)],
            ], &[]),
            Icon::Left => (&[&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]], &[]),
            Icon::Note => (&[&[(6.5, 12.0), (6.5, 3.5), (13.5, 2.0), (13.5, 10.5)]], &[(4.6, 12.0, 1.9), (11.6, 10.5, 1.9)]),
            Icon::Page => (&[
                &[(9.5, 1.8), (3.0, 1.8), (3.0, 14.2), (13.0, 14.2), (13.0, 5.3), (9.5, 1.8), (9.5, 5.3), (13.0, 5.3)],
                &[(5.5, 8.3), (10.5, 8.3)],
                &[(5.5, 11.0), (9.0, 11.0)],
            ], &[]),
            Icon::Pin => (&[
                &[(5.0, 2.0), (11.0, 2.0)],
                &[(6.0, 2.0), (6.0, 7.0), (3.5, 10.0), (12.5, 10.0), (10.0, 7.0), (10.0, 2.0)],
                &[(8.0, 10.0), (8.0, 14.5)],
            ], &[]),
            Icon::Pulse => (&[&[(1.5, 8.5), (4.5, 8.5), (6.5, 3.0), (9.5, 13.5), (11.5, 8.5), (14.5, 8.5)]], &[]),
            Icon::Right => (&[&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]], &[]),
            Icon::Spark => (&[
                &[(7.0, 2.5), (8.4, 7.1), (13.0, 8.5), (8.4, 9.9), (7.0, 14.5), (5.6, 9.9), (1.0, 8.5), (5.6, 7.1), (7.0, 2.5)],
                &[(13.0, 1.5), (13.0, 4.5)],
                &[(11.5, 3.0), (14.5, 3.0)],
            ], &[]),
            Icon::Trash => (&[
                &[(2.5, 4.0), (13.5, 4.0)],
                &[(6.0, 4.0), (6.0, 2.0), (10.0, 2.0), (10.0, 4.0)],
                &[(4.0, 4.0), (4.7, 14.0), (11.3, 14.0), (12.0, 4.0)],
            ], &[]),
        }
    }

    /// Paints the icon in a `size`-point square around `center`.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let scale = size / 16.0;
        let origin = Rect::from_center_size(center, vec2(size, size)).min;
        let at = |(x, y): (f32, f32)| pos2(origin.x + x * scale, origin.y + y * scale);
        let stroke = Stroke::new(1.4 * scale.max(0.85), color);
        let (lines, circles) = self.strokes();
        for line in lines {
            painter.add(Shape::line(line.iter().copied().map(at).collect(), stroke));
        }
        for &(x, y, r) in circles {
            painter.circle_stroke(at((x, y)), r * scale, stroke);
        }
    }
}
