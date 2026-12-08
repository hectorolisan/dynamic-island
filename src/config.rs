use serde::Deserialize;
use std::path::PathBuf;

/// `config.toml` in the OS config dir. Every field is optional.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Classic token with `notifications` and `read:user` scopes; falls back to `GITHUB_TOKEN` or `gh auth token`.
    pub github_token: Option<String>,
}

fn dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("dev", "hectorolisan", "dynamic-island")
}

pub fn config_path() -> Option<PathBuf> {
    dirs().map(|d| d.config_dir().join("config.toml"))
}

pub fn data_dir() -> PathBuf {
    dirs().map_or_else(std::env::temp_dir, |d| d.data_dir().to_path_buf())
}

pub fn parse(text: &str) -> Config {
    toml::from_str(text).unwrap_or_default()
}

pub fn load() -> Config {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_optional_fields() {
        assert_eq!(parse("").github_token, None);
        assert_eq!(parse("github_token = \"abc\"").github_token.as_deref(), Some("abc"));
        assert_eq!(parse("not = [valid"), Config::default());
    }
}
