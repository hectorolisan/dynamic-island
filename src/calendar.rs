//! Month view of the agenda tab.
use crate::clock::{MONTHS, WEEKDAYS};
use crate::i18n::{self, Lang};
use crate::icons::Icon;
use crate::theme::Palette;
use crate::widgets;
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use eframe::egui::{self, Align2, FontId, Rect, Sense, Vec2, pos2, vec2};

const CELL: Vec2 = vec2(28.0, 23.0);
pub const WIDTH: f32 = CELL.x * 7.0;

/// Six weeks from the Monday on or before the 1st.
pub fn grid(month: NaiveDate) -> impl Iterator<Item = NaiveDate> {
    let first = month.with_day(1).unwrap_or(month);
    let monday = first - Days::new(first.weekday().num_days_from_monday().into());
    monday.iter_days().take(42)
}

fn title(month: NaiveDate) -> String {
    match i18n::lang() {
        Lang::Es => format!("{} {}", MONTHS[month.month0() as usize], month.year()),
        Lang::En => month.format("%B %Y").to_string(),
    }
}

fn initials(weekday: usize) -> String {
    match i18n::lang() {
        Lang::Es => WEEKDAYS[weekday].chars().take(2).collect(),
        Lang::En => ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"][weekday].to_owned(),
    }
}

#[derive(Default)]
pub struct Calendar {
    /// Months away from the current one.
    offset: i32,
}

impl Calendar {
    fn month(&self, today: NaiveDate) -> NaiveDate {
        let months = Months::new(self.offset.unsigned_abs());
        let moved = if self.offset < 0 {
            today.checked_sub_months(months)
        } else {
            today.checked_add_months(months)
        };
        moved.unwrap_or(today)
    }

    /// Returns the clicked day. Days where `busy` says so get a dot.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, busy: impl Fn(NaiveDate) -> bool) -> Option<NaiveDate> {
        let today = Local::now().date_naive();
        let month = self.month(today);
        let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 20.0 + 16.0 + CELL.y * 6.0), Sense::hover());
        let id = ui.scope_id().with("calendar");
        let painter = ui.painter().clone();
        let name = pos2(rect.left() + 8.0, rect.top() + 9.0);
        painter.text(
            name,
            Align2::LEFT_CENTER,
            title(month),
            FontId::proportional(13.0),
            p.fg,
        );
        for (x, step, icon) in [(-34.0, -1, Icon::Left), (-12.0, 1, Icon::Right)] {
            let button = Rect::from_center_size(pos2(rect.right() + x, name.y), Vec2::splat(20.0));
            if widgets::icon_button(ui, p, button, id.with(("step", step)), icon, false).clicked() {
                self.offset += step;
            }
        }
        let small = FontId::proportional(10.0);
        for d in 0..7 {
            let at = pos2(rect.left() + CELL.x * (d as f32 + 0.5), rect.top() + 27.0);
            painter.text(at, Align2::CENTER_CENTER, initials(d), small.clone(), p.muted);
        }
        let mut clicked = None;
        for (i, day) in grid(month).enumerate() {
            let (col, row) = ((i % 7) as f32, (i / 7) as f32);
            let cell = Rect::from_min_size(rect.min + vec2(col * CELL.x, 36.0 + row * CELL.y), CELL);
            let response = ui.interact(cell, id.with(i), Sense::click());
            let color = match () {
                () if day == today => {
                    painter.circle_filled(cell.center(), 10.5, p.tint("cyan"));
                    p.bg
                }
                () if day.month() == month.month() => p.fg,
                () => p.muted.gamma_multiply(0.5),
            };
            if response.hovered() && day != today {
                painter.circle_filled(cell.center(), 10.5, p.border);
            }
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                day.day().to_string(),
                FontId::proportional(12.0),
                color,
            );
            if busy(day) {
                painter.circle_filled(cell.center_bottom() - vec2(0.0, 2.5), 1.8, p.tint("rose"));
            }
            if response.clicked() {
                clicked = Some(day);
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn grid_starts_on_monday_and_covers_the_month() {
        let days: Vec<_> = grid(day(2026, 12, 22)).collect();
        assert_eq!((days[0], days.len()), (day(2026, 11, 30), 42));
        assert!(days.contains(&day(2026, 12, 31)));
        assert_eq!(grid(day(2027, 2, 10)).next(), Some(day(2027, 2, 1)));
    }

    #[test]
    fn moves_between_months() {
        let today = day(2026, 12, 31);
        assert_eq!(Calendar { offset: 2 }.month(today), day(2027, 2, 28));
        assert_eq!(Calendar { offset: -12 }.month(today), day(2025, 12, 31));
    }
}
