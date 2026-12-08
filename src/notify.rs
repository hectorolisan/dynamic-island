use crate::config;
use crate::github::{self, Activity};
use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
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

pub fn claude_snippet(exe: &str) -> String {
    let cmd = serde_json::to_string(&format!("\"{exe}\" hook claude")).unwrap_or_default();
    let status = serde_json::to_string(&format!("\"{exe}\" hook statusline")).unwrap_or_default();
    format!(
        "\"statusLine\": {{ \"type\": \"command\", \"command\": {status} }},\n\"hooks\": {{\n  \"Stop\": [{{ \"hooks\": [{{ \"type\": \"command\", \"command\": {cmd} }}] }}],\n  \"Notification\": [{{ \"hooks\": [{{ \"type\": \"command\", \"command\": {cmd} }}] }}]\n}}"
    )
}

pub fn codex_snippet(exe: &str) -> String {
    let exe = serde_json::to_string(exe).unwrap_or_default();
    format!("notify = [{exe}, \"hook\", \"codex\"]")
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
    seen: Option<DateTime<Utc>>,
    toast: Option<(Event, std::time::Instant)>,
    show_setup: bool,
}

impl Notifications {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), true, sampler),
            seen: None,
            toast: None,
            show_setup: false,
        }
    }

    /// Picks up new agent events for the pill toast; returns true on a new one.
    pub fn update(&mut self, ctx: &egui::Context) -> bool {
        let newest = self.data.get().events.into_iter().find(|e| e.source != Source::GitHub);
        let mut fresh = false;
        if let Some(e) = newest {
            match self.seen {
                None => self.seen = Some(e.ts),
                Some(seen) if e.ts > seen => {
                    self.seen = Some(e.ts);
                    self.toast = Some((e, std::time::Instant::now()));
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ));
                    fresh = true;
                }
                _ => {}
            }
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
        if let Some(a) = &feed.activity {
            heatmap(ui, p, &a.days);
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    a.total,
                    t("contribuciones en el último año", "contributions in the last year")
                ))
                .font(theme::mono(10.0))
                .color(p.muted),
            );
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Avisos", "Alerts")).color(p.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(t("Configurar agentes", "Set up agents")).clicked() {
                    self.show_setup = !self.show_setup;
                }
            });
        });
        if self.show_setup {
            setup(ui, p);
        }
        if feed.events.is_empty() {
            ui.label(RichText::new(t("Sin avisos", "No alerts")).color(p.muted));
        }
        for e in &feed.events {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon(e.kind)).color(p.brand));
                ui.label(RichText::new(&e.title).color(p.fg));
                ui.add(egui::Label::new(RichText::new(&e.detail).small().color(p.muted)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let at = e.ts.with_timezone(&Local).format("%H:%M").to_string();
                    ui.label(RichText::new(at).font(theme::mono(10.0)).color(p.muted));
                });
            });
        }
    }
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Done => "●",
        Kind::Waiting => "○",
        Kind::Info => "·",
    }
}

fn setup(ui: &mut egui::Ui, p: &Palette) {
    let exe = std::env::current_exe()
        .map(|e| e.display().to_string())
        .unwrap_or_default();
    let blocks = [
        ("Claude Code · ~/.claude/settings.json", claude_snippet(&exe)),
        ("Codex · ~/.codex/config.toml", codex_snippet(&exe)),
    ];
    for (title, snippet) in blocks {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).small().color(p.muted));
            if ui.small_button(t("Copiar", "Copy")).clicked() {
                ui.ctx().copy_text(snippet.clone());
            }
        });
        ui.label(RichText::new(&snippet).font(theme::mono(10.0)).color(p.fg));
    }
}

fn heatmap(ui: &mut egui::Ui, p: &Palette, days: &[u32]) {
    const CELL: f32 = 7.0;
    const GAP: f32 = 2.0;
    let weeks = ((ui.available_width() + GAP) / (CELL + GAP)).floor().max(1.0) as usize;
    let shown = &days[days.len().saturating_sub(weeks * 7)..];
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 7.0 * (CELL + GAP)),
        egui::Sense::hover(),
    );
    let max = shown.iter().copied().max().unwrap_or(0).max(1) as f32;
    for (i, &n) in shown.iter().enumerate() {
        let (col, row) = ((i / 7) as f32, (i % 7) as f32);
        let min = rect.min + egui::vec2(col * (CELL + GAP), row * (CELL + GAP));
        let color = if n == 0 {
            p.border
        } else {
            p.border.lerp_to_gamma(p.brand, 0.35 + 0.65 * n as f32 / max)
        };
        ui.painter()
            .rect_filled(egui::Rect::from_min_size(min, egui::vec2(CELL, CELL)), 2, color);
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
    fn snippets_escape_paths() {
        let s = claude_snippet(r"C:\Program Files\di.exe");
        assert!(s.contains(r#"\"C:\\Program Files\\di.exe\" hook claude"#));
        assert_eq!(
            codex_snippet("/usr/bin/di"),
            r#"notify = ["/usr/bin/di", "hook", "codex"]"#
        );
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
