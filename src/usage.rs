//! Time spent in each app. Off until the user turns it on; kept for a week in `usage.json`, never sent anywhere.
use crate::config;
use crate::i18n::{self, Lang, t};
use crate::system;
use crate::theme::{self, Palette};
use crate::widgets;
use chrono::{Datelike, Days, Local, NaiveDate};
use eframe::egui::{self, Align2, Rect, RichText, Sense, pos2, vec2};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

const FILE: &str = "usage.json";
const EVERY: Duration = Duration::from_secs(5);
/// Samples between saves.
const SAVE_EVERY: u32 = 12;
/// Without mouse or keyboard for this long, nobody is there. Long enough for most of a video.
const AWAY: Duration = Duration::from_secs(10 * 60);
const KEPT_DAYS: u64 = 7;
const SHOWN: usize = 6;

/// Seconds by app, by day.
type Log = BTreeMap<NaiveDate, BTreeMap<String, u64>>;

fn add(log: &mut Log, today: NaiveDate, app: String, secs: u64) {
    *log.entry(today).or_default().entry(app).or_default() += secs;
    let oldest = today - Days::new(KEPT_DAYS - 1);
    log.retain(|day, _| *day >= oldest);
}

fn total(day: Option<&BTreeMap<String, u64>>) -> u64 {
    day.map_or(0, |apps| apps.values().sum())
}

/// `2 h 05 min`, `12 min`, `<1 min`.
fn duration(secs: u64) -> String {
    match (secs / 3600, secs / 60 % 60) {
        (0, 0) => "<1 min".to_owned(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

fn watch(log: &Mutex<Log>, on: &AtomicBool) {
    let mut last = Instant::now();
    let mut unsaved = 0;
    loop {
        if !on.load(Ordering::Relaxed) {
            std::thread::park();
            last = Instant::now();
            continue;
        }
        std::thread::park_timeout(EVERY);
        // A longer gap is the computer asleep.
        let secs = last.elapsed().as_secs_f32().round() as u64;
        last = Instant::now();
        if secs == 0 || secs > 2 * EVERY.as_secs() || !on.load(Ordering::Relaxed) {
            continue;
        }
        let Some(app) = system::front_app(AWAY) else { continue };
        let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
        add(&mut log, Local::now().date_naive(), app, secs);
        unsaved += 1;
        if unsaved >= SAVE_EVERY {
            unsaved = 0;
            config::save_json(FILE, &*log);
        }
    }
}

pub struct Usage {
    log: Arc<Mutex<Log>>,
    on: Arc<AtomicBool>,
    thread: Thread,
}

impl Usage {
    pub fn new(on: bool) -> Self {
        let log: Arc<Mutex<Log>> = Arc::new(Mutex::new(config::load_json(FILE)));
        let on = Arc::new(AtomicBool::new(on));
        let (l, o) = (log.clone(), on.clone());
        let handle = std::thread::spawn(move || watch(&l, &o));
        Self {
            log,
            on,
            thread: handle.thread().clone(),
        }
    }

    pub fn save(&self) {
        if self.on.load(Ordering::Relaxed) {
            config::save_json(FILE, &*self.log.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// Turning it off also deletes what was kept.
    fn turn(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        self.thread.unpark();
        if !on {
            self.log.lock().unwrap_or_else(PoisonError::into_inner).clear();
            config::remove(FILE);
        }
    }

    /// Returns the new setting when it is turned on or off.
    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) -> Option<bool> {
        if !self.on.load(Ordering::Relaxed) {
            return self.offer(ui, p);
        }
        ui.ctx().request_repaint_after(EVERY);
        let today = Local::now().date_naive();
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        let mut off = false;
        ui.horizontal(|ui| {
            let used = duration(total(log.get(&today)));
            ui.label(RichText::new(used).size(24.0).color(p.fg));
            ui.label(RichText::new(t("hoy", "today")).color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                off = ui
                    .button(RichText::new(t("Desactivar y borrar", "Turn off and delete")).small())
                    .clicked();
            });
        });
        ui.columns(2, |cols| {
            apps(&mut cols[0], p, log.get(&today));
            week(&mut cols[1], p, &log, today);
        });
        drop(log);
        off.then(|| {
            self.turn(false);
            false
        })
    }

    fn offer(&self, ui: &mut egui::Ui, p: &Palette) -> Option<bool> {
        ui.add_space(8.0);
        let what = t(
            "Cuenta cuánto tiempo pasas en cada app. Se guarda una semana y solo en este equipo: nombre de la app y minutos, nada más.",
            "Counts how long you spend in each app. Kept for a week and only on this computer: app name and minutes, nothing else.",
        );
        ui.label(RichText::new(what).color(p.muted));
        ui.add_space(6.0);
        let text = RichText::new(t("Activar", "Turn on")).color(p.bg);
        let clicked = ui.add(egui::Button::new(text).fill(p.brand)).clicked();
        clicked.then(|| {
            self.turn(true);
            true
        })
    }
}

fn apps(ui: &mut egui::Ui, p: &Palette, today: Option<&BTreeMap<String, u64>>) {
    let mut apps: Vec<_> = today.into_iter().flatten().collect();
    apps.sort_by_key(|(_, secs)| std::cmp::Reverse(**secs));
    let most = apps.first().map_or(1, |(_, secs)| **secs).max(1);
    ui.spacing_mut().item_spacing.y = 2.0;
    for (name, secs) in apps.into_iter().take(SHOWN) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let time = RichText::new(duration(*secs)).font(theme::mono(10.0));
                ui.label(time.color(p.muted));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(name).small().color(p.fg)).truncate());
                });
            });
        });
        widgets::meter(ui, p, *secs as f32 / most as f32, p.tint("cyan"));
    }
}

