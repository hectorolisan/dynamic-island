use serde::{Deserialize, Serialize};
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
    // Debug builds can use another folder, away from the notes of the installed app.
    if cfg!(debug_assertions)
        && let Some(dir) = std::env::var_os("ISLAND_DATA")
    {
        return dir.into();
    }
    dirs().map_or_else(std::env::temp_dir, |d| d.data_dir().to_path_buf())
}

/// Creates `dir` readable only by the user on Unix: events and limits hold snippets of agent output.
pub fn create_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn ensure_data_dir() {
    let _ = create_private_dir(&data_dir());
}

pub fn parse(text: &str) -> Config {
    toml::from_str(text).unwrap_or_default()
}

pub fn load() -> Config {
    let path = config_path();
    if let Some(p) = &path {
        restrict_file(p);
    }
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// `config.toml` may hold a GitHub token: drop group/other access on Unix.
fn restrict_file(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
        {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(meta.permissions().mode() & 0o700));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// UI choices written by the app itself (`state.toml` in the data dir), kept apart from the user's config.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct State {
    pub accent: String,
    /// `es`, `en` or empty to follow the OS.
    pub lang: String,
    /// `light`, `dark` or empty to follow the OS.
    pub theme: String,
    /// `left`, `right` or empty for top center.
    pub position: String,
    /// Sit below the tabs of a maximized browser.
    pub lowered: bool,
    /// How alerts come into the pill: `side`, `none` or empty for from below.
    pub toast: String,
    /// Tab keys (`Tab::key`) left out of the island.
    pub hidden: Vec<String>,
    /// Stay on screen over fullscreen apps.
    pub over_fullscreen: bool,
    /// Count the time spent in each app.
    pub usage: bool,
    /// City of the weather; none means no weather and no connection for it.
    pub place: Option<crate::weather::Place>,
}

pub fn remove(name: &str) {
    let _ = std::fs::remove_file(data_dir().join(name));
}

/// Reads a JSON list the app keeps in the data dir (`pins.json`, ...). A broken file is set aside as `*.broken`, so the
/// next save does not destroy what it held.
pub fn load_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    let path = data_dir().join(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return T::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        let _ = std::fs::rename(&path, path.with_extension("broken"));
        T::default()
    })
}

/// Writes through a temp file, so a crash never leaves half a file.
pub fn save_json<T: Serialize>(name: &str, value: &T) {
    let Ok(text) = serde_json::to_string(value) else { return };
    ensure_data_dir();
    let path = data_dir().join(name);
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

pub fn parse_state(text: &str) -> State {
    toml::from_str(text).unwrap_or_default()
}

pub fn load_state() -> State {
    std::fs::read_to_string(data_dir().join("state.toml"))
        .map(|t| parse_state(&t))
        .unwrap_or_default()
}

pub fn save_state(state: &State) {
    let Ok(text) = toml::to_string(state) else { return };
    ensure_data_dir();
    let _ = std::fs::write(data_dir().join("state.toml"), text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_dir_is_user_only() {
        let dir = std::env::temp_dir()
            .join(format!("di-private-{}", std::process::id()))
            .join("data");
        create_private_dir(&dir).unwrap();
        assert!(dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn config_file_is_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let file = std::env::temp_dir().join(format!("di-config-{}.toml", std::process::id()));
        std::fs::write(&file, "").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        restrict_file(&file);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn parses_optional_fields() {
        assert_eq!(parse("").github_token, None);
        assert_eq!(parse("github_token = \"abc\"").github_token.as_deref(), Some("abc"));
        assert_eq!(parse("not = [valid"), Config::default());
    }

    #[test]
    fn state_roundtrip() {
        let state = State {
            accent: "teal".into(),
            lang: "en".into(),
            theme: "dark".into(),
            position: "left".into(),
            lowered: true,
            toast: "side".into(),
            hidden: vec!["media".into()],
            over_fullscreen: true,
            usage: true,
            place: Some(crate::weather::Place {
                name: "Las Palmas".into(),
                latitude: 28.1,
                longitude: -15.4,
            }),
        };
        assert_eq!(parse_state(&toml::to_string(&state).unwrap()), state);
        assert_eq!(parse_state("garbage ="), State::default());
    }
}
