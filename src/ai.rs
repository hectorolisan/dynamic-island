use crate::config;
use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone, Utc};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const ACTIVE_FOR: Duration = Duration::from_secs(120);
const LOOKBACK: Duration = Duration::from_secs(8 * 24 * 3600);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub ts: DateTime<Utc>,
    pub tokens: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used_percent: f64,
    pub window_minutes: Option<i64>,
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub primary: Option<Window>,
    pub secondary: Option<Window>,
}

impl Limits {
    /// Drops windows whose reset time has passed.
    pub fn current(mut self, now: i64) -> Option<Self> {
        let live = |w: &Option<Window>| w.as_ref().is_some_and(|w| w.resets_at.is_none_or(|t| t > now));
        if !live(&self.primary) {
            self.primary = None;
        }
        if !live(&self.secondary) {
            self.secondary = None;
        }
        (self.primary.is_some() || self.secondary.is_some()).then_some(self)
    }
}

fn status_window(v: Option<&Value>, minutes: i64) -> Option<Window> {
    let v = v?;
    Some(Window {
        used_percent: v.get("used_percentage")?.as_f64()?,
        window_minutes: Some(minutes),
        resets_at: v.get("resets_at").and_then(Value::as_i64),
    })
}

/// Claude Code status line input: `rate_limits` (subscribers only) and the line to print back.
pub fn from_statusline(json: &str) -> (Option<Limits>, String) {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return (None, String::new());
    };
    let model = v
        .pointer("/model/display_name")
        .and_then(Value::as_str)
        .unwrap_or("Claude");
    let limits = v.get("rate_limits").map(|r| Limits {
        primary: status_window(r.get("five_hour"), 300),
        secondary: status_window(r.get("seven_day"), 10_080),
    });
    let mut line = model.to_owned();
    if let Some(l) = &limits {
        for (label, w) in [("5h", &l.primary), ("7d", &l.secondary)] {
            if let Some(w) = w {
                line.push_str(&format!(" · {label} {:.0}%", w.used_percent));
            }
        }
    }
    (limits.filter(|l| l.primary.is_some() || l.secondary.is_some()), line)
}

fn limits_path() -> PathBuf {
    config::data_dir().join("claude-limits.json")
}

/// `dynamic-island hook statusline`: stores Claude limits and prints a short status line.
pub fn statusline_hook(input: &str) {
    let (limits, line) = from_statusline(input);
    if let Some(l) = limits
        && let Ok(text) = serde_json::to_string(&l)
    {
        config::ensure_data_dir();
        let _ = fs::write(limits_path(), text);
    }
    println!("{line}");
}

fn claude_limits() -> Option<Limits> {
    let text = fs::read_to_string(limits_path()).ok()?;
    serde_json::from_str::<Limits>(&text)
        .ok()?
        .current(Utc::now().timestamp())
}

