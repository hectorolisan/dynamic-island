use crate::config;
use crate::github::{self, Activity};
use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const KEEP: usize = 50;
const SHOW_FOR: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Claude,
    Codex,
    GitHub,
    Reminder,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Done,
    Waiting,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub ts: DateTime<Utc>,
    pub source: Source,
    pub kind: Kind,
    pub title: String,
    pub detail: String,
}

fn project(cwd: Option<&str>) -> String {
    cwd.and_then(|c| Path::new(c).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn short(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or_default();
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// Claude Code `Stop` / `Notification` hook input (stdin).
pub fn from_claude(json: &str, now: DateTime<Utc>) -> Option<Event> {
    let v: Value = serde_json::from_str(json).ok()?;
    let proj = project(v.get("cwd").and_then(Value::as_str));
    let (kind, title, detail) = match v.get("hook_event_name")?.as_str()? {
        "Stop" => {
            let last = v
                .get("last_assistant_message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            (
                Kind::Done,
                t("Claude terminó", "Claude finished").to_owned(),
                short(last, 80),
            )
        }
        "Notification" => {
            let msg = v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(t("Claude espera tu respuesta", "Claude is waiting for you"));
            (
                Kind::Waiting,
                t("Claude espera", "Claude is waiting").to_owned(),
                short(msg, 80),
            )
        }
        _ => return None,
    };
    let detail = if proj.is_empty() {
        detail
    } else {
        format!("{proj} · {detail}")
    };
    Some(Event {
        ts: now,
        source: Source::Claude,
        kind,
        title,
        detail,
    })
}

/// Codex `notify` program argument.
pub fn from_codex(json: &str, now: DateTime<Utc>) -> Option<Event> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("type")?.as_str()? != "agent-turn-complete" {
        return None;
    }
    let last = v
        .get("last-assistant-message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let proj = project(v.get("cwd").and_then(Value::as_str));
    let detail = [proj, short(last, 80)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    Some(Event {
        ts: now,
        source: Source::Codex,
        kind: Kind::Done,
        title: t("Codex terminó", "Codex finished").into(),
        detail,
    })
}

pub fn events_path() -> PathBuf {
    config::data_dir().join("events.jsonl")
}

/// One `O_APPEND` write per event: concurrent hooks never drop each other's lines.
fn append(path: &Path, event: &Event) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        config::create_private_dir(dir)?;
    }
    let line = format!(
        "{}
",
        serde_json::to_string(event)?
    );
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Adds an event from the app itself; the poller picks it up like any hook's.
pub fn record(event: &Event) {
    let _ = append(&events_path(), event);
}

/// Trims the log to the last `KEEP` events once it grows past `4 * KEEP`. Run by the app, not the hooks.
fn compact(path: &Path) {
    let Ok(text) = fs::read_to_string(path) else { return };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > 4 * KEEP {
        let _ = fs::write(
            path,
            lines[lines.len() - KEEP..].join(
                "
",
            ) + "
",
        );
    }
}

pub fn read_events(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    events.reverse();
    events.truncate(KEEP);
    events
}

/// `dynamic-island hook claude` (JSON on stdin) or `dynamic-island hook codex '<json>'`.
/// `hook notify --title T [--body B] [--kind done|waiting|info]`, for any script or tool.
pub fn from_args(args: &[String], now: DateTime<Utc>) -> Option<Event> {
    let (mut title, mut body, mut kind) = (None, String::new(), Kind::Info);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next()?;
        match flag.as_str() {
            "--title" => title = Some(value.clone()),
            "--body" => body = value.clone(),
            "--kind" => {
                kind = match value.as_str() {
                    "done" => Kind::Done,
                    "waiting" => Kind::Waiting,
                    _ => Kind::Info,
                }
            }
            _ => {}
        }
    }
    Some(Event {
        ts: now,
        source: Source::Other,
        kind,
        title: short(&title.filter(|t| !t.trim().is_empty())?, 60),
        detail: short(&body, 120),
    })
}

pub fn run_hook(args: &[String]) -> i32 {
    let now = Utc::now();
    let event = match args.first().map(String::as_str) {
        Some("claude") => {
            let mut input = String::new();
            let _ = std::io::stdin().read_to_string(&mut input);
            from_claude(&input, now)
        }
        Some("codex") => args.get(1).and_then(|j| from_codex(j, now)),
        Some("notify") => from_args(&args[1..], now),
        Some("statusline") => {
            let mut input = String::new();
            let _ = std::io::stdin().read_to_string(&mut input);
            crate::ai::statusline_hook(&input);
            None
        }
        _ => None,
    };
    // Hooks must never break the agent: always exit 0.
    if let Some(e) = event {
        let _ = append(&events_path(), &e);
    }
    0
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub events: Vec<Event>,
    pub activity: Option<Activity>,
}

fn sampler() -> impl FnMut() -> Feed {
    let path = events_path();
    compact(&path);
    let mut modified: Option<SystemTime> = None;
    let mut agents = Vec::new();
    let mut gh = github::Client::new(config::load().github_token);
    let mut last_gh: Option<std::time::Instant> = None;
    let mut activity = None;
    move || {
        let m = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if m != modified {
            modified = m;
            agents = read_events(&fs::read_to_string(&path).unwrap_or_default());
        }
        if last_gh.is_none_or(|t| t.elapsed() >= Duration::from_secs(120)) {
            last_gh = Some(std::time::Instant::now());
            activity = gh.as_mut().and_then(github::Client::fetch);
        }
        let mut events = agents.clone();
        if let Some(a) = &activity {
            events.extend(a.notifications.iter().cloned());
        }
        events.sort_by_key(|e| std::cmp::Reverse(e.ts));
        events.truncate(KEEP);
        Feed {
            events,
            activity: activity.clone(),
        }
    }
}

pub struct Notifications {
    data: Shared<Feed>,
    seen: DateTime<Utc>,
    toast: Option<(Event, std::time::Instant)>,
    /// Events up to here are hidden ("Clear"); GitHub ones would come back on the next poll.
    cleared: Option<DateTime<Utc>>,
}

impl Notifications {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), true, sampler),
            seen: Utc::now(),
            toast: None,
            cleared: None,
        }
    }

    /// Picks up new agent events for the pill toast; returns true on a new one.
    pub fn update(&mut self, ctx: &egui::Context) -> bool {
        let newest = self.data.get().events.into_iter().find(|e| e.source != Source::GitHub);
        let mut fresh = false;
        if let Some(e) = newest.filter(|e| e.ts > self.seen) {
            self.seen = e.ts;
            self.toast = Some((e, std::time::Instant::now()));
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
            fresh = true;
        }
        if self.toast.as_ref().is_some_and(|(_, t)| t.elapsed() >= SHOW_FOR) {
            self.toast = None;
        }
        if self.toast.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        fresh
    }

    pub fn toast(&self) -> Option<String> {
        self.toast
            .as_ref()
            .map(|(e, _)| format!("{} {}", icon(e.kind), e.title))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let feed = self.data.get();
        let Some(a) = &feed.activity else {
            self.list(ui, p, &feed.events);
            return;
        };
        ui.columns_const(|[left, right]| {
            self.list(left, p, &feed.events);
            right.label(RichText::new(t("Contribuciones", "Contributions")).color(p.muted));
            heatmap(right, p, &a.days);
            right.label(
                RichText::new(format!("{} {}", a.total, t("en el último año", "in the last year")))
                    .font(theme::mono(10.0))
                    .color(p.muted),
            );
        });
    }

    fn list(&mut self, ui: &mut egui::Ui, p: &Palette, all: &[Event]) {
        let events = visible(all, self.cleared);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Avisos", "Alerts")).color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !events.is_empty() && ui.small_button(t("Limpiar", "Clear")).clicked() {
                    self.cleared = events.first().map(|e| e.ts);
                    let _ = fs::write(events_path(), "");
                }
            });
        });
        let events = visible(all, self.cleared);
        if events.is_empty() {
            ui.label(RichText::new(t("Sin avisos", "No alerts")).color(p.muted));
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("alerts")
            .auto_shrink([false, false])
            .show(ui, |ui| Self::cards(ui, p, &events));
    }

    fn cards(ui: &mut egui::Ui, p: &Palette, events: &[&Event]) {
        for e in events {
            widgets::card(ui, p, 8, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    source_icon(ui, p, e);
                    // Time first from the right so long texts truncate before it instead of covering it.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        let at = e.ts.with_timezone(&Local).format("%H:%M").to_string();
                        ui.label(RichText::new(at).font(theme::mono(10.0)).color(p.muted));
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(egui::Label::new(RichText::new(&e.title).strong().color(p.fg)).truncate());
                            ui.add(egui::Label::new(RichText::new(&e.detail).small().color(p.muted)).truncate());
                        });
                    });
                });
            });
        }
    }
}

