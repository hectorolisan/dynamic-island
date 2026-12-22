//! Reminders typed as plain text ("llamar a mamá 18:00", "dentist tomorrow 9:30").
use crate::calendar::{self, Calendar};
use crate::clock::{self, WEEKDAYS};
use crate::config;
use crate::i18n::{self, Lang, t};
use crate::icons::Icon;
use crate::notify::{self, Event, Kind, Source};
use crate::theme::{self, Palette};
use crate::widgets;
use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

const FILE: &str = "reminders.json";
/// A day without a time means this hour.
const MORNING: u32 = 9;
const WEEKDAYS_EN: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub at: NaiveDateTime,
    pub text: String,
}

/// Words of the text, lowercase and without accents, and which ones were about the time.
struct Words<'a> {
    raw: Vec<&'a str>,
    low: Vec<String>,
    used: Vec<bool>,
}

fn fold(word: &str) -> String {
    i18n::fold(word.trim_end_matches([',', ';', '.', '!', '?']))
}

impl<'a> Words<'a> {
    fn new(text: &'a str) -> Self {
        let raw: Vec<&str> = text.split_whitespace().collect();
        Self {
            low: raw.iter().map(|w| fold(w)).collect(),
            used: vec![false; raw.len()],
            raw,
        }
    }

    fn at(&self, i: usize) -> &str {
        self.low.get(i).filter(|_| !self.used[i]).map_or("", String::as_str)
    }

    /// Takes `n` words from `i` and the `links` right before them ("a las", "on").
    fn take(&mut self, i: usize, n: usize, links: &[&str]) {
        self.used[i..i + n].fill(true);
        let mut b = i;
        while b > 0 && links.contains(&self.at(b - 1)) {
            b -= 1;
            self.used[b] = true;
        }
    }

    /// First run of words equal to `phrase`, taken when found.
    fn take_phrase(&mut self, phrase: &str) -> bool {
        let n = phrase.split(' ').count();
        let found = (0..self.low.len()).find(|&i| phrase.split(' ').enumerate().all(|(k, w)| self.at(i + k) == w));
        found.map(|i| self.take(i, n, &["el", "on"])).is_some()
    }

    fn rest(&self) -> String {
        let left = self.raw.iter().zip(&self.used).filter(|(_, used)| !**used);
        left.map(|(w, _)| *w).collect::<Vec<_>>().join(" ")
    }
}

/// `18:00`, `18.30`, `18h`, `6pm`, `6:30pm`; a bare `6` only when `led` by "a las" / "at". The flag tells an hour that
/// could be morning or evening.
fn hour(word: &str, half: &str, led: bool) -> Option<(u32, u32, bool)> {
    let (digits, suffix) = word.split_at(word.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(word.len()));
    let (h, m) = digits.split_once([':', '.']).unwrap_or((digits, ""));
    let number = |s: &str| (!s.is_empty() && s.len() <= 2).then(|| s.parse::<u32>().ok()).flatten();
    let (h, minutes) = (number(h)?, if m.is_empty() { 0 } else { number(m)? });
    let half = if suffix.is_empty() { half } else { suffix };
    let (h, ambiguous) = match half {
        "am" if (1..=12).contains(&h) => (h % 12, false),
        "pm" if (1..=12).contains(&h) => (h % 12 + 12, false),
        "h" => (h, false),
        "" | "am" | "pm" if !m.is_empty() || led => (h, (1..12).contains(&h) && !digits.starts_with('0')),
        _ => return None,
    };
    (h < 24 && minutes < 60).then_some((h, minutes, ambiguous))
}