fn num(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn timestamp(v: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.get("timestamp")?.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Claude Code logs one line per content block: the key dedupes them.
pub fn parse_claude(line: &str) -> Option<(String, Record)> {
    // Most lines are messages without usage, and long: skip them before parsing.
    if !line.contains("\"usage\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let msg = v.get("message")?;
    let usage = msg.get("usage")?;
    let key = format!(
        "{}:{}",
        msg.get("id").and_then(Value::as_str).unwrap_or_default(),
        v.get("requestId").and_then(Value::as_str).unwrap_or_default()
    );
    let tokens = [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .iter()
    .map(|k| num(usage, k))
    .sum();
    Some((
        key,
        Record {
            ts: timestamp(&v)?,
            tokens,
        },
    ))
}

fn window(v: Option<&Value>) -> Option<Window> {
    let v = v?;
    Some(Window {
        used_percent: v.get("used_percent")?.as_f64()?,
        window_minutes: v.get("window_minutes").and_then(Value::as_i64),
        resets_at: v.get("resets_at").and_then(Value::as_i64),
    })
}

/// Codex rollout `token_count` event: per-turn tokens and the latest rate limits.
pub fn parse_codex(line: &str) -> Option<(Record, Option<Limits>)> {
    if !line.contains("\"token_count\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let payload = v.get("payload")?;
    if payload.get("type")?.as_str()? != "token_count" {
        return None;
    }
    let tokens = payload
        .get("info")
        .and_then(|i| i.get("last_token_usage"))
        .map_or(0, |u| num(u, "total_tokens"));
    let limits = payload.get("rate_limits").filter(|l| !l.is_null()).map(|l| Limits {
        primary: window(l.get("primary")),
        secondary: window(l.get("secondary")),
    });
    Some((
        Record {
            ts: timestamp(&v)?,
            tokens,
        },
        limits,
    ))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub today: u64,
    pub week: u64,
    /// Oldest first, last entry is today.
    pub days: [u64; 7],
}

pub fn summarize<'a>(records: impl IntoIterator<Item = &'a Record>, today: NaiveDate) -> Summary {
    let monday = today - Days::new(u64::from(today.weekday().num_days_from_monday()));
    let mut s = Summary::default();
    for r in records {
        let day = r.ts.with_timezone(&Local).date_naive();
        if day == today {
            s.today += r.tokens;
        }
        if day >= monday && day <= today {
            s.week += r.tokens;
        }
        let ago = (today - day).num_days();
        if (0..7).contains(&ago) {
            s.days[6 - ago as usize] += r.tokens;
        }
    }
    s
}

pub fn fmt_tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentUsage {
    pub summary: Summary,
    pub active: bool,
    pub limits: Option<Limits>,
    pub found: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub claude: AgentUsage,
    pub codex: AgentUsage,
}

fn jsonl_files(dir: &Path, out: &mut Vec<(PathBuf, SystemTime)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            jsonl_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "jsonl")
            && let Ok(modified) = meta.modified()
            && modified.elapsed().is_ok_and(|age| age < LOOKBACK)
        {
            out.push((path, modified));
        }
    }
}

type Parsed = (Vec<(String, Record)>, Option<(DateTime<Utc>, Limits)>);

/// What was already read of a log: they only grow, and the big ones reach tens of MB.
#[derive(Default)]
struct Log {
    modified: Option<SystemTime>,
    /// Bytes read, up to the end of the last whole line.
    read: u64,
    parsed: Parsed,
}

impl Log {
    fn update(&mut self, agent: Agent, path: &Path) -> std::io::Result<()> {
        let mut file = fs::File::open(path)?;
        if file.metadata()?.len() < self.read {
            *self = Self::default();
        }
        file.seek(SeekFrom::Start(self.read))?;
        let mut new = Vec::new();
        file.read_to_end(&mut new)?;
        // The last line may be half written: leave it for the next time.
        new.truncate(new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
        let (recs, limits) = parse_file(agent, &String::from_utf8_lossy(&new));
        self.read += new.len() as u64;
        self.parsed.0.extend(recs);
        if limits.is_some() {
            self.parsed.1 = limits;
        }
        Ok(())
    }
}

/// Reads only what was added to the files whose mtime changed since the last poll.
#[derive(Default)]
struct Reader {
    cache: HashMap<PathBuf, Log>,
}

impl Reader {
    fn scan(&mut self, agent: Agent, root: &Path) -> AgentUsage {
        let mut files = Vec::new();
        jsonl_files(root, &mut files);
        self.cache.retain(|p, _| files.iter().any(|(f, _)| f == p));
        let mut usage = AgentUsage {
            found: root.exists(),
            active: files.iter().any(|(_, m)| m.elapsed().is_ok_and(|a| a < ACTIVE_FOR)),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        let mut latest: Option<(DateTime<Utc>, Limits)> = None;
        for (path, modified) in files {
            let log = self.cache.entry(path.clone()).or_default();
            if log.modified != Some(modified) && log.update(agent, &path).is_ok() {
                log.modified = Some(modified);
            }
            let (recs, limits) = &log.parsed;
            for (key, r) in recs {
                if key.is_empty() || seen.insert(key.clone()) {
                    records.push(r.clone());
                }
            }
            if let Some((ts, l)) = limits
                && latest.as_ref().is_none_or(|(t, _)| ts > t)
            {
                latest = Some((*ts, l.clone()));
            }
        }
        usage.summary = summarize(&records, Local::now().date_naive());
        usage.limits = latest.map(|(_, l)| l);
        usage
    }
}

fn parse_file(agent: Agent, text: &str) -> Parsed {
    let mut recs = Vec::new();
    let mut limits = None;
    for line in text.lines() {
        match agent {
            Agent::Claude => recs.extend(parse_claude(line)),
            Agent::Codex => {
                if let Some((r, l)) = parse_codex(line) {
                    if let Some(l) = l {
                        limits = Some((r.ts, l));
                    }
                    recs.push((String::new(), r));
                }
            }
        }
    }
    (recs, limits)
}

fn roots() -> (PathBuf, PathBuf) {
    let home = std::env::home_dir().unwrap_or_default();
    let claude = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), PathBuf::from);
    let codex = std::env::var_os("CODEX_HOME").map_or_else(|| home.join(".codex"), PathBuf::from);
    (claude.join("projects"), codex.join("sessions"))
}

fn sampler() -> impl FnMut() -> Usage {
    let (claude, codex) = roots();
    let mut reader = Reader::default();
    move || {
        let mut claude = reader.scan(Agent::Claude, &claude);
        claude.limits = claude_limits();
        Usage {
            claude,
            codex: reader.scan(Agent::Codex, &codex),
        }
    }
}

pub struct Ai {
    data: Shared<Usage>,
    claude_limits: Shared<Option<Limits>>,
}

impl Ai {
    pub fn new(ctx: &egui::Context) -> Self {
        // Long period: in practice it only fetches when the tab opens.
        let claude_limits = poll::spawn(ctx, Duration::from_secs(24 * 3600), false, || {
            let agent = crate::github::agent();
            move || crate::claude_api::fetch(&agent)
        });
        Self {
            data: poll::spawn(ctx, Duration::from_secs(30), false, sampler),
            claude_limits,
        }
    }

    /// Samples only while its tab is on screen.
    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
        self.claude_limits.set_active(on);
    }

    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) {
        let mut usage = self.data.get();
        if let Some(l) = self.claude_limits.get().and_then(|l| l.current(Utc::now().timestamp())) {
            usage.claude.limits = Some(l);
        }
        let agents: Vec<_> = [(Agent::Claude, &usage.claude), (Agent::Codex, &usage.codex)]
            .into_iter()
            .filter(|(_, u)| u.found)
            .collect();
        if agents.is_empty() {
            ui.label(RichText::new(t("No se encontró ningún agente", "No agents found")).color(p.muted));
            return;
        }
        ui.columns(agents.len(), |cols| {
            for (col, (agent, u)) in cols.iter_mut().zip(agents) {
                agent_card(col, p, agent, u);
            }
        });
    }
}

