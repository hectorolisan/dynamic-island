use super::{Chosen, Command, NowPlaying, Players, Timeline, app_name, chosen};
use mpris::{PlaybackStatus, Player, PlayerFinder};
use std::time::Duration;

fn read(player: &Player) -> Option<NowPlaying> {
    let meta = player.get_metadata().ok()?;
    let secs = |d: Duration| d.as_secs_f64();
    let timeline = meta
        .length()
        .and_then(|len| Timeline::new(player.get_position().map(secs).unwrap_or(0.0), secs(len)));
    Some(NowPlaying {
        title: meta.title().unwrap_or_default().to_owned(),
        artist: meta.artists().map(|a| a.join(", ")).unwrap_or_default(),
        app: app_name(player.identity()),
        playing: player.get_playback_status().ok() == Some(PlaybackStatus::Playing),
        source: player.bus_name().to_owned(),
        art: None,
        timeline,
    })
}

pub fn sampler(pick: Chosen) -> impl FnMut() -> Players {
    let finder = PlayerFinder::new().ok();
    move || {
        let Some(finder) = finder.as_ref() else {
            return Players::default();
        };
        let all = finder.find_all().unwrap_or_default();
        let list: Vec<_> = all
            .iter()
            .map(|p| (p.bus_name().to_owned(), app_name(p.identity())))
            .collect();
        let choice = chosen(&pick, list.iter().map(|(id, _)| id));
        let picked = choice.and_then(|c| all.iter().find(|p| p.bus_name() == c));
        let now = match picked {
            Some(player) => read(player),
            None => finder.find_active().ok().and_then(|p| read(&p)),
        };
        Players { list, now }
    }
}

pub fn send(cmd: Command, np: &NowPlaying) {
    let players = PlayerFinder::new().ok().and_then(|f| f.find_all().ok());
    let Some(player) = players.and_then(|all| all.into_iter().find(|p| p.bus_name() == np.source)) else {
        return;
    };
    let _ = match cmd {
        Command::Previous => player.previous(),
        Command::Toggle => player.play_pause(),
        Command::Next => player.next(),
        Command::Seek(secs) => {
            let Some(track) = player.get_metadata().ok().and_then(|m| m.track_id()) else {
                return;
            };
            player.set_position(track, &Duration::from_secs_f64(secs.max(0.0)))
        }
    };
}