/// One bar a day, today on the right.
fn week(ui: &mut egui::Ui, p: &Palette, log: &Log, today: NaiveDate) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 140.0), Sense::hover());
    let days: Vec<_> = (0..KEPT_DAYS).rev().map(|n| today - Days::new(n)).collect();
    let totals: Vec<_> = days.iter().map(|d| total(log.get(d))).collect();
    let most = totals.iter().copied().max().unwrap_or(0).max(1);
    let width = rect.width() / days.len() as f32;
    let room = rect.height() - 18.0;
    for (i, (day, secs)) in days.iter().zip(&totals).enumerate() {
        let x = rect.left() + width * (i as f32 + 0.5);
        let height = (room * *secs as f32 / most as f32).max(3.0);
        let base = rect.top() + room;
        let bar = Rect::from_min_max(pos2(x - 9.0, base - height), pos2(x + 9.0, base));
        let color = if *day == today { p.brand } else { p.border };
        ui.painter().rect_filled(bar, 4, color);
        let weekday = day.weekday().num_days_from_monday() as usize;
        let name = match i18n::lang() {
            Lang::Es => ["L", "M", "X", "J", "V", "S", "D"][weekday],
            Lang::En => ["M", "T", "W", "T", "F", "S", "S"][weekday],
        };
        let at = pos2(x, rect.bottom() - 6.0);
        ui.painter()
            .text(at, Align2::CENTER_CENTER, name, theme::mono(10.0), p.muted);
        let whole = Rect::from_min_max(pos2(x - width / 2.0, rect.top()), pos2(x + width / 2.0, rect.bottom()));
        ui.interact(whole, ui.scope_id().with(("day", i)), Sense::hover())
            .on_hover_text(duration(*secs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_and_forgets_after_a_week() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let mut log = Log::new();
        add(&mut log, day(1), "code".into(), 5);
        add(&mut log, day(1), "code".into(), 5);
        add(&mut log, day(7), "brave".into(), 60);
        assert_eq!(total(log.get(&day(1))), 10);
        add(&mut log, day(8), "code".into(), 5);
        assert_eq!(log.keys().copied().collect::<Vec<_>>(), [day(7), day(8)]);
        assert_eq!(total(log.get(&day(3))), 0);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(duration(30), "<1 min");
        assert_eq!(duration(12 * 60 + 5), "12 min");
        assert_eq!(duration(2 * 3600 + 5 * 60), "2 h 05 min");
    }
}
