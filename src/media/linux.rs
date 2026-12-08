use super::{Command, NowPlaying, app_name};
use mpris::{PlaybackStatus, PlayerFinder};

pub fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    let finder = PlayerFinder::new().ok();
    move || {
        let player = finder.as_ref()?.find_active().ok()?;
        let meta = player.get_metadata().ok()?;
        Some(NowPlaying {
            title: meta.title().unwrap_or_default().to_owned(),
            artist: meta.artists().map(|a| a.join(", ")).unwrap_or_default(),
            app: app_name(player.identity()),
            playing: player.get_playback_status().ok() == Some(PlaybackStatus::Playing),
            source: String::new(),
            art: None,
        })
    }
}

pub fn send(cmd: Command, _np: &NowPlaying) {
    let Some(player) = PlayerFinder::new().ok().and_then(|f| f.find_active().ok()) else {
        return;
    };
    let _ = match cmd {
        Command::Previous => player.previous(),
        Command::Toggle => player.play_pause(),
        Command::Next => player.next(),
    };
}
