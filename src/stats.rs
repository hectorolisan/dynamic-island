use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, FontId, RichText};
use starship_battery::State;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use sysinfo::{DiskRefreshKind, Disks, Networks, ProcessRefreshKind, ProcessesToUpdate};

/// Apps listed under the gauges.
const TOP: usize = 5;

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
    /// Bytes per second.
    pub down: u64,
    pub up: u64,
    pub disk_read: u64,
    pub disk_write: u64,
    pub apps: Vec<App>,
}

/// Every process with the same name, added up.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// Percent of the whole CPU.
    pub cpu: f32,
    pub memory: u64,
}

/// Groups processes by name and keeps the `TOP` busiest, by CPU and then memory.
pub fn top_apps(processes: impl Iterator<Item = (String, f32, u64)>, cores: usize) -> Vec<App> {
    let mut apps: HashMap<String, (f32, u64)> = HashMap::new();
    for (name, cpu, memory) in processes {
        let app = apps.entry(name).or_default();
        app.0 += cpu / cores.max(1) as f32;
        app.1 += memory;
    }
    let mut apps: Vec<App> = apps
        .into_iter()
        .map(|(name, (cpu, memory))| App { name, cpu, memory })
        .collect();
    // Tenths, as shown: apps at rest order by memory instead of by noise.
    let tenths = |a: &App| (a.cpu * 10.0).round() as i64;
    apps.sort_by_key(|a| std::cmp::Reverse((tenths(a), a.memory)));
    apps.truncate(TOP);
    apps
}

pub fn rate(bytes_per_sec: u64) -> String {
    let b = bytes_per_sec as f64;
    match bytes_per_sec {
        0..1_024 => format!("{bytes_per_sec} B/s"),
        1_024..1_048_576 => format!("{:.0} KB/s", b / 1024.0),
        _ => format!("{:.1} MB/s", b / 1_048_576.0),
    }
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

/// Slow to read (up to 30 ms) and slow to change.
const BATTERY_EVERY: Duration = Duration::from_secs(30);

fn sampler() -> impl FnMut() -> Snapshot {
    let mut sys = sysinfo::System::new().ok();
    let mut gpus = sysinfo::Gpus::new_with_refreshed_list().ok();
    let batteries = starship_battery::Manager::new().ok();
    let mut nets = Networks::new_with_refreshed_list().ok();
    let io = DiskRefreshKind::nothing().with_io_usage();
    let mut disks = Disks::new_with_refreshed_list_specifics(io).ok();
    let (mut battery, mut battery_at) = (None, None::<Instant>);
    let mut last = Instant::now();
    move || {
        let mut snap = Snapshot::default();
        let secs = last.elapsed().as_secs_f64().max(0.1);
        last = Instant::now();
        let per_sec = |bytes: u64| (bytes as f64 / secs) as u64;
        if let Some(nets) = nets.as_mut() {
            nets.refresh(true);
            // The busiest one: a VPN or a virtual switch repeats the traffic of the card under it.
            let busiest = nets
                .iter()
                .filter(|(name, _)| !matches!(name.to_str(), Some("lo" | "lo0")))
                .map(|(_, n)| (n.received(), n.transmitted()))
                .max_by_key(|(down, up)| down + up)
                .unwrap_or_default();
            (snap.down, snap.up) = (per_sec(busiest.0), per_sec(busiest.1));
        }
        if let Some(disks) = disks.as_mut() {
            disks.refresh_specifics(true, io);
            snap.disk_read = per_sec(disks.iter().map(|d| d.usage().read_bytes).sum());
            snap.disk_write = per_sec(disks.iter().map(|d| d.usage().written_bytes).sum());
        }
        if let Some(sys) = sys.as_mut() {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            snap.cpu = sys.global_cpu_usage();
            snap.mem_used = sys.used_memory();
            snap.mem_total = sys.total_memory();
            let kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            let processes = sys.processes().values().filter(|p| p.pid().as_u32() != 0).map(|p| {
                let name = p.name().to_string_lossy();
                (name.trim_end_matches(".exe").to_owned(), p.cpu_usage(), p.memory())
            });
            snap.apps = top_apps(processes, sys.cpus().len());
        }
        if let Some(gpus) = gpus.as_mut() {
            gpus.refresh(false);
            snap.gpu = gpus.iter().filter_map(|g| g.usage()).reduce(f32::max);
        }
        if battery_at.is_none_or(|at| at.elapsed() >= BATTERY_EVERY) {
            battery_at = Some(Instant::now());
            battery = batteries
                .as_ref()
                .and_then(|m| m.batteries().ok()?.flatten().next())
                .map(|b| Battery {
                    percent: b.state_of_charge().value * 100.0,
                    state: b.state(),
                });
        }
        snap.battery = battery.clone();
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
        ui.add_space(4.0);
        ui.columns(4, |cols| {
            for (col, (name, accent, value)) in cols.iter_mut().zip(gauges) {
                gauge(col, p, name, p.tint(accent), value);
            }
        });
        ui.columns(2, |cols| {
            let net = format!("↓ {}   ↑ {}", rate(s.down), rate(s.up));
            traffic(&mut cols[0], p, t("Red", "Network"), &net);
            let read = t("lee", "read");
            let disk = format!(
                "{read} {}   {} {}",
                rate(s.disk_read),
                t("escribe", "write"),
                rate(s.disk_write)
            );
            traffic(&mut cols[1], p, t("Disco", "Disk"), &disk);
        });
        for app in &s.apps {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for text in [bytes(app.memory), format!("{:.1}%", app.cpu)] {
                        ui.allocate_ui_with_layout(
                            egui::vec2(64.0, 14.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(64.0);
                                ui.label(RichText::new(text).font(theme::mono(10.0)).color(p.muted));
                            },
                        );
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&app.name).color(p.fg)).truncate());
                    });
                });
            });
        }
    }
}

fn traffic(ui: &mut egui::Ui, p: &Palette, name: &str, value: &str) {
    widgets::card(ui, p, 6, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).small().color(p.muted));
            ui.label(RichText::new(value).font(theme::mono(10.0)).color(p.fg));
        });
    });
}

/// Ring gauge with the percent inside, name and detail below.
fn gauge(ui: &mut egui::Ui, p: &Palette, name: &str, color: egui::Color32, value: Option<(f32, String)>) {
    ui.vertical_centered(|ui| {
        let text = value
            .as_ref()
            .map_or_else(|| t("N/D", "N/A").to_owned(), |(f, _)| percent(*f));
        let font = FontId::new(16.0, theme::pixel());
        widgets::ring(ui, p, 66.0, value.as_ref().map(|(f, _)| *f), color, &text, font);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(name).small().color(p.muted));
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
    fn groups_and_ranks_apps() {
        let p = |n: &str, cpu, mem| (n.to_owned(), cpu, mem);
        let apps = top_apps(
            [p("a", 40.0, 1), p("b", 10.0, 5), p("a", 40.0, 2), p("c", 10.01, 1)].into_iter(),
            4,
        );
        let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!((apps[0].cpu, apps[0].memory), (20.0, 3));
        assert_eq!(top_apps((0..9).map(|i| p(&i.to_string(), 0.0, 1)), 1).len(), TOP);
    }

    #[test]
    fn formats_rates() {
        assert_eq!(rate(900), "900 B/s");
        assert_eq!(rate(20 * 1024), "20 KB/s");
        assert_eq!(rate(3 * 1024 * 1024), "3.0 MB/s");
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
