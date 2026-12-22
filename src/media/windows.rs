use super::{
    Art, Chosen, Command, NowPlaying, Players, SPOTIFY_WINDOW, Timeline, app_name, art_size, chosen,
    parse_spotify_title, pick_session,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

fn id(session: &Session) -> String {
    session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
}

fn playing(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|s| s == Status::Playing)
}

/// All sessions, not just `GetCurrentSession`: Windows can keep a paused browser tab as current while Spotify plays.
fn sessions() -> Option<(Vec<Session>, Option<String>)> {
    let manager = Manager::RequestAsync().ok()?.join().ok()?;
    let current = manager.GetCurrentSession().ok().map(|s| id(&s));
    let list = manager.GetSessions().ok()?.into_iter().collect();
    Some((list, current))
}

fn read(session: &Session) -> Option<NowPlaying> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let source = id(session);
    Some(NowPlaying {
        title: props.Title().ok()?.to_string_lossy(),
        artist: props.Artist().map(|a| a.to_string_lossy()).unwrap_or_default(),
        app: app_name(&source),
        playing: playing(session),
        source,
        art: None,
        timeline: timeline(session),
    })
}

/// WinRT times count in 100 ns.
const TICKS: f64 = 1e7;

fn timeline(session: &Session) -> Option<Timeline> {
    let line = session.GetTimelineProperties().ok()?;
    let length = line.EndTime().ok()?.duration as f64 / TICKS;
    let mut position = line.Position().ok()?.duration as f64 / TICKS;
    // Browsers only report on play, pause and seek: add what has passed since. Zero means never reported.
    let reported = line.LastUpdatedTime().ok()?.universal_time;
    if playing(session) && reported > 0 {
        // From 1601 (WinRT) to 1970.
        let unix = reported as f64 / TICKS - 11_644_473_600.0;
        let now = std::time::UNIX_EPOCH.elapsed().ok()?.as_secs_f64();
        let info = session.GetPlaybackInfo().and_then(|i| i.PlaybackRate());
        let rate = info.and_then(|r| r.Value()).unwrap_or(1.0);
        position += (now - unix).max(0.0) * rate;
    }
    Timeline::new(position, length)
}

/// Session cover decoded with the WinRT imaging API, scaled down to `ART_SIZE` at most.
fn thumbnail(session: &Session, id: u64) -> Option<Arc<Art>> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    };
    use windows::Storage::Streams::IRandomAccessStream;
    use windows::core::Interface;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream.cast::<IRandomAccessStream>().ok()?)
        .ok()?
        .join()
        .ok()?;
    let (width, height) = art_size(decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(width).ok()?;
    transform.SetScaledHeight(height).ok()?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant).ok()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .join()
        .ok()?
        .DetachPixelData()
        .ok()?;
    let rgba = pixels.to_vec();
    (rgba.len() == (width * height * 4) as usize).then(|| {
        Arc::new(Art {
            id,
            width: width as usize,
            height: height as usize,
            rgba,
        })
    })
}

fn art_id(np: &NowPlaying) -> u64 {
    let mut h = DefaultHasher::new();
    (&np.source, &np.title, &np.artist).hash(&mut h);
    h.finish()
}

/// Exe file name of the process owning `hwnd`, lowercase.
fn exe_name(hwnd: HWND) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    use windows::core::PWSTR;
    let mut pid = 0;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    // SAFETY: plain Win32 calls; `buf` outlives them and the handle is closed.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Some(path.rsplit('\\').next()?.to_lowercase())
}

/// Spotify only joins the Windows media sessions with its media-key overlay on, so fall back to its main window.
fn spotify_window() -> Option<(HWND, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible};
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut buf = [0u16; 512];
        // SAFETY: `found` is the `Option` passed to `EnumWindows` below, alive for the whole enumeration.
        unsafe {
            let len = GetWindowTextW(hwnd, &mut buf);
            if len > 0 && IsWindowVisible(hwnd).as_bool() && exe_name(hwnd).as_deref() == Some("spotify.exe") {
                let title = String::from_utf16_lossy(&buf[..len as usize]);
                *(found.0 as *mut Option<(HWND, String)>) = Some((hwnd, title));
                return false.into();
            }
        }
        true.into()
    }
    let mut found: Option<(HWND, String)> = None;
    // SAFETY: the callback only writes through the pointer to `found` during this call.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut found as isize));
    }
    found
}

