use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, FontId, RichText};
use starship_battery::State;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: f32,
    pub state: State,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub gpu: Option<f32>,
    pub battery: Option<Battery>,
}

pub fn bytes(b: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    format!("{:.1} GB", b as f64 / GB)
}

pub fn ratio(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64) as f32
    }
}

pub fn battery_label(state: State) -> &'static str {
    match state {
        State::Charging => t("Cargando", "Charging"),
        State::Discharging => t("Descargando", "Discharging"),
        State::Full => t("Completa", "Full"),
        State::Empty => t("Vacía", "Empty"),
        State::Paused => t("En pausa", "Paused"),
        State::Unknown => "—",
    }
}

fn sampler() -> impl FnMut() -> Snapshot {
    let mut sys = sysinfo::System::new().ok();
    let mut gpus = sysinfo::Gpus::new_with_refreshed_list().ok();
    let batteries = starship_battery::Manager::new().ok();
    move || {
        let mut snap = Snapshot::default();
        if let Some(sys) = sys.as_mut() {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            snap.cpu = sys.global_cpu_usage();
            snap.mem_used = sys.used_memory();
            snap.mem_total = sys.total_memory();
        }
        if let Some(gpus) = gpus.as_mut() {
            gpus.refresh(false);
            snap.gpu = gpus.iter().filter_map(|g| g.usage()).reduce(f32::max);
        }
        snap.battery = batteries
            .as_ref()
            .and_then(|m| m.batteries().ok()?.flatten().next())
            .map(|b| Battery {
                percent: b.state_of_charge().value * 100.0,
                state: b.state(),
            });
        snap
    }
}

pub struct Stats {
    data: Shared<Snapshot>,
}

impl Stats {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), false, sampler),
        }
    }

    /// Samples only while its tab is on screen.
    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) {
        let s = self.data.get();
        let mem = ratio(s.mem_used, s.mem_total);
        let gpu = s.gpu.map(|g| (g / 100.0, String::new()));
        let bat = s
            .battery
            .as_ref()
            .map(|b| (b.percent / 100.0, battery_label(b.state).to_owned()));
        let gauges = [
            ("CPU", "cyan", Some((s.cpu / 100.0, String::new()))),
            (
                t("Memoria", "Memory"),
                "violet",
                Some((mem, format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)))),
            ),
            ("GPU", "pink", gpu),
            (t("Batería", "Battery"), "green", bat),
        ];
        ui.add_space(8.0);
        ui.columns(4, |cols| {
            for (col, (name, accent, value)) in cols.iter_mut().zip(gauges) {
                gauge(col, p, name, p.tint(accent), value);
            }
        });
    }
}

/// Ring gauge with the percent inside, name and detail below.
fn gauge(ui: &mut egui::Ui, p: &Palette, name: &str, color: egui::Color32, value: Option<(f32, String)>) {
    ui.vertical_centered(|ui| {
        let text = value
            .as_ref()
            .map_or_else(|| t("N/D", "N/A").to_owned(), |(f, _)| percent(*f));
        let font = FontId::new(22.0, theme::pixel());
        widgets::ring(ui, p, 96.0, value.as_ref().map(|(f, _)| *f), color, &text, font);
        ui.add_space(4.0);
        ui.label(RichText::new(name).color(p.muted));
        if let Some((_, detail)) = value.filter(|(_, d)| !d.is_empty()) {
            ui.label(RichText::new(detail).font(theme::mono(10.0)).color(p.muted));
        }
    });
}

pub fn percent(fraction: f32) -> String {
    format!("{:.0}%", (fraction * 100.0).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes() {
        assert_eq!(bytes(8 * 1024 * 1024 * 1024), "8.0 GB");
        assert_eq!(bytes(0), "0.0 GB");
    }

    #[test]
    fn ratio_handles_zero_total() {
        assert_eq!(ratio(1, 0), 0.0);
        assert_eq!(ratio(1, 4), 0.25);
    }

    #[test]
    fn percent_is_clamped() {
        assert_eq!(percent(0.344), "34%");
        assert_eq!(percent(1.5), "100%");
        assert_eq!(percent(-0.1), "0%");
    }

    #[test]
    fn spanish_battery_states() {
        assert_eq!(battery_label(State::Charging), "Cargando");
        assert_eq!(battery_label(State::Unknown), "—");
    }
}
