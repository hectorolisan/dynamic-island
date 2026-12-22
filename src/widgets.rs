//! Shared painted widgets for the island panes (cards, meters, rings, chips).
use crate::icons::Icon;
use crate::theme::Palette;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

pub const CARD_RADIUS: u8 = 12;

/// Rounded card with the palette's card fill and border.
pub fn card<R>(
    ui: &mut egui::Ui,
    p: &Palette,
    margin: i8,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CARD_RADIUS)
        .inner_margin(margin)
        .show(ui, add)
}

/// One-line text field in the island look.
pub fn field(ui: &mut egui::Ui, p: &Palette, text: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(egui::RichText::new(hint).color(p.muted))
            .background_color(p.card)
            .margin(egui::Margin::symmetric(8, 4))
            .desired_width(width),
    )
}

/// Clickable icon that lights up on hover, `on` keeps it lit.
pub fn icon_button(ui: &mut egui::Ui, p: &Palette, rect: Rect, id: egui::Id, icon: Icon, on: bool) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    let color = if on || response.hovered() { p.fg } else { p.muted };
    icon.paint(ui.painter(), rect.center(), 13.0, color);
    response
}

/// Thick rounded progress bar.
pub fn meter(ui: &mut egui::Ui, p: &Palette, fraction: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3, p.border);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(rect.height()), rect.height()));
        painter.rect_filled(fill, 3, color);
    }
}

/// Size of every `chip`, so tags line up whatever their text.
pub const CHIP: Vec2 = vec2(58.0, 18.0);

/// Small bordered tag painted with its top-right corner at `right_top`, e.g. the clipboard entry kind.
pub fn chip(painter: &egui::Painter, p: &Palette, right_top: Pos2, text: &str) {
    let rect = Rect::from_min_size(right_top - vec2(CHIP.x, 0.0), CHIP);
    painter.rect_stroke(rect, 6, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(10.0),
        p.muted,
    );
}

/// "● label" in `color`.
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 12.0, galley.size().y), Sense::hover());
    let dot = pos2(rect.left() + 3.5, rect.center().y);
    ui.painter().circle_filled(dot, 6.0, color.gamma_multiply(0.18));
    ui.painter().circle_filled(dot, 3.5, color);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.top()), galley, color);
}

/// Seconds the text rests at the start of each marquee loop.
const MARQUEE_PAUSE: f32 = 2.0;
/// Marquee scroll speed in points per second.
const MARQUEE_SPEED: f32 = 40.0;
/// Space between the end of the text and its repeat.
const MARQUEE_GAP: f32 = 40.0;

/// Scroll offset of a marquee `secs` into its loop: rests for `MARQUEE_PAUSE`, then scrolls one text width plus gap.
pub fn marquee_offset(secs: f32, text_width: f32) -> f32 {
    let travel = text_width + MARQUEE_GAP;
    let cycle = MARQUEE_PAUSE + travel / MARQUEE_SPEED;
    ((secs.rem_euclid(cycle) - MARQUEE_PAUSE).max(0.0) * MARQUEE_SPEED).min(travel)
}

/// One-line label that scrolls in a loop when it does not fit the available width.
pub fn marquee(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32, secs: f32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = galley.size();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    if size.x <= rect.width() {
        ui.painter().galley(rect.min, galley, color);
        return;
    }
    let painter = ui.painter_at(rect);
    let x = rect.left() - marquee_offset(secs, size.x);
    painter.galley(pos2(x, rect.top()), galley.clone(), color);
    painter.galley(pos2(x + size.x + MARQUEE_GAP, rect.top()), galley, color);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
}

/// Points of a clockwise arc from 12 o'clock covering `fraction` of the circle.
pub fn arc_points(center: Pos2, radius: f32, fraction: f32) -> Vec<Pos2> {
    let f = fraction.clamp(0.0, 1.0);
    let steps = ((64.0 * f).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let a = -FRAC_PI_2 + TAU * f * i as f32 / steps as f32;
            center + radius * Vec2::angled(a)
        })
        .collect()
}

/// Ring gauge with `value` centered inside; `fraction` None draws only the track.
pub fn ring(
    ui: &mut egui::Ui,
    p: &Palette,
    size: f32,
    fraction: Option<f32>,
    color: Color32,
    value: &str,
    font: FontId,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    let width = size * 0.09;
    let (c, r) = (rect.center(), size / 2.0 - width);
    painter.circle_stroke(c, r, Stroke::new(width, p.border));
    if let Some(f) = fraction.filter(|f| *f > 0.0) {
        let pts = arc_points(c, r, f);
        let ends = [pts[0], pts[pts.len() - 1]];
        painter.add(Shape::line(pts, Stroke::new(width, color)));
        for e in ends {
            painter.circle_filled(e, width / 2.0, color);
        }
    }
    painter.text(c, egui::Align2::CENTER_CENTER, value, font, p.fg);
}

/// Bilinear blend of the four corner colors (top-left, top-right, bottom-right, bottom-left).
fn blend(colors: [Color32; 4], u: f32, v: f32) -> Color32 {
    let top = colors[0].lerp_to_gamma(colors[1], u);
    let bottom = colors[3].lerp_to_gamma(colors[2], u);
    top.lerp_to_gamma(bottom, v)
}

