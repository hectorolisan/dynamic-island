//! Claude Code alerts without hooks: every running session keeps its status in `<claude dir>/sessions/<pid>.json`.

use crate::i18n::t;
use crate::notify::{Event, Kind, Source, project, short};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Undocumented file, same values as `claude agents --json`: a field that goes missing only means no alert.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Session {
    session_id: String,
    started_at: i64,
    cwd: String,
    name: String,
    status: String,
    waiting_for: Option<String>,
    status_updated_at: i64,
}

#[derive(Default)]
pub struct Watcher {
    /// Last status and its time by session and start: a resumed session begins idle, and that is not a finished turn.
    last: HashMap<(String, i64), (String, i64)>,
}

impl Watcher {
    pub fn poll(&mut self, now: DateTime<Utc>) -> Vec<Event> {
        let Ok(files) = fs::read_dir(claude_dir().join("sessions")) else {
            return Vec::new();
        };
        files
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|x| x == "json"))
            // Caught half written: the next poll reads it.
            .filter_map(|f| serde_json::from_slice(&fs::read(f.path()).ok()?).ok())
            .filter_map(|s| self.step(s, now))
            .collect()
    }

    fn step(&mut self, s: Session, now: DateTime<Utc>) -> Option<Event> {
        // The user opened that dialog.
        if s.waiting_for.as_deref() == Some("dialog open") {
            return None;
        }
        let current = (s.status.clone(), s.status_updated_at);
        let before = self.last.insert((s.session_id, s.started_at), current.clone())?;
        let (kind, title, about) = match s.status.as_str() {
            "idle" if before.0 == "busy" => (Kind::Done, t("Claude terminó", "Claude finished"), s.name.as_str()),
            "waiting" if before != current => (
                Kind::Waiting,
                t("Claude espera", "Claude is waiting"),
                match s.waiting_for.as_deref() {
                    Some("input needed") => t("tiene una pregunta", "has a question"),
                    _ => t("necesita tu permiso", "needs your permission"),
                },
            ),
            _ => return None,
        };
        let detail = [project(Some(&s.cwd)), short(about, 80)];
        Some(Event {
            ts: now,
            source: Source::Claude,
            kind,
            title: title.to_owned(),
            detail: detail
                .into_iter()
                .filter(|d| !d.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
        })
    }
}

pub fn claude_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(
        || std::env::home_dir().unwrap_or_default().join(".claude"),
        PathBuf::from,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Titles and details of the alerts a list of (status, waiting for, time) gives.
    fn run(steps: &[(&str, Option<&str>, i64)]) -> Vec<(String, String)> {
        let mut w = Watcher::default();
        steps
            .iter()
            .filter_map(|(status, waiting_for, at)| {
                let json = serde_json::json!({
                    "pid": 7, "sessionId": "a", "startedAt": 1, "cwd": "/home/u/island", "name": "Fix login",
                    "status": status, "waitingFor": waiting_for, "statusUpdatedAt": at
                });
                w.step(serde_json::from_value(json).unwrap(), Utc::now())
            })
            .map(|e| (e.title, e.detail))
            .collect()
    }

    #[test]
    fn a_finished_turn_alerts_once() {
        let got = run(&[
            ("busy", None, 1),
            ("busy", None, 1),
            ("idle", None, 2),
            ("idle", None, 2),
        ]);
        assert_eq!(got, [("Claude terminó".to_owned(), "island · Fix login".to_owned())]);
    }

    #[test]
    fn what_was_there_at_the_start_is_not_news() {
        assert!(run(&[("idle", None, 1), ("busy", None, 2)]).is_empty());
        assert!(run(&[("waiting", Some("permission prompt"), 1)]).is_empty());
    }

    #[test]
    fn every_question_alerts() {
        let got = run(&[
            ("busy", None, 1),
            ("waiting", Some("permission prompt"), 2),
            ("waiting", Some("permission prompt"), 2),
            ("waiting", Some("input needed"), 3),
            ("busy", None, 4),
        ]);
        let details: Vec<_> = got.iter().map(|(_, d)| d.as_str()).collect();
        assert_eq!(details, ["island · necesita tu permiso", "island · tiene una pregunta"]);
    }

    #[test]
    fn the_users_own_dialogs_and_answers_are_quiet() {
        assert!(
            run(&[
                ("idle", None, 1),
                ("waiting", Some("dialog open"), 2),
                ("idle", None, 3)
            ])
            .is_empty()
        );
        let denied = run(&[
            ("busy", None, 1),
            ("waiting", Some("permission prompt"), 2),
            ("idle", None, 3),
        ]);
        assert_eq!(denied.len(), 1);
    }

    #[test]
    fn an_unknown_format_is_quiet() {
        let mut w = Watcher::default();
        for _ in 0..2 {
            assert!(w.step(serde_json::from_str("{}").unwrap(), Utc::now()).is_none());
        }
    }
}
