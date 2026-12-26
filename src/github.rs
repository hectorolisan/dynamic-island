use crate::i18n::t;
use crate::notify::{Event, Kind, Source};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const API: &str = "https://api.github.com";
const CALENDAR: &str = "query { viewer { contributionsCollection { contributionCalendar { totalContributions weeks { contributionDays { contributionCount } } } } } }";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    /// Contributions in the last year and one count per day, oldest first, from a Sunday to today. None until GitHub answers.
    pub calendar: Option<(u32, Vec<u32>)>,
    pub notifications: Vec<Event>,
}

impl Activity {
    /// A failed request (`None`) keeps what was there.
    fn update(&mut self, calendar: Option<(u32, Vec<u32>)>, notifications: Option<Vec<Event>>) {
        if calendar.is_some() {
            self.calendar = calendar;
        }
        if let Some(notifications) = notifications {
            self.notifications = notifications;
        }
    }
}

pub fn parse_calendar(v: &Value) -> Option<(u32, Vec<u32>)> {
    let cal = v.pointer("/data/viewer/contributionsCollection/contributionCalendar")?;
    let total = cal.get("totalContributions")?.as_u64()? as u32;
    let days = cal
        .get("weeks")?
        .as_array()?
        .iter()
        .filter_map(|w| w.get("contributionDays")?.as_array())
        .flatten()
        .map(|d| d.get("contributionCount").and_then(Value::as_u64).unwrap_or(0) as u32)
        .collect();
    Some((total, days))
}

fn subject_label(kind: &str) -> &str {
    match kind {
        "PullRequest" => "PR",
        "Issue" => "Issue",
        "CheckSuite" | "WorkflowRun" => "Actions",
        "Release" => "Release",
        "Discussion" => t("Discusión", "Discussion"),
        other => other,
    }
}

pub fn parse_notifications(v: &Value) -> Vec<Event> {
    let Some(items) = v.as_array() else { return Vec::new() };
    items
        .iter()
        .filter_map(|n| {
            let subject = n.get("subject")?;
            let ts = DateTime::parse_from_rfc3339(n.get("updated_at")?.as_str()?)
                .ok()?
                .with_timezone(&Utc);
            let repo = n
                .pointer("/repository/full_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let kind = subject.get("type").and_then(Value::as_str).unwrap_or_default();
            Some(Event {
                ts,
                source: Source::GitHub,
                kind: Kind::Info,
                title: format!("{} · {}", subject_label(kind), repo),
                detail: subject
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect()
}

/// First absolute `dir/name` that exists. Relative entries would resolve against the working dir.
pub fn find_in(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn gh_token() -> Option<String> {
    // Resolve from PATH ourselves: on Windows `Command` checks our own exe folder first,
    // so a `gh.exe` dropped next to a downloaded binary would run.
    let name = if cfg!(windows) { "gh.exe" } else { "gh" };
    let mut cmd = Command::new(find_in(&std::env::var_os("PATH")?, name)?);
    cmd.args(["auth", "token"]);
    crate::system::hide_console(&mut cmd);
    let out = cmd.output().ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !token.is_empty()).then_some(token)
}

/// HTTP client on the OS TLS stack and trust store: no bundled crypto or root certs.
pub fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into()
}

pub struct Client {
    token: String,
    agent: ureq::Agent,
}

impl Client {
    /// Token from config, then `GITHUB_TOKEN`, then the GitHub CLI.
    pub fn new(configured: Option<String>) -> Option<Self> {
        let token = configured
            .or_else(|| std::env::var("GITHUB_TOKEN").ok())
            .filter(|t| !t.is_empty())
            .or_else(gh_token)?;
        Some(Self { token, agent: agent() })
    }

    fn auth(&self) -> String {
        format!("Bearer {}", self.token)
    }

    fn get(&self, path: &str) -> Option<Value> {
        self.agent
            .get(format!("{API}{path}"))
            .header("Authorization", self.auth())
            .header("User-Agent", "dynamic-island")
            .header("Accept", "application/vnd.github+json")
            .call()
            .ok()?
            .body_mut()
            .read_json()
            .ok()
    }

    fn graphql(&self, query: &str) -> Option<Value> {
        self.agent
            .post(format!("{API}/graphql"))
            .header("Authorization", self.auth())
            .header("User-Agent", "dynamic-island")
            .send_json(json!({ "query": query }))
            .ok()?
            .body_mut()
            .read_json()
            .ok()
    }

    pub fn fetch(&self, activity: &mut Activity) {
        let calendar = self.graphql(CALENDAR).as_ref().and_then(parse_calendar);
        let notifications = self.get("/notifications").as_ref().map(parse_notifications);
        activity.update(calendar, notifications);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_contribution_calendar() {
        let v = json!({"data":{"viewer":{"contributionsCollection":{"contributionCalendar":{
            "totalContributions": 5,
            "weeks": [{"contributionDays":[{"contributionCount":1},{"contributionCount":0}]},
                      {"contributionDays":[{"contributionCount":4}]}]}}}}});
        assert_eq!(parse_calendar(&v), Some((5, vec![1, 0, 4])));
        assert_eq!(parse_calendar(&json!({"errors": []})), None);
    }

    #[test]
    fn a_failed_request_keeps_the_last_data() {
        let mut a = Activity::default();
        a.update(None, None);
        assert_eq!(a.calendar, None, "unknown is not zero");
        let event = parse_notifications(&json!([{"updated_at": "2026-12-08T09:00:00Z", "subject": {}}]));
        a.update(Some((5, vec![1, 4])), Some(event));
        let before = a.clone();
        a.update(None, None);
        assert_eq!(a, before);
        a.update(None, Some(Vec::new()));
        assert_eq!((a.calendar.is_some(), a.notifications.len()), (true, 0));
    }

    #[test]
    fn finds_gh_only_in_absolute_path_entries() {
        let dir = std::env::temp_dir().join(format!("di-gh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("gh-test"), "").unwrap();
        let path = std::env::join_paths([PathBuf::from("relative"), dir.clone()]).unwrap();
        assert_eq!(find_in(&path, "gh-test"), Some(dir.join("gh-test")));
        assert_eq!(find_in(&path, "missing"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn parses_notifications() {
        let v = json!([{
            "updated_at": "2026-12-08T09:00:00Z",
            "repository": {"full_name": "hectorolisan/dynamic-island"},
            "subject": {"title": "CI failed", "type": "CheckSuite"}
        }, {"bad": true}]);
        let events = parse_notifications(&v);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Actions · hectorolisan/dynamic-island");
        assert_eq!(events[0].detail, "CI failed");
    }
}