/// Rounded square filled with a four-corner gradient (a triangle fan, so it stays convex).
pub fn gradient_square(painter: &egui::Painter, rect: Rect, radius: f32, colors: [Color32; 4]) {
    let corners = [
        (rect.right_top() + vec2(-radius, radius), -FRAC_PI_2),
        (rect.right_bottom() + vec2(-radius, -radius), 0.0),
        (rect.left_bottom() + vec2(radius, -radius), FRAC_PI_2),
        (rect.left_top() + vec2(radius, radius), std::f32::consts::PI),
    ];
    let mut mesh = egui::Mesh::default();
    let uv = |pt: Pos2| ((pt.x - rect.left()) / rect.width(), (pt.y - rect.top()) / rect.height());
    let (cu, cv) = uv(rect.center());
    mesh.colored_vertex(rect.center(), blend(colors, cu, cv));
    for (c, start) in corners {
        for i in 0..=8 {
            let pt = c + radius * Vec2::angled(start + FRAC_PI_2 * i as f32 / 8.0);
            let (u, v) = uv(pt);
            mesh.colored_vertex(pt, blend(colors, u, v));
        }
    }
    let n = mesh.vertices.len() as u32;
    for i in 1..n {
        mesh.add_triangle(0, i, if i + 1 < n { i + 1 } else { 1 });
    }
    painter.add(mesh);
}

/// Disc whose rim runs through `colors` (the multicolor swatch).
pub fn color_wheel(painter: &egui::Painter, center: Pos2, radius: f32, colors: &[Color32]) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, Color32::WHITE.gamma_multiply(0.9));
    let steps = 48;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let pos = t * colors.len() as f32;
        let (k, f) = (pos.floor() as usize % colors.len(), pos.fract());
        let color = colors[k].lerp_to_gamma(colors[(k + 1) % colors.len()], f);
        mesh.colored_vertex(center + radius * Vec2::angled(-FRAC_PI_2 + TAU * t), color);
    }
    for i in 1..=steps as u32 {
        mesh.add_triangle(0, i, i + 1);
    }
    painter.add(mesh);
}

/// The hand over anything that can be clicked, like on the web: egui leaves the arrow. Call it once everything is laid out.
/// What can also be dragged is a text field, which has its own cursor.
pub fn hand_cursor(ctx: &egui::Context) {
    let hovered = ctx.interaction_snapshot(|i| i.hovered.clone());
    let button = |r: egui::Response| r.enabled() && r.sense.senses_click() && !r.sense.senses_drag();
    if hovered.iter().any(|id| ctx.read_response(*id).is_some_and(button)) {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_starts_at_top_and_goes_clockwise() {
        let pts = arc_points(Pos2::ZERO, 10.0, 0.25);
        assert!((pts[0] - pos2(0.0, -10.0)).length() < 1e-3);
        assert!((pts[pts.len() - 1] - pos2(10.0, 0.0)).length() < 1e-3);
        assert_eq!(arc_points(Pos2::ZERO, 10.0, 0.0).len(), 3);
        assert_eq!(arc_points(Pos2::ZERO, 10.0, 2.0).len(), 65);
    }

    #[test]
    fn marquee_rests_then_scrolls_one_loop() {
        assert_eq!(marquee_offset(0.0, 100.0), 0.0);
        assert_eq!(marquee_offset(MARQUEE_PAUSE, 100.0), 0.0);
        assert_eq!(marquee_offset(MARQUEE_PAUSE + 1.0, 100.0), MARQUEE_SPEED);
        let cycle = MARQUEE_PAUSE + (100.0 + MARQUEE_GAP) / MARQUEE_SPEED;
        assert!(marquee_offset(cycle - 0.001, 100.0) <= 100.0 + MARQUEE_GAP);
        assert_eq!(marquee_offset(cycle, 100.0), 0.0);
    }

    #[test]
    fn blend_hits_corners() {
        let c = [Color32::RED, Color32::GREEN, Color32::BLUE, Color32::WHITE];
        assert_eq!(blend(c, 0.0, 0.0), Color32::RED);
        assert_eq!(blend(c, 1.0, 0.0), Color32::GREEN);
        assert_eq!(blend(c, 1.0, 1.0), Color32::BLUE);
        assert_eq!(blend(c, 0.0, 1.0), Color32::WHITE);
    }

    #[test]
    fn only_what_can_be_clicked_gets_the_hand() {
        type Add = fn(&mut egui::Ui) -> egui::Response;
        let cursor_over = |add: Add| {
            let ctx = egui::Context::default();
            crate::theme::apply_style(&ctx);
            let mut at = None;
            let mut cursor = egui::CursorIcon::Default;
            // The first pass lays the widget out, the next ones find the pointer over it.
            for _ in 0..3 {
                let input = egui::RawInput {
                    events: at.map(egui::Event::PointerMoved).into_iter().collect(),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    at = Some(add(ui).rect.center());
                    hand_cursor(ui.ctx());
                });
                cursor = out.platform_output.cursor_icon;
                out.textures_delta.clear();
            }
            cursor
        };
        assert_eq!(cursor_over(|ui| ui.button("a")), egui::CursorIcon::PointingHand);
        assert_eq!(
            cursor_over(|ui| ui.checkbox(&mut true, "a")),
            egui::CursorIcon::PointingHand
        );
        let painted: Add = |ui| ui.allocate_response(vec2(20.0, 20.0), Sense::click());
        assert_eq!(cursor_over(painted), egui::CursorIcon::PointingHand);
        let off: Add = |ui| ui.add_enabled(false, egui::Button::new("a"));
        assert_ne!(cursor_over(off), egui::CursorIcon::PointingHand);
        assert_ne!(cursor_over(|ui| ui.label("some text")), egui::CursorIcon::PointingHand);
        let row: Add = |ui| ui.scope(|ui| ui.label("copied text")).response.interact(Sense::click());
        assert_eq!(cursor_over(row), egui::CursorIcon::PointingHand);
        let field: Add = |ui| ui.text_edit_singleline(&mut String::new());
        assert_eq!(cursor_over(field), egui::CursorIcon::Text);
    }
}
