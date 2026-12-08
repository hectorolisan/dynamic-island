//! Claude subscription limits from the endpoint Claude Code's `/usage` reads, signed in with its OAuth login.
use crate::ai::{Limits, Window};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";

fn credentials_path() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map_or_else(|| home.join(".claude"), PathBuf::from)
        .join(".credentials.json")
}

/// `five_hour` / `seven_day`: `utilization` in percent, `resets_at` as RFC 3339.
pub fn parse_usage(v: &Value) -> Option<Limits> {
    let window = |key: &str, minutes| {
        let w = v.get(key)?;
        Some(Window {
            used_percent: w.get("utilization")?.as_f64()?,
            window_minutes: Some(minutes),
            resets_at: w
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.timestamp()),
        })
    };
    let l = Limits {
        primary: window("five_hour", 300),
        secondary: window("seven_day", 10_080),
    };
    (l.primary.is_some() || l.secondary.is_some()).then_some(l)
}

/// Access token is missing or expires within a minute.
pub fn expired(creds: &Value, now_ms: i64) -> bool {
    creds
        .pointer("/claudeAiOauth/expiresAt")
        .and_then(Value::as_i64)
        .is_none_or(|t| t - 60_000 <= now_ms)
}

/// Stores a refreshed token pair, keeping every other field.
pub fn apply_refresh(creds: &mut Value, resp: &Value, now_ms: i64) -> Option<()> {
    let o = creds.get_mut("claudeAiOauth")?.as_object_mut()?;
    o.insert("accessToken".into(), resp.get("access_token")?.clone());
    if let Some(r) = resp.get("refresh_token") {
        o.insert("refreshToken".into(), r.clone());
    }
    let secs = resp.get("expires_in").and_then(Value::as_i64).unwrap_or(3600);
    o.insert("expiresAt".into(), json!(now_ms + secs * 1000));
    Some(())
}

/// Refreshes like Claude Code does and writes the rotated tokens back so its CLI keeps working.
fn refresh(agent: &ureq::Agent, path: &Path, creds: &mut Value) -> Option<()> {
    let o = creds.get("claudeAiOauth")?;
    let scope = o
        .get("scopes")
        .and_then(Value::as_array)
        .map(|s| s.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let resp: Value = agent
        .post(TOKEN_URL)
        .header("User-Agent", "dynamic-island")
        .send_json(json!({
            "grant_type": "refresh_token",
            "refresh_token": o.get("refreshToken")?,
            "client_id": CLIENT_ID,
            "scope": scope,
        }))
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    apply_refresh(creds, &resp, Utc::now().timestamp_millis())?;
    let tmp = path.with_extension("json.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    std::io::Write::write_all(
        &mut opts.open(&tmp).ok()?,
        serde_json::to_string(creds).ok()?.as_bytes(),
    )
    .ok()?;
    fs::rename(&tmp, path).ok()
}

/// `None` without a Claude Code login file (macOS keeps it in the Keychain) or when offline.
pub fn fetch(agent: &ureq::Agent) -> Option<Limits> {
    let path = credentials_path();
    let mut creds: Value = serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?;
    if expired(&creds, Utc::now().timestamp_millis()) {
        refresh(agent, &path, &mut creds)?;
    }
    let token = creds.pointer("/claudeAiOauth/accessToken")?.as_str()?;
    let v: Value = agent
        .get(USAGE_URL)
        .header("Authorization", format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("User-Agent", "dynamic-island")
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    parse_usage(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usage_response() {
        let v = json!({
            "five_hour": {"utilization": 10.0, "resets_at": "2026-12-08T20:10:00+00:00"},
            "seven_day": {"utilization": 5.0, "resets_at": null},
            "seven_day_opus": null
        });
        let l = parse_usage(&v).unwrap();
        let five = l.primary.unwrap();
        assert_eq!((five.used_percent, five.window_minutes), (10.0, Some(300)));
        assert_eq!(five.resets_at, Some(1_796_760_600));
        assert_eq!(l.secondary.unwrap().resets_at, None);
        assert_eq!(parse_usage(&json!({"five_hour": null})), None);
    }

    #[test]
    fn detects_expired_token() {
        let creds = json!({"claudeAiOauth": {"expiresAt": 100_000}});
        assert!(!expired(&creds, 0));
        assert!(expired(&creds, 50_000));
        assert!(expired(&json!({}), 0));
    }

    #[test]
    fn refresh_keeps_other_fields() {
        let mut creds = json!({
            "mcpOAuth": {"x": 1},
            "claudeAiOauth": {"accessToken": "old", "refreshToken": "r1", "expiresAt": 0, "scopes": ["a"]}
        });
        let resp = json!({"access_token": "new", "refresh_token": "r2", "expires_in": 10});
        apply_refresh(&mut creds, &resp, 1_000).unwrap();
        let o = &creds["claudeAiOauth"];
        assert_eq!(
            (o["accessToken"].as_str(), o["refreshToken"].as_str()),
            (Some("new"), Some("r2"))
        );
        assert_eq!(o["expiresAt"], 11_000);
        assert_eq!(creds["mcpOAuth"]["x"], 1);
        assert_eq!(o["scopes"][0], "a");
    }
}