/// "en 5 min", "dentro de 2 horas", "in 3 days".
fn take_delay(w: &mut Words) -> Option<TimeDelta> {
    for i in 0..w.low.len() {
        let led = matches!(w.at(i), "en" | "in") || (w.at(i) == "dentro" && w.at(i + 1) == "de");
        if !led {
            continue;
        }
        let n = i + if w.at(i) == "dentro" { 2 } else { 1 };
        let count = match w.at(n) {
            "un" | "una" | "a" | "an" => 1,
            s => match s.parse::<i64>() {
                Ok(c @ 1..=9999) => c,
                _ => continue,
            },
        };
        let delay = match w.at(n + 1) {
            "min" | "mins" | "minuto" | "minutos" | "minute" | "minutes" => TimeDelta::minutes(count),
            "h" | "hora" | "horas" | "hour" | "hours" => TimeDelta::hours(count),
            "dia" | "dias" | "day" | "days" => TimeDelta::days(count),
            "semana" | "semanas" | "week" | "weeks" => TimeDelta::weeks(count),
            _ => continue,
        };
        w.take(i, n + 2 - i, &[]);
        return Some(delay);
    }
    None
}

/// `25/12`, this year or the next one once it has passed.
fn day_month(word: &str, today: NaiveDate) -> Option<NaiveDate> {
    let (d, m) = word.split_once('/')?;
    let (d, m) = (d.parse().ok()?, m.parse().ok()?);
    (today.year()..today.year() + 5)
        .filter_map(|y| NaiveDate::from_ymd_opt(y, m, d))
        .find(|date| *date >= today)
}

fn take_day(w: &mut Words, today: NaiveDate) -> Option<NaiveDate> {
    let plus = |n| today.checked_add_days(Days::new(n));
    for (phrase, days) in [
        ("pasado manana", 2),
        ("pasado mañana", 2),
        ("mañana", 1),
        ("manana", 1),
        ("tomorrow", 1),
        ("hoy", 0),
        ("today", 0),
    ] {
        if w.take_phrase(phrase) {
            return plus(days);
        }
    }
    for i in 0..w.low.len() {
        let word = w.at(i);
        let weekday = (0..7).find(|&d| word == fold(WEEKDAYS[d]) || word == WEEKDAYS_EN[d]);
        let date = match weekday {
            // Today's name means next week.
            Some(d) => plus((d as u64 + 6 - u64::from(today.weekday().num_days_from_monday())) % 7 + 1),
            None => day_month(word, today),
        };
        if date.is_some() {
            w.take(i, 1, &["el", "on", "next", "proximo", "este", "this"]);
            return date;
        }
    }
    None
}

/// What and when, or `None` without a time to come.
pub fn parse(text: &str, now: NaiveDateTime) -> Option<Reminder> {
    let mut w = Words::new(text);
    let done = |w: &Words, at: NaiveDateTime| {
        let text = w.rest();
        (!text.is_empty() && at > now).then_some(Reminder { at, text })
    };
    if let Some(delay) = take_delay(&mut w) {
        return done(&w, now.checked_add_signed(delay)?);
    }
    // Before the day, so "por la mañana" is not tomorrow.
    let morning = [
        "de la mañana",
        "por la mañana",
        "de la manana",
        "por la manana",
        "in the morning",
    ];
    let evening = [
        "de la tarde",
        "por la tarde",
        "de la noche",
        "por la noche",
        "in the evening",
        "in the afternoon",
    ];
    let morning = morning.iter().any(|p| w.take_phrase(p));
    let evening = evening.iter().any(|p| w.take_phrase(p));
    let day = take_day(&mut w, now.date());
    let mut time = None;
    for i in (0..w.low.len()).rev() {
        let led = i > 0 && matches!(w.at(i - 1), "las" | "la" | "at");
        let half = Some(w.at(i + 1))
            .filter(|h| matches!(*h, "am" | "pm" | "h"))
            .unwrap_or("");
        if let Some(found) = hour(w.at(i), half, led) {
            let n = 1 + usize::from(!half.is_empty());
            w.take(i, n, &["a", "las", "la", "at"]);
            time = Some(found);
            break;
        }
    }
    if day.is_none() && time.is_none() && !morning && !evening {
        return None;
    }
    let (h, m, ambiguous) = time.unwrap_or((if evening { 20 } else { MORNING }, 0, false));
    let h = if evening && h < 12 { h + 12 } else { h };
    let ambiguous = ambiguous && !morning && !evening;
    let clock = |h| NaiveTime::from_hms_opt(h, m, 0);
    if let Some(day) = day {
        let at = day.and_time(clock(h)?);
        // "hoy a las 6" said at noon is the evening.
        let at = if at <= now && ambiguous {
            day.and_time(clock(h + 12)?)
        } else {
            at
        };
        return done(&w, at);
    }
    let today = now.date();
    let at = [Some(h), ambiguous.then_some(h + 12)]
        .into_iter()
        .flatten()
        .map(|h| Some(today.and_time(clock(h)?)))
        .find(|at| at.is_some_and(|at| at > now))
        .unwrap_or_else(|| Some((today + Days::new(1)).and_time(clock(h)?)))?;
    done(&w, at)
}