fn window_label(w: &Window) -> String {
    let limit = t("Límite", "Limit");
    match w.window_minutes {
        Some(m) if m <= 300 => format!("{limit} 5 h"),
        Some(m) if m >= 10_000 => t("Límite semanal", "Weekly limit").to_owned(),
        Some(m) => format!("{limit} {} h", m / 60),
        None => limit.to_owned(),
    }
}

fn reset_text(w: &Window) -> Option<String> {
    let at = Local.timestamp_opt(w.resets_at?, 0).single()?;
    Some(format!("{} {}", t("reinicia", "resets"), at.format("%d/%m %H:%M")))
}

fn agent_card(ui: &mut egui::Ui, p: &Palette, agent: Agent, u: &AgentUsage) {
    widgets::card(ui, p, 12, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(agent.label()).size(16.0).color(p.fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (color, state) = if u.active {
                    (p.tint("green"), t("Activo", "Active"))
                } else {
                    (p.muted, t("Inactivo", "Idle"))
                };
                widgets::badge(ui, state, color);
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Tokens hoy", "Tokens today")).small().color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let week = format!("{} {}", fmt_tokens(u.summary.week), t("esta semana", "this week"));
                ui.label(RichText::new(week).small().color(p.muted));
            });
        });
        ui.label(
            RichText::new(fmt_tokens(u.summary.today))
                .font(egui::FontId::new(32.0, theme::pixel()))
                .color(if p.multi { p.fg } else { p.brand }),
        );
        match &u.limits {
            Some(l) => {
                for w in [&l.primary, &l.secondary].into_iter().flatten() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(window_label(w)).small().color(p.muted));
                        if let Some(reset) = reset_text(w) {
                            ui.label(RichText::new(reset).font(theme::mono(9.0)).color(p.muted));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", w.used_percent))
                                    .small()
                                    .strong()
                                    .color(p.fg),
                            );
                        });
                    });
                    widgets::meter(ui, p, (w.used_percent / 100.0) as f32, p.brand);
                }
            }
            None if agent == Agent::Claude => {
                let hint = t(
                    "Límites: inicia sesión en Claude Code (ver README)",
                    "Limits: sign in to Claude Code (see README)",
                );
                ui.label(RichText::new(hint).small().color(p.muted));
            }
            None => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = r#"{"type":"assistant","timestamp":"2026-12-08T11:23:46.011Z","requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":50}}}"#;
    const CODEX: &str = r#"{"timestamp":"2026-12-08T10:00:00.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":900},"last_token_usage":{"total_tokens":300}},"rate_limits":{"primary":{"used_percent":42.5,"window_minutes":300,"resets_at":1796000000},"secondary":{"used_percent":10.0,"window_minutes":10080}}}}"#;

    #[test]
    fn parses_claude_usage() {
        let (key, r) = parse_claude(CLAUDE).unwrap();
        assert_eq!(key, "msg_1:req_1");
        assert_eq!(r.tokens, 1152);
        assert!(parse_claude(r#"{"type":"user","message":{"content":"hola"}}"#).is_none());
    }

    #[test]
    fn parses_codex_token_count() {
        let (r, l) = parse_codex(CODEX).unwrap();
        assert_eq!(r.tokens, 300);
        let l = l.unwrap();
        assert_eq!(l.primary.unwrap().used_percent, 42.5);
        assert_eq!(l.secondary.unwrap().window_minutes, Some(10080));
        assert!(parse_codex(r#"{"type":"event_msg","payload":{"type":"agent_message"}}"#).is_none());
    }

    #[test]
    fn grown_logs_are_read_from_where_they_were_left() {
        let line = |id: u32, tokens: u32| {
            format!(
                r#"{{"timestamp":"2026-12-22T10:00:00Z","requestId":"r","message":{{"id":"{id}","usage":{{"input_tokens":{tokens}}}}}}}"#
            )
        };
        let path = std::env::temp_dir().join(format!("island-log-{}.jsonl", std::process::id()));
        let tokens = |log: &Log| log.parsed.0.iter().map(|(_, r)| r.tokens).collect::<Vec<_>>();
        let mut log = Log::default();
        let second = line(2, 20);
        let (half, rest) = second.split_at(40);
        fs::write(&path, format!("{}\n{half}", line(1, 10))).unwrap();
        log.update(Agent::Claude, &path).unwrap();
        assert_eq!(tokens(&log), [10]);
        fs::write(&path, format!("{}\n{half}{rest}\n", line(1, 10))).unwrap();
        log.update(Agent::Claude, &path).unwrap();
        assert_eq!(tokens(&log), [10, 20]);
        // A shorter file is another one: start over.
        fs::write(&path, format!("{}\n", line(3, 5))).unwrap();
        log.update(Agent::Claude, &path).unwrap();
        assert_eq!(tokens(&log), [5]);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn claude_file_dedupes_blocks() {
        let text = format!("{CLAUDE}\n{CLAUDE}\nnot json");
        let (recs, _) = parse_file(Agent::Claude, &text);
        let unique: HashSet<_> = recs.iter().map(|(k, _)| k).collect();
        assert_eq!(unique.len(), 1);
    }

    #[test]
    fn summarizes_today_week_and_days() {
        let at = |d: u32| Record {
            ts: Local
                .with_ymd_and_hms(2026, 12, d, 12, 0, 0)
                .unwrap()
                .with_timezone(&Utc),
            tokens: 10,
        };
        // 2026-12-08 is a Tuesday: week starts on the 7th.
        let recs = [at(8), at(8), at(7), at(6), at(1)];
        let s = summarize(&recs, NaiveDate::from_ymd_opt(2026, 12, 8).unwrap());
        assert_eq!((s.today, s.week), (20, 30));
        assert_eq!(s.days, [0, 0, 0, 0, 10, 10, 20]);
    }

    #[test]
    fn formats_tokens() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(12_345), "12.3k");
        assert_eq!(fmt_tokens(2_500_000), "2.5M");
    }

    #[test]
    fn reset_labels() {
        let w = Window {
            used_percent: 42.4,
            window_minutes: Some(300),
            resets_at: None,
        };
        assert_eq!(window_label(&w), "Límite 5 h");
        assert_eq!(reset_text(&w), None);
        let week = Window {
            window_minutes: Some(10_080),
            ..w
        };
        assert_eq!(window_label(&week), "Límite semanal");
    }

    #[test]
    fn parses_statusline_limits() {
        let j = r#"{"model":{"display_name":"Opus"},"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1796000000},"seven_day":{"used_percentage":41.2,"resets_at":1796500000}}}"#;
        let (l, line) = from_statusline(j);
        let l = l.unwrap();
        assert_eq!(l.primary.as_ref().unwrap().window_minutes, Some(300));
        assert_eq!(l.secondary.as_ref().unwrap().used_percent, 41.2);
        assert_eq!(line, "Opus · 5h 24% · 7d 41%");
        let (none, line) = from_statusline(r#"{"model":{"display_name":"Sonnet"}}"#);
        assert_eq!((none, line.as_str()), (None, "Sonnet"));
    }

    #[test]
    fn expired_windows_are_dropped() {
        let w = |t| {
            Some(Window {
                used_percent: 1.0,
                window_minutes: Some(300),
                resets_at: Some(t),
            })
        };
        let l = Limits {
            primary: w(100),
            secondary: w(300),
        };
        assert_eq!(l.clone().current(200).unwrap().primary, None);
        assert_eq!(l.current(400), None);
    }
}
