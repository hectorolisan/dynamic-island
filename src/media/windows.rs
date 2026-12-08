use super::{Command, NowPlaying, SPOTIFY_WINDOW, app_name, parse_spotify_title, pick_session};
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
    })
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

pub fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    || {
        let (list, current) = sessions().unwrap_or_default();
        let states: Vec<_> = list.iter().map(|s| (id(s), playing(s))).collect();
        let session = pick_session(&states, current.as_deref()).and_then(|i| read(&list[i]));
        let spotify = spotify_window().and_then(|(_, title)| parse_spotify_title(&title));
        match (session, spotify) {
            (Some(s), _) if s.playing => Some(s),
            (_, Some(sp)) if sp.playing => Some(sp),
            (s, sp) => s.or(sp),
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
    };
    // SAFETY: posts a message to a window handle that was valid a moment ago; a stale one just fails.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APPCOMMAND, WPARAM(hwnd.0 as usize), LPARAM(code << 16));
    }
}
