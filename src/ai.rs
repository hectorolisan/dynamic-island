use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone, Utc};
use eframe::egui::{self, RichText};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub used_percent: f64,
    pub window_minutes: Option<i64>,
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limits {
    pub primary: Option<Window>,
    pub secondary: Option<Window>,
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

/// Re-reads only files whose mtime changed since the last poll.
#[derive(Default)]
struct Reader {
    cache: HashMap<PathBuf, (SystemTime, Parsed)>,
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
            let stale = self.cache.get(&path).is_none_or(|(m, _)| *m != modified);
            if stale {
                let parsed = fs::read_to_string(&path)
                    .map(|t| parse_file(agent, &t))
                    .unwrap_or_default();
                self.cache.insert(path.clone(), (modified, parsed));
            }
            let (recs, limits) = &self.cache[&path].1;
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
    move || Usage {
        claude: reader.scan(Agent::Claude, &claude),
        codex: reader.scan(Agent::Codex, &codex),
    }
}

pub struct Ai {
    data: Shared<Usage>,
}

impl Ai {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            data: poll::spawn(ctx, Duration::from_secs(30), sampler),
        }
    }

    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) {
        let usage = self.data.get();
        ui.columns(2, |cols| {
            agent_card(&mut cols[0], p, Agent::Claude, &usage.claude);
            agent_card(&mut cols[1], p, Agent::Codex, &usage.codex);
        });
    }
}

fn reset_label(w: &Window) -> String {
    let span = match w.window_minutes {
        Some(m) if m <= 300 => "5 h".to_owned(),
        Some(m) if m >= 10_000 => "Semana".to_owned(),
        Some(m) => format!("{} h", m / 60),
        None => "Límite".to_owned(),
    };
    let reset = w
        .resets_at
        .and_then(|t| Local.timestamp_opt(t, 0).single())
        .map(|t| format!(" · reinicia {}", t.format("%d/%m %H:%M")))
        .unwrap_or_default();
    format!("{span}: {:.0}%{reset}", w.used_percent)
}

fn agent_card(ui: &mut egui::Ui, p: &Palette, agent: Agent, u: &AgentUsage) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(10)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(agent.label()).color(p.fg));
                let (dot, state) = match (u.found, u.active) {
                    (false, _) => (p.border, "No instalado"),
                    (true, true) => (p.brand, "Activo"),
                    (true, false) => (p.muted, "Inactivo"),
                };
                ui.label(RichText::new(format!("● {state}")).small().color(dot));
            });
            ui.label(
                RichText::new(fmt_tokens(u.summary.today))
                    .font(egui::FontId::new(26.0, theme::pixel()))
                    .color(p.fg),
            );
            ui.label(
                RichText::new(format!("hoy · {} esta semana", fmt_tokens(u.summary.week)))
                    .small()
                    .color(p.muted),
            );
            bars(ui, p, &u.summary.days);
            match &u.limits {
                Some(l) => {
                    for w in [&l.primary, &l.secondary].into_iter().flatten() {
                        ui.label(RichText::new(reset_label(w)).font(theme::mono(10.0)).color(p.muted));
                        ui.add(
                            egui::ProgressBar::new((w.used_percent / 100.0) as f32)
                                .desired_height(4.0)
                                .fill(p.brand),
                        );
                    }
                }
                None => {
                    ui.label(RichText::new("Límites no disponibles en local").small().color(p.muted));
                }
            }
        });
}

fn bars(ui: &mut egui::Ui, p: &Palette, days: &[u64; 7]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::hover());
    let max = days.iter().copied().max().unwrap_or(0).max(1) as f32;
    let w = rect.width() / 7.0;
    for (i, &d) in days.iter().enumerate() {
        let h = (d as f32 / max * rect.height()).max(2.0);
        let x = rect.left() + i as f32 * w;
        let bar = egui::Rect::from_min_max(
            egui::pos2(x + 2.0, rect.bottom() - h),
            egui::pos2(x + w - 2.0, rect.bottom()),
        );
        ui.painter()
            .rect_filled(bar, 2, if i == 6 { p.brand } else { p.border });
    }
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
        assert_eq!(reset_label(&w), "5 h: 42%");
    }
}