/// Initial and accent name of the rounded square that marks where an event came from.
pub fn source_mark(source: Source) -> (&'static str, &'static str) {
    match source {
        Source::Claude => ("C", "orange"),
        Source::Codex => ("X", "default"),
        Source::GitHub => ("G", "violet"),
        Source::Reminder => ("R", "cyan"),
        Source::Other => ("•", "sky"),
    }
}

fn source_icon(ui: &mut egui::Ui, p: &Palette, e: &Event) {
    let (letter, accent) = source_mark(e.source);
    let fill = match accent {
        "default" if p.multi => p.fg,
        a => p.tint(a),
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8, fill);
    if e.kind == Kind::Waiting {
        painter.rect_stroke(
            rect.expand(2.0),
            10,
            egui::Stroke::new(1.5, fill),
            egui::StrokeKind::Outside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        egui::FontId::proportional(15.0),
        p.bg,
    );
}

/// Events newer than the last "Clear".
fn visible(events: &[Event], cleared: Option<DateTime<Utc>>) -> Vec<&Event> {
    events.iter().filter(|e| cleared.is_none_or(|c| e.ts > c)).collect()
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Done => "●",
        Kind::Waiting => "○",
        Kind::Info => "·",
    }
}

/// Heatmap level 0..=4 of `n` contributions against the busiest day `max`.
pub fn level(n: u32, max: u32) -> u8 {
    if n == 0 || max == 0 {
        0
    } else {
        (1 + (n.min(max) * 3 / max)) as u8
    }
}

