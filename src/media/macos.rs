use super::{Chosen, Command, NowPlaying, Players, chosen};
use std::process::Command as Process;

// MediaRemote is closed to third-party apps since macOS 15.4: ask Spotify and Music directly.
// Third: how many units of `duration` make a second.
const PLAYERS: [(&str, &str, u32); 2] = [("Spotify", "Spotify", 1000), ("Music", "Música", 1)];

/// Whole seconds: decimals would come with the comma of some languages.
fn script(app: &str, label: &str, unit: u32) -> String {
    format!(
        "if application \"{app}\" is running then\n tell application \"{app}\"\n  if player state is not stopped then return (name of current track) & tab & (artist of current track) & tab & (player state as string) & tab & \"{label}\" & tab & (round (player position)) & tab & (round ((duration of current track) / {unit}))\n end tell\nend if\nreturn \"\""
    )
}

fn osascript(src: &str) -> Option<String> {
    let out = Process::new("osascript").arg("-e").arg(src).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn sampler(pick: Chosen) -> impl FnMut() -> Players {
    move || {
        let found: Vec<NowPlaying> = PLAYERS
            .iter()
            .filter_map(|(app, label, unit)| super::parse_tabbed(&osascript(&script(app, label, *unit))?))
            .collect();
        let choice = chosen(&pick, found.iter().map(|np| &np.source));
        let picked = choice.and_then(|c| found.iter().find(|np| np.source == c));
        let now = picked.or(found.iter().find(|np| np.playing)).or(found.first()).cloned();
        Players {
            list: found.into_iter().map(|np| (np.source, np.app)).collect(),
            now,
        }
    }
}

pub fn send(cmd: Command, np: &NowPlaying) {
    let Some((app, ..)) = PLAYERS.iter().find(|(_, label, _)| *label == np.app) else {
        return;
    };
    let verb = match cmd {
        Command::Previous => "previous track".to_owned(),
        Command::Toggle => "playpause".to_owned(),
        Command::Next => "next track".to_owned(),
        Command::Seek(secs) => format!("set player position to {}", secs as u64),
    };
    osascript(&format!("tell application \"{app}\" to {verb}"));
}