pub fn sampler(pick: Chosen) -> impl FnMut() -> Players {
    // Last cover, so a track is decoded once and not on every sample.
    let mut cached: Option<Arc<Art>> = None;
    move || {
        let (list, current) = sessions().unwrap_or_default();
        let states: Vec<_> = list.iter().map(|s| (id(s), playing(s))).collect();
        let mut players: Vec<(String, String)> = Vec::new();
        for (id, _) in &states {
            if !players.iter().any(|(p, _)| p == id) {
                players.push((id.clone(), app_name(id)));
            }
        }
        let spotify = spotify_window()
            .filter(|_| !players.iter().any(|(_, app)| app == "Spotify"))
            .and_then(|(_, title)| parse_spotify_title(&title));
        if let Some(sp) = &spotify {
            players.push((sp.source.clone(), sp.app.clone()));
        }
        let choice = chosen(&pick, players.iter().map(|(id, _)| id));
        let by_choice = choice.as_ref().and_then(|c| states.iter().position(|(id, _)| id == c));
        let picked = by_choice.or_else(|| pick_session(&states, current.as_deref()));
        let session = picked.and_then(|i| read(&list[i]).map(|np| (np, &list[i])));
        let shown = match (session, spotify) {
            (_, Some(sp)) if choice.as_deref() == Some(SPOTIFY_WINDOW) => Some((sp, None)),
            (Some((s, from)), _) if s.playing || by_choice.is_some() => Some((s, Some(from))),
            (_, Some(sp)) if sp.playing => Some((sp, None)),
            (Some((s, from)), _) => Some((s, Some(from))),
            (None, sp) => sp.map(|sp| (sp, None)),
        };
        let Some((mut np, from)) = shown else {
            return Players {
                list: players,
                now: None,
            };
        };
        if let Some(session) = from {
            let id = art_id(&np);
            if cached.as_ref().is_none_or(|a| a.id != id) {
                cached = thumbnail(session, id);
            }
            np.art = cached.clone().filter(|a| a.id == id);
        }
        Players {
            list: players,
            now: Some(np),
        }
    }
}

pub fn send(cmd: Command, np: &NowPlaying) {
    if np.source == SPOTIFY_WINDOW {
        return spotify_command(cmd);
    }
    let Some((list, _)) = sessions() else { return };
    let Some(s) = list.iter().find(|s| id(s) == np.source).or(list.first()) else {
        return;
    };
    let op = match cmd {
        Command::Previous => s.TrySkipPreviousAsync(),
        Command::Toggle => s.TryTogglePlayPauseAsync(),
        Command::Next => s.TrySkipNextAsync(),
        Command::Seek(secs) => s.TryChangePlaybackPositionAsync((secs * TICKS) as i64),
    };
    if let Ok(op) = op {
        let _ = op.join();
    }
}

/// `WM_APPCOMMAND` media commands go straight to Spotify's window.
fn spotify_command(cmd: Command) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APPCOMMAND};
    const NEXT: isize = 11;
    const PREVIOUS: isize = 12;
    const PLAY_PAUSE: isize = 14;
    let Some((hwnd, _)) = spotify_window() else { return };
    let code = match cmd {
        Command::Previous => PREVIOUS,
        Command::Toggle => PLAY_PAUSE,
        Command::Next => NEXT,
        // Its window gives no timeline, so there is no bar to click.
        Command::Seek(_) => return,
    };
    // SAFETY: posts a message to a window handle that was valid a moment ago; a stale one just fails.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APPCOMMAND, WPARAM(hwnd.0 as usize), LPARAM(code << 16));
    }
}
