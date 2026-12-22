//! Line icons painted by hand on a 16×16 grid: no embedded font has the glyphs.
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Pin,
}

type Line = &'static [(f32, f32)];

impl Icon {
    fn strokes(self) -> &'static [Line] {
        match self {
            Icon::Pin => &[
                &[(5.0, 2.0), (11.0, 2.0)],
                &[
                    (6.0, 2.0),
                    (6.0, 7.0),
                    (3.5, 10.0),
                    (12.5, 10.0),
                    (10.0, 7.0),
                    (10.0, 2.0),
                ],
                &[(8.0, 10.0), (8.0, 14.5)],
            ],
        }
    }

    /// Paints the icon in a `size`-point square around `center`.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let scale = size / 16.0;
        let origin = Rect::from_center_size(center, vec2(size, size)).min;
        let at = |(x, y): (f32, f32)| pos2(origin.x + x * scale, origin.y + y * scale);
        let stroke = Stroke::new(1.4 * scale.max(0.85), color);
        for line in self.strokes() {
            painter.add(Shape::line(line.iter().copied().map(at).collect(), stroke));
        }
    }
}