/// "hoy 18:00", "mañana 09:00", "viernes, 12 de diciembre 10:00".
pub fn when(at: NaiveDateTime, now: NaiveDateTime, lang: Lang) -> String {
    let day = match (at.date() - now.date()).num_days() {
        0 => t("hoy", "today").to_owned(),
        1 => t("mañana", "tomorrow").to_owned(),
        _ => clock::date(at, lang),
    };
    format!("{day} {}", clock::time(at))
}

pub struct Reminders {
    list: Vec<Reminder>,
    input: String,
    calendar: Calendar,
    /// A day was clicked: the text field takes the keyboard with the cursor at the end.
    pick: bool,
}

impl Reminders {
    pub fn new() -> Self {
        Self {
            list: config::load_json(FILE),
            input: String::new(),
            calendar: Calendar::default(),
            pick: false,
        }
    }

    /// Moves due reminders to the alerts, where they show up as a toast. Ones missed while the app was closed too.
    pub fn update(&mut self, ctx: &egui::Context) {
        let Some(next) = self.list.first() else { return };
        let now = Local::now().naive_local();
        if let Ok(wait) = (next.at - now).to_std()
            && !wait.is_zero()
        {
            ctx.request_repaint_after(wait);
            return;
        }
        for r in self.list.extract_if(.., |r| r.at <= now) {
            notify::record(&Event {
                ts: Utc::now(),
                source: Source::Reminder,
                kind: Kind::Waiting,
                title: r.text,
                detail: format!("{} {}", t("Recordatorio de las", "Reminder for"), clock::time(r.at)),
            });
        }
        config::save_json(FILE, &self.list);
    }

    fn add(&mut self, r: Reminder) {
        self.list.push(r);
        self.list.sort_by_key(|r| r.at);
        config::save_json(FILE, &self.list);
        self.input.clear();
    }

