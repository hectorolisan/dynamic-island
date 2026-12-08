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
    })
}

pub fn line(np: &NowPlaying) -> String {
    match (np.title.is_empty(), np.artist.is_empty()) {
        (true, _) => String::new(),
        (false, true) => np.title.clone(),
        (false, false) => format!("{} — {}", np.title, np.artist),
    }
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
            data: poll::spawn(ctx, Duration::from_secs(2), sampler),
        }
    }

    pub fn compact(&self, ui: &mut egui::Ui, p: &Palette) {
        if let Some(np) = self.data.get().filter(|np| np.playing) {
            ui.add(egui::Label::new(RichText::new(format!("▶ {}", line(&np))).color(p.muted).small()).truncate());
        }
    }

    pub fn ui(&self, ui: &mut egui::Ui, p: &Palette) {
        let Some(np) = self.data.get().filter(|np| !np.title.is_empty()) else {
            ui.label(RichText::new("No se está reproduciendo nada").color(p.muted));
            return;
        };
        ui.label(RichText::new(&np.app).font(theme::mono(11.0)).color(p.muted));
        ui.add(egui::Label::new(RichText::new(&np.title).size(22.0).color(p.fg)).truncate());
        ui.label(RichText::new(&np.artist).color(p.muted));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let toggle = if np.playing { "⏸ Pausa" } else { "▶ Reproducir" };
            for (label, cmd) in [
                ("⏮", Command::Previous),
                (toggle, Command::Toggle),
                ("⏭", Command::Next),
            ] {
                if ui.button(label).clicked() {
                    send(cmd, np.clone());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn line_joins_title_and_artist() {
        let mut np = NowPlaying {
            title: "Song".into(),
            ..Default::default()
        };
        assert_eq!(line(&np), "Song");
        np.artist = "Band".into();
        assert_eq!(line(&np), "Song — Band");
        assert_eq!(line(&NowPlaying::default()), "");
    }
}