fn heatmap(ui: &mut egui::Ui, p: &Palette, days: &[u32]) {
    const CELL: f32 = 10.0;
    const GAP: f32 = 3.0;
    let weeks = ((ui.available_width() + GAP) / (CELL + GAP)).floor().max(1.0) as usize;
    let shown = &days[days.len().saturating_sub(weeks * 7)..];
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 7.0 * (CELL + GAP)),
        egui::Sense::hover(),
    );
    let max = shown.iter().copied().max().unwrap_or(0);
    for (i, &n) in shown.iter().enumerate() {
        let (col, row) = ((i / 7) as f32, (i % 7) as f32);
        let min = rect.min + egui::vec2(col * (CELL + GAP), row * (CELL + GAP));
        let color = match level(n, max) {
            0 => p.border,
            l => p.border.lerp_to_gamma(p.tint("green"), 0.25 + 0.25 * l as f32),
        };
        ui.painter()
            .rect_filled(egui::Rect::from_min_size(min, egui::vec2(CELL, CELL)), 3, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-08T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn heatmap_levels() {
        assert_eq!(level(0, 10), 0);
        assert_eq!(level(1, 10), 1);
        assert_eq!(level(10, 10), 4);
        assert_eq!(level(5, 0), 0);
    }

    #[test]
    fn sources_have_marks() {
        assert_eq!(source_mark(Source::Claude).0, "C");
        assert_eq!(source_mark(Source::GitHub).1, "violet");
    }

    #[test]
    fn claude_stop_and_notification() {
        let stop =
            r#"{"hook_event_name":"Stop","cwd":"/home/u/dev/island","last_assistant_message":"Listo.\nDetalles"}"#;
        let e = from_claude(stop, now()).unwrap();
        assert_eq!(
            (e.kind, e.title.as_str(), e.detail.as_str()),
            (Kind::Done, "Claude terminó", "island · Listo.")
        );
        let wait = r#"{"hook_event_name":"Notification","message":"Claude needs your permission"}"#;
        assert_eq!(from_claude(wait, now()).unwrap().kind, Kind::Waiting);
        assert!(from_claude(r#"{"hook_event_name":"PreToolUse"}"#, now()).is_none());
    }

    #[test]
    fn codex_turn_complete() {
        let j = r#"{"type":"agent-turn-complete","last-assistant-message":"Hecho","cwd":"C:\\dev\\api"}"#;
        let e = from_codex(j, now()).unwrap();
        assert_eq!(e.source, Source::Codex);
        assert!(e.detail.ends_with("Hecho"));
        assert!(from_codex(r#"{"type":"other"}"#, now()).is_none());
    }

    #[test]
    fn append_keeps_last_events_newest_first() {
        let dir = std::env::temp_dir().join(format!("di-test-{}", std::process::id()));
        let path = dir.join("events.jsonl");
        for i in 0..KEEP + 3 {
            let mut e = from_codex(r#"{"type":"agent-turn-complete"}"#, now()).unwrap();
            e.detail = i.to_string();
            append(&path, &e).unwrap();
        }
        let events = read_events(&fs::read_to_string(&path).unwrap());
        assert_eq!(events.len(), KEEP);
        assert_eq!(events[0].detail, (KEEP + 2).to_string());
        for _ in 0..4 * KEEP {
            append(&path, &events[0]).unwrap();
        }
        compact(&path);
        let lines = fs::read_to_string(&path).unwrap().lines().count();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(lines, KEEP);
    }

    #[test]
    fn clear_hides_older_events() {
        let at = |s| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        let mut events = vec![from_codex(r#"{"type":"agent-turn-complete"}"#, at("2026-12-08T10:00:00Z")).unwrap()];
        events.push(Event {
            ts: at("2026-12-08T09:00:00Z"),
            ..events[0].clone()
        });
        assert_eq!(visible(&events, None).len(), 2);
        assert!(visible(&events, Some(at("2026-12-08T10:00:00Z"))).is_empty());
        assert_eq!(visible(&events, Some(at("2026-12-08T09:30:00Z"))).len(), 1);
    }

    #[test]
    fn shortens_long_text() {
        assert_eq!(short("abcdef", 3), "abc…");
        assert_eq!(short("ab\ncd", 3), "ab");
    }

    #[test]
    fn generic_hook_parses_flags() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let now = Utc::now();
        let e = from_args(
            &args(&[
                "--title", "Build", "--body", "ok
more", "--kind", "done",
            ]),
            now,
        )
        .unwrap();
        assert_eq!(
            (e.source, e.kind, e.title.as_str(), e.detail.as_str()),
            (Source::Other, Kind::Done, "Build", "ok")
        );
        assert_eq!(from_args(&args(&["--body", "x"]), now), None);
        assert_eq!(from_args(&args(&["--title"]), now), None);
        assert_eq!(from_args(&args(&["--title", "a"]), now).unwrap().kind, Kind::Info);
    }
}
