use crate::i18n::{self, Lang, t};
use crate::theme::{self, Palette};
use chrono::{Datelike, Local, NaiveDateTime, Timelike};
use eframe::egui::{self, FontId, RichText, text::LayoutJob};
use std::time::{Duration, Instant};

pub const WEEKDAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
pub const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

pub fn time(dt: NaiveDateTime) -> String {
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

pub fn date(dt: NaiveDateTime, lang: Lang) -> String {
    match lang {
        Lang::Es => {
            let weekday = WEEKDAYS[dt.weekday().num_days_from_monday() as usize];
            format!("{weekday}, {} de {}", dt.day(), MONTHS[dt.month0() as usize])
        }
        Lang::En => dt.format("%A, %B %-d").to_string(),
    }
}

pub fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Phase::Work => 25 * 60,
            Phase::ShortBreak => 5 * 60,
            Phase::LongBreak => 15 * 60,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Work => t("Enfoque", "Focus"),
            Phase::ShortBreak => t("Descanso", "Break"),
            Phase::LongBreak => t("Descanso largo", "Long break"),
        }
    }
}

/// Pomodoro timer: 25 min work, 5 min break, 15 min break every 4 rounds.
#[derive(Debug)]
pub struct Pomodoro {
    pub phase: Phase,
    pub completed: u32,
    remaining: Duration,
    ends_at: Option<Instant>,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self {
            phase: Phase::Work,
            completed: 0,
            remaining: Phase::Work.duration(),
            ends_at: None,
        }
    }
}

impl Pomodoro {
    pub fn running(&self) -> bool {
        self.ends_at.is_some()
    }

    /// True once started, until reset.
    pub fn active(&self) -> bool {
        self.running() || self.remaining != self.phase.duration() || self.completed > 0
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.ends_at
            .map_or(self.remaining, |end| end.saturating_duration_since(now))
    }

    pub fn start(&mut self, now: Instant) {
        if self.ends_at.is_none() {
            self.ends_at = Some(now + self.remaining);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        self.remaining = self.remaining(now);
        self.ends_at = None;
    }

    pub fn toggle(&mut self, now: Instant) {
        if self.running() {
            self.pause(now)
        } else {
            self.start(now)
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Moves to the next phase when time is up; returns the finished phase.
    pub fn tick(&mut self, now: Instant) -> Option<Phase> {
        if self.ends_at.is_none_or(|end| now < end) {
            return None;
        }
        let done = self.phase;
        self.skip();
        Some(done)
    }

    pub fn skip(&mut self) {
        self.phase = match self.phase {
            Phase::Work => {
                self.completed += 1;
                if self.completed.is_multiple_of(4) {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            _ => Phase::Work,
        };
        self.remaining = self.phase.duration();
        self.ends_at = None;
    }
}

#[derive(Default)]
pub struct Clock {
    pub pomodoro: Pomodoro,
}

impl Clock {
    /// `seconds`: they are on screen. The minute alone comes from `system::Outside` where there is one.
    pub fn update(&mut self, ctx: &egui::Context, seconds: bool) {
        if self.pomodoro.tick(Instant::now()).is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if seconds || self.pomodoro.running() || !cfg!(target_os = "windows") {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// One text job so the pill can center it as a single label.
    pub fn compact(&self, p: &Palette) -> LayoutJob {
        let mut job = LayoutJob::default();
        let now = Local::now().naive_local();
        job.append(
            &time(now),
            0.0,
            egui::TextFormat::simple(FontId::new(15.0, theme::pixel()), p.fg),
        );
        if self.pomodoro.active() {
            job.append("•", 7.0, egui::TextFormat::simple(theme::mono(10.0), p.border));
            let left = mmss(self.pomodoro.remaining(Instant::now()));
            job.append(
                &left,
                7.0,
                egui::TextFormat::simple(FontId::new(15.0, theme::pixel()), p.tint("yellow")),
            );
        }
        job
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let now = Local::now().naive_local();
        let instant = Instant::now();
        ui.add_space(4.0);
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                ui.label(
                    RichText::new(time(now))
                        .font(FontId::new(84.0, theme::pixel()))
                        .color(p.fg),
                );
                ui.label(RichText::new(date(now, i18n::lang())).size(14.0).color(p.muted));
            });
            cols[1].vertical(|ui| {
                let pomo = &mut self.pomodoro;
                ui.label(RichText::new(pomo.phase.label()).color(p.muted));
                ui.label(
                    RichText::new(mmss(pomo.remaining(instant)))
                        .font(FontId::new(54.0, theme::pixel()))
                        .color(p.tint("yellow")),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if pomo.running() {
                        if ui.button(t("Pausa", "Pause")).clicked() {
                            pomo.pause(instant);
                        }
                    } else if ui
                        .add(egui::Button::new(RichText::new(t("Iniciar", "Start")).color(p.bg)).fill(p.tint("yellow")))
                        .clicked()
                    {
                        pomo.start(instant);
                    }
                    if ui.button(t("Saltar", "Skip")).clicked() {
                        pomo.skip();
                    }
                    if ui.button(t("Reiniciar", "Reset")).clicked() {
                        pomo.reset();
                    }
                });
                ui.label(
                    RichText::new(format!("{}: {}", t("Rondas", "Rounds"), pomo.completed))
                        .small()
                        .color(p.muted),
                );
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 8)
            .unwrap()
            .and_hms_opt(9, 5, 3)
            .unwrap()
    }

    #[test]
    fn formats_time_and_spanish_date() {
        assert_eq!(time(dt()), "09:05");
        assert_eq!(date(dt(), Lang::Es), "martes, 8 de diciembre");
        assert_eq!(date(dt(), Lang::En), "Tuesday, December 8");
        assert_eq!(mmss(Duration::from_secs(25 * 60 - 1)), "24:59");
    }

    #[test]
    fn pause_keeps_remaining() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.start(t0);
        p.pause(t0 + Duration::from_secs(60));
        assert_eq!(p.remaining(t0 + Duration::from_secs(600)), Duration::from_secs(24 * 60));
        assert!(!p.running());
    }

    #[test]
    fn toggle_starts_and_pauses() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.toggle(t0);
        assert!(p.running());
        p.toggle(t0 + Duration::from_secs(60));
        assert!(!p.running());
        assert_eq!(p.remaining(t0), Duration::from_secs(24 * 60));
    }

    #[test]
    fn finishes_and_cycles_to_long_break() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.start(t0);
        assert_eq!(p.tick(t0 + Duration::from_secs(60)), None);
        assert_eq!(p.tick(t0 + Phase::Work.duration()), Some(Phase::Work));
        assert_eq!(p.phase, Phase::ShortBreak);
        for _ in 0..6 {
            p.skip();
        }
        assert_eq!(p.completed, 4);
        assert_eq!(p.phase, Phase::LongBreak);
    }

    #[test]
    fn reset_clears_state() {
        let mut p = Pomodoro::default();
        p.skip();
        p.reset();
        assert!(!p.active());
    }
}