    /// Reminders on the left, month on the right when it fits. Clicking a day starts a reminder on it.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let size = ui.available_size();
        let list = size.x - calendar::WIDTH - 12.0;
        if list < 200.0 {
            self.list(ui, p);
            return;
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let layout = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(list, size.y), layout, |ui| {
                ui.set_width(list);
                ui.spacing_mut().item_spacing.x = 8.0;
                self.list(ui, p);
            });
            let list = &self.list;
            let day = self.calendar.ui(ui, p, |day| list.iter().any(|r| r.at.date() == day));
            if let Some(day) = day {
                self.input = format!("{}/{} ", day.day(), day.month());
                self.pick = true;
            }
        });
    }

    fn list(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let now = Local::now().naive_local();
        let hint = t("llamar a mamá 18:00", "call mum 6pm");
        let field = widgets::field(ui, p, &mut self.input, hint, ui.available_width());
        if std::mem::take(&mut self.pick) {
            field.request_focus();
            let end = egui::text::CCursor::new(self.input.chars().count());
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), field.id);
        }
        let parsed = parse(&self.input, now);
        let status = match &parsed {
            _ if self.input.trim().is_empty() => t("Escribe qué y cuándo", "Write what and when").to_owned(),
            Some(r) => format!("{} · {}", r.text, when(r.at, now, i18n::lang())),
            None => t(
                "Falta cuándo: 18:00, mañana, en 5 min…",
                "Add when: 6pm, tomorrow, in 5 min…",
            )
            .to_owned(),
        };
        let color = if parsed.is_some() { p.tint("cyan") } else { p.muted };
        ui.label(RichText::new(status).small().color(color));
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(r) = parsed {
                self.add(r);
            }
            field.request_focus();
        }
        let mut removed = None;
        egui::ScrollArea::vertical().id_salt("reminders").show(ui, |ui| {
            for (i, r) in self.list.iter().enumerate() {
                widgets::card(ui, p, 8, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let at = RichText::new(when(r.at, now, i18n::lang())).font(theme::mono(10.0));
                        ui.label(at.color(p.tint("cyan")));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                            let id = ui.scope_id().with(("remove", i));
                            if widgets::icon_button(ui, p, rect, id, Icon::Close, false).clicked() {
                                removed = Some(i);
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&r.text).color(p.fg)).truncate());
                            });
                        });
                    });
                });
            }
        });
        if let Some(i) = removed {
            self.list.remove(i);
            config::save_json(FILE, &self.list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday 8 December 2026, 12:00.
    fn now() -> NaiveDateTime {
        at(8, 12, 0)
    }

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[track_caller]
    fn check(text: &str, what: &str, when: NaiveDateTime) {
        let r = parse(text, now()).unwrap_or_else(|| panic!("no time in {text:?}"));
        assert_eq!((r.text.as_str(), r.at), (what, when), "{text:?}");
    }

    #[test]
    fn spanish() {
        check("llamar a mamá 18:00", "llamar a mamá", at(8, 18, 0));
        check("dentista mañana 9:30", "dentista", at(9, 9, 30));
        check("dentista mañana por la mañana", "dentista", at(9, 9, 0));
        check("informe el viernes a las 10", "informe", at(11, 10, 0));
        check("té en 5 min", "té", at(8, 12, 5));
        check("salir dentro de 2 horas", "salir", at(8, 14, 0));
        check("cena a las 9 de la noche", "cena", at(8, 21, 0));
        check("pagar pasado mañana", "pagar", at(10, 9, 0));
        check("regalos 24/12 17h", "regalos", at(24, 17, 0));
        check("comprar 2 limones a las 6", "comprar 2 limones", at(8, 18, 0));
    }

    #[test]
    fn english() {
        check("call mum 6pm", "call mum", at(8, 18, 0));
        check("dentist tomorrow 9:30", "dentist", at(9, 9, 30));
        check("report friday 10 am", "report", at(11, 10, 0));
        check("tea in an hour", "tea", at(8, 13, 0));
        check("gym at 7", "gym", at(8, 19, 0));
    }

    #[test]
    fn past_times_roll_over() {
        check("correr 08:00", "correr", at(9, 8, 0));
        check("reunión martes 10:00", "reunión", at(15, 10, 0));
        assert_eq!(parse("tarde hoy 08:00", now()), None);
    }

    #[test]
    fn needs_what_and_when() {
        for text in [
            "",
            "llamar a mamá",
            "18:00",
            "comprar 6 huevos",
            "x 25:00",
            "x en 0 min",
            "x 31/02",
        ] {
            assert_eq!(parse(text, now()), None, "{text:?}");
        }
    }

    #[test]
    fn labels_near_days() {
        assert_eq!(when(at(8, 18, 0), now(), Lang::Es), "hoy 18:00");
        assert_eq!(when(at(9, 9, 5), now(), Lang::Es), "mañana 09:05");
        assert_eq!(when(at(11, 10, 0), now(), Lang::Es), "viernes, 11 de diciembre 10:00");
    }
}
