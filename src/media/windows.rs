use super::{Command, NowPlaying, app_name};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

fn session() -> Option<Session> {
    Manager::RequestAsync().ok()?.join().ok()?.GetCurrentSession().ok()
}

fn read(session: &Session) -> Option<NowPlaying> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let status = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
    Some(NowPlaying {
        title: props.Title().ok()?.to_string_lossy(),
        artist: props.Artist().map(|a| a.to_string_lossy()).unwrap_or_default(),
        app: app_name(&session.SourceAppUserModelId().ok()?.to_string_lossy()),
        playing: status == Status::Playing,
    })
}

pub fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    || session().and_then(|s| read(&s))
}

pub fn send(cmd: Command, _np: &NowPlaying) {
    let Some(s) = session() else { return };
    let op = match cmd {
        Command::Previous => s.TrySkipPreviousAsync(),
        Command::Toggle => s.TryTogglePlayPauseAsync(),
        Command::Next => s.TrySkipNextAsync(),
    };
    if let Ok(op) = op {
        let _ = op.join();
    }
}
