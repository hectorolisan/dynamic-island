use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use eframe::egui::{self, RichText};
use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    /// Player id (Windows AUMID) so commands reach the same session that is shown.
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}

/// Friendly player name from a Windows AUMID, MPRIS identity or bundle name.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn app_name(id: &str) -> String {
    let lower = id.to_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("zunemusic", "Reproductor multimedia"),
        ("vlc", "VLC"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| lower.contains(k)) {
        return (*name).to_owned();
    }
    let base = id.rsplit('!').next().unwrap_or(id);
    base.trim_end_matches(".exe").to_owned()
}

/// Index of the session to show: a playing one (the OS's current first), else the current one, else the first.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn pick_session(sessions: &[(String, bool)], current: Option<&str>) -> Option<usize> {
    let is_current = |id: &String| current == Some(id.as_str());
    sessions
        .iter()
        .position(|(id, playing)| *playing && is_current(id))
        .or_else(|| sessions.iter().position(|(_, playing)| *playing))
        .or_else(|| sessions.iter().position(|(id, _)| is_current(id)))
        .or((!sessions.is_empty()).then_some(0))
}

/// `source` of players read from the Spotify window instead of the OS media session.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const SPOTIFY_WINDOW: &str = "spotify-window";

/// Spotify's window title: `Artist - Song` while playing, `Spotify Premium` / `Spotify Free` / `Spotify` when paused.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn parse_spotify_title(title: &str) -> Option<NowPlaying> {
    let np = |title: &str, artist: &str, playing| NowPlaying {
        title: title.to_owned(),
        artist: artist.to_owned(),
        app: "Spotify".to_owned(),
        playing,
        source: SPOTIFY_WINDOW.to_owned(),
    };
    match title.split_once(" - ") {
        Some((artist, song)) => Some(np(song, artist, true)),
        None if title.starts_with("Spotify") => Some(np(t("En pausa", "Paused"), "", false)),
        None => None,
    }
}

/// Parses tab-separated `title, artist, state, app` from the macOS AppleScript bridge.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_tabbed(s: &str) -> Option<NowPlaying> {
    let mut parts = s.split('\t');
    let (title, artist, state, app) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (!title.is_empty()).then(|| NowPlaying {
        title: title.to_owned(),
        artist: artist.to_owned(),
        app: app.to_owned(),
        playing: state == "playing",
        source: String::new(),
    })
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    platform::sampler()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn sampler() -> impl FnMut() -> Option<NowPlaying> {
    || None
}

fn send(cmd: Command, np: NowPlaying) {
    // Player calls block; keep them off the UI thread.
    std::thread::spawn(move || {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        platform::send(cmd, &np);
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        let _ = (cmd, np);
    });
}

pub struct Media {
    data: Shared<Option<NowPlaying>>,
}

impl Media {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), false, sampler),
        }
    }

    /// Samples only while its tab is on screen.
    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) {
        let Some(np) = self.data.get().filter(|np| !np.title.is_empty()) else {
            ui.label(RichText::new(t("No se está reproduciendo nada", "Nothing playing")).color(p.muted));
            return;
        };
        ui.label(RichText::new(&np.app).font(theme::mono(11.0)).color(p.muted));
        ui.add(egui::Label::new(RichText::new(&np.title).size(22.0).color(p.fg)).truncate());
        ui.label(RichText::new(&np.artist).color(p.muted));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let toggle = if np.playing {
                (Icon::Pause, t("Pausa", "Pause"))
            } else {
                (Icon::Play, t("Reproducir", "Play"))
            };
            for ((icon, hint), cmd) in [
                ((Icon::Previous, t("Anterior", "Previous")), Command::Previous),
                (toggle, Command::Toggle),
                ((Icon::Next, t("Siguiente", "Next")), Command::Next),
            ] {
                if icon_button(ui, p, icon).on_hover_text(hint).clicked() {
                    send(cmd, np.clone());
                }
            }
        });
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Previous,
    Play,
    Pause,
    Next,
}

/// Transport icons painted by hand: the embedded fonts have no media glyphs.
fn icon_button(ui: &mut egui::Ui, p: &Palette, icon: Icon) -> egui::Response {
    let response = ui.add(egui::Button::new("").min_size(egui::vec2(36.0, 26.0)));
    let (c, painter) = (response.rect.center(), ui.painter());
    let color = if response.hovered() { p.fg } else { p.muted };
    let tri = |dir: f32, x: f32| {
        let pts = vec![
            egui::pos2(x - 4.0 * dir, c.y - 5.0),
            egui::pos2(x + 4.0 * dir, c.y),
            egui::pos2(x - 4.0 * dir, c.y + 5.0),
        ];
        egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE)
    };
    let bar = |x: f32| egui::Rect::from_center_size(egui::pos2(x, c.y), egui::vec2(2.0, 10.0));
    match icon {
        Icon::Play => {
            painter.add(tri(1.0, c.x + 1.0));
        }
        Icon::Pause => {
            painter.rect_filled(bar(c.x - 3.0), 1.0, color);
            painter.rect_filled(bar(c.x + 3.0), 1.0, color);
        }
        Icon::Previous => {
            painter.add(tri(-1.0, c.x + 1.5));
            painter.rect_filled(bar(c.x - 4.5), 1.0, color);
        }
        Icon::Next => {
            painter.add(tri(1.0, c.x - 1.5));
            painter.rect_filled(bar(c.x + 4.5), 1.0, color);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_spotify_window_title() {
        let np = parse_spotify_title("Rosalía - DESPECHÁ").unwrap();
        assert_eq!(
            (np.artist.as_str(), np.title.as_str(), np.playing),
            ("Rosalía", "DESPECHÁ", true)
        );
        assert!(!parse_spotify_title("Spotify Premium").unwrap().playing);
        assert_eq!(parse_spotify_title(""), None);
        assert_eq!(parse_spotify_title("GDI+ Window"), None);
    }

    #[test]
    fn prefers_the_playing_session() {
        let s = |id: &str, playing| (id.to_owned(), playing);
        let sessions = [s("brave", false), s("spotify", true)];
        assert_eq!(pick_session(&sessions, Some("brave")), Some(1));
        let both = [s("brave", true), s("spotify", true)];
        assert_eq!(pick_session(&both, Some("spotify")), Some(1));
        let paused = [s("brave", false), s("spotify", false)];
        assert_eq!(pick_session(&paused, Some("spotify")), Some(1));
        assert_eq!(pick_session(&paused, None), Some(0));
        assert_eq!(pick_session(&[], None), None);
    }

    #[test]
    fn friendly_app_names() {
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(
            app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "Reproductor multimedia"
        );
        assert_eq!(app_name("Foo.App!Player"), "Player");
        assert_eq!(app_name("tidal.exe"), "tidal");
    }

    #[test]
    fn parses_applescript_output() {
        let np = parse_tabbed("Song\tBand\tplaying\tSpotify").unwrap();
        assert_eq!(
            (np.title.as_str(), np.app.as_str(), np.playing),
            ("Song", "Spotify", true)
        );
        assert!(!parse_tabbed("Song\tBand\tpaused\tMúsica").unwrap().playing);
        assert_eq!(parse_tabbed(""), None);
    }
}
