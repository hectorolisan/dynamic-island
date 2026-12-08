use super::{Command, NowPlaying};
use std::process::Command as Process;

// MediaRemote is closed to third-party apps since macOS 15.4: ask Spotify and Music directly.
const PLAYERS: [(&str, &str); 2] = [("Spotify", "Spotify"), ("Music", "Música")];

fn script(app: &str, label: &str) -> String {
    format!(
        "if application \"{app}\" is running then\n tell application \"{app}\"\n  if player state is not stopped then return (name of current track) & tab & (artist of current track) & tab & (player state as string) & tab & \"{label}\"\n end tell\nend if\nreturn \"\""
    )
}

fn osascript(src: &str) -> Option<String> {
    let out = Process::new("osascript").arg("-e").arg(src).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    || {
        let found: Vec<NowPlaying> = PLAYERS
            .iter()
            .filter_map(|(app, label)| super::parse_tabbed(&osascript(&script(app, label))?))
            .collect();
        found.iter().find(|np| np.playing).or(found.first()).cloned()
    }
}

pub fn send(cmd: Command, np: &NowPlaying) {
    let Some((app, _)) = PLAYERS.iter().find(|(_, label)| *label == np.app) else {
        return;
    };
    let verb = match cmd {
        Command::Previous => "previous track",
        Command::Toggle => "playpause",
        Command::Next => "next track",
    };
    osascript(&format!("tell application \"{app}\" to {verb}"));
}
