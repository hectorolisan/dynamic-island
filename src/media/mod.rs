use crate::i18n::t;
use crate::poll::{self, Shared};
use crate::theme::Palette;
use crate::widgets;
use eframe::egui::{self, RichText};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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
    /// Cover from the player, when it exposes one.
    pub art: Option<Arc<Art>>,
    pub timeline: Option<Timeline>,
}

/// Where the track was, in seconds, when it was sampled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub position: f64,
    pub length: f64,
    pub at: Instant,
}

impl Timeline {
    /// `None` for live streams and players that don't tell the length.
    pub fn new(position: f64, length: f64) -> Option<Self> {
        (length > 0.0 && position.is_finite()).then(|| Self {
            position: position.clamp(0.0, length),
            length,
            at: Instant::now(),
        })
    }

    /// Players are asked every 2 s: the clock fills in between.
    fn now(&self, playing: bool, now: Instant) -> f64 {
        let since = if playing {
            now.saturating_duration_since(self.at).as_secs_f64()
        } else {
            0.0
        };
        (self.position + since).min(self.length)
    }
}

/// `3:07`, `1:02:03`.
fn minutes(secs: f64) -> String {
    let s = secs as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Everything that can be shown, and the one that is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Players {
    /// Source and name.
    pub list: Vec<(String, String)>,
    pub now: Option<NowPlaying>,
}

/// Source the user picked, until that player goes away.
pub type Chosen = Arc<Mutex<Option<String>>>;

/// The picked source while it is still in `sources`; forgets it otherwise.
fn chosen<'a>(pick: &Chosen, mut sources: impl Iterator<Item = &'a String>) -> Option<String> {
    let mut pick = pick.lock().unwrap_or_else(PoisonError::into_inner);
    if pick.as_ref().is_some_and(|p| !sources.any(|s| s == p)) {
        *pick = None;
    }
    pick.clone()
}

/// Decoded cover, RGBA8.
#[derive(Debug, PartialEq, Eq)]
pub struct Art {
    pub id: u64,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
    /// Seconds from the start.
    Seek(f64),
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
        ("zunemusic", t("Reproductor multimedia", "Media Player")),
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
        ..Default::default()
    };
    match title.split_once(" - ") {
        Some((artist, song)) => Some(np(song, artist, true)),
        None if title.starts_with("Spotify") => Some(np(t("En pausa", "Paused"), "", false)),
        None => None,
    }
}

/// Parses tab-separated `title, artist, state, app, position, length` (whole seconds) from the macOS AppleScript bridge.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_tabbed(s: &str) -> Option<NowPlaying> {
    let mut parts = s.split('\t');
    let (title, artist, state, app) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let mut secs = || parts.next()?.trim().parse::<f64>().ok();
    let timeline = secs().zip(secs()).and_then(|(at, length)| Timeline::new(at, length));
    (!title.is_empty()).then(|| NowPlaying {
        title: title.to_owned(),
        artist: artist.to_owned(),
        app: app.to_owned(),
        playing: state == "playing",
        source: app.to_owned(),
        art: None,
        timeline,
    })
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn sampler(pick: Chosen) -> impl FnMut() -> Players {
    platform::sampler(pick)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn sampler(_pick: Chosen) -> impl FnMut() -> Players {
    Players::default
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
    data: Shared<Players>,
    pick: Chosen,
    /// Where the bar was clicked and in which player: some take seconds to report the jump.
    jump: Option<(String, Timeline)>,
    /// Texture of the current cover, keyed by `Art::id`.
    cover: Option<(u64, egui::TextureHandle)>,
}

/// How long a click on the bar is trusted over the player.
const JUMP: Duration = Duration::from_secs(6);

/// Longest side of a decoded cover.
pub const ART_SIZE: u32 = 256;

/// Cover size scaled down to fit `ART_SIZE`, keeping the aspect ratio.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn art_size(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= ART_SIZE {
        return (width.max(1), height.max(1));
    }
    let scale = |v: u32| ((v as u64 * ART_SIZE as u64 / longest as u64) as u32).max(1);
    (scale(width), scale(height))
}

/// UV rect that crops the centered square of a `width`×`height` image (video thumbnails are 16:9).
pub fn cover_uv(width: usize, height: usize) -> egui::Rect {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    if w > h {
        let s = h / w;
        egui::Rect::from_min_max(egui::pos2((1.0 - s) / 2.0, 0.0), egui::pos2((1.0 + s) / 2.0, 1.0))
    } else {
        let s = w / h;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - s) / 2.0), egui::pos2(1.0, (1.0 + s) / 2.0))
    }
}

impl Media {
    pub fn new(ctx: &egui::Context) -> Self {
        let pick = Chosen::default();
        let for_sampler = pick.clone();
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), false, || sampler(for_sampler)),
            pick,
            jump: None,
            cover: None,
        }
    }

    /// Samples only while its tab is on screen.
    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Players { list, now } = self.data.get();
        let Some(np) = now.filter(|np| !np.title.is_empty() || list.len() > 1) else {
            ui.label(RichText::new(t("No se está reproduciendo nada", "Nothing playing")).color(p.muted));
            return;
        };
        let secs = ui.input(|i| i.time) as f32;
        if np.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(66));
        }
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(170.0, 170.0), egui::Sense::hover());
            self.artwork(ui, p, rect, np.art.as_deref());
            ui.add_space(10.0);
            ui.vertical(|ui| {
                if list.len() > 1 {
                    self.switcher(ui, p, &list, &np.source);
                } else {
                    let text = format!("{} · {}", t("Reproduciendo", "Now playing"), np.app);
                    ui.label(RichText::new(text).small().color(p.muted));
                }
                widgets::marquee(ui, &np.title, egui::FontId::proportional(26.0), p.fg, secs);
                if !np.artist.is_empty() {
                    widgets::marquee(ui, &np.artist, egui::FontId::proportional(15.0), p.muted, secs);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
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
                let jumped = self
                    .jump
                    .as_ref()
                    .filter(|(source, line)| *source == np.source && line.at.elapsed() < JUMP);
                if let Some(line) = jumped.map(|(_, line)| *line).or(np.timeline)
                    && let Some(to) = progress(ui, p, &line, np.playing)
                {
                    send(Command::Seek(to), np.clone());
                    self.jump = Timeline::new(to, line.length).map(|line| (np.source.clone(), line));
                }
                equalizer(ui, p, secs, np.playing);
            });
        });
    }

    /// One chip per player; clicking shows and controls that one.
    fn switcher(&self, ui: &mut egui::Ui, p: &Palette, list: &[(String, String)], shown: &str) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (source, app) in list {
                let on = source == shown;
                let text = RichText::new(app).small().color(if on { p.fg } else { p.muted });
                let fill = if on { p.border } else { egui::Color32::TRANSPARENT };
                let chip = egui::Button::new(text)
                    .fill(fill)
                    .min_size(egui::vec2(0.0, 18.0))
                    .small();
                if ui.add(chip).clicked() {
                    *self.pick.lock().unwrap_or_else(PoisonError::into_inner) = Some(source.clone());
                    self.data.wake();
                }
            }
        });
    }

    /// The player's cover, else a record on the accent color.
    fn artwork(&mut self, ui: &egui::Ui, p: &Palette, rect: egui::Rect, art: Option<&Art>) {
        const RADIUS: u8 = 18;
        let Some(art) = art else {
            self.cover = None;
            let corners = if p.multi {
                ["rose", "yellow", "cyan", "violet"].map(|c| p.tint(c))
            } else {
                let dark = p.brand.lerp_to_gamma(egui::Color32::BLACK, 0.45);
                let mid = p.brand.lerp_to_gamma(egui::Color32::BLACK, 0.2);
                [p.brand, mid, dark, mid]
            };
            widgets::gradient_square(ui.painter(), rect, RADIUS as f32, corners);
            let c = rect.center();
            let r = rect.width() * 0.26;
            let painter = ui.painter();
            painter.circle_filled(c, r + 4.0, egui::Color32::from_black_alpha(70));
            painter.circle_filled(c, r, egui::Color32::from_gray(17));
            for k in 1..5 {
                painter.circle_stroke(
                    c,
                    r * k as f32 / 5.0 + 3.0,
                    egui::Stroke::new(1.0, egui::Color32::from_gray(30)),
                );
            }
            painter.circle_filled(c, r * 0.22, p.tint("yellow"));
            return;
        };
        if self.cover.as_ref().is_none_or(|(id, _)| *id != art.id) {
            let img = egui::ColorImage::from_rgba_unmultiplied([art.width, art.height], &art.rgba);
            let tex = ui.ctx().load_texture("media-cover", img, egui::TextureOptions::LINEAR);
            self.cover = Some((art.id, tex));
        }
        if let Some((_, tex)) = &self.cover {
            egui::Image::new((tex.id(), rect.size()))
                .uv(cover_uv(art.width, art.height))
                .corner_radius(RADIUS)
                .paint_at(ui, rect);
        }
    }
}

/// Elapsed time, bar and length. Returns where to go when the bar is clicked.
fn progress(ui: &mut egui::Ui, p: &Palette, line: &Timeline, playing: bool) -> Option<f64> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::click());
    let at = line.now(playing, Instant::now());
    let font = crate::theme::mono(10.0);
    let text = |x, align, secs| {
        let pos = egui::pos2(x, rect.center().y);
        ui.painter()
            .text(pos, align, minutes(secs), font.clone(), p.muted)
            .width()
    };
    let left = text(rect.left(), egui::Align2::LEFT_CENTER, at);
    let right = text(rect.right(), egui::Align2::RIGHT_CENTER, line.length);
    let x = (rect.left() + left + 8.0)..=(rect.right() - right - 8.0);
    let height = if response.hovered() { 6.0 } else { 4.0 };
    let bar = egui::Rect::from_x_y_ranges(x, rect.center().y - height / 2.0..=rect.center().y + height / 2.0);
    ui.painter().rect_filled(bar, 3, p.border);
    let mut done = bar;
    done.set_width(bar.width() * (at / line.length) as f32);
    ui.painter().rect_filled(done, 3, p.brand);
    let click = response.clicked().then(|| response.interact_pointer_pos()).flatten()?;
    let part = ((click.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
    Some(f64::from(part) * line.length)
}

/// Bar height (0..1) of an equalizer bar: a smooth pseudo-random wave under a bell shape.
pub fn eq_level(i: usize, bars: usize, secs: f32, playing: bool) -> f32 {
    let x = i as f32 / bars.max(1) as f32;
    let bell = 0.35 + 0.65 * (x * std::f32::consts::PI).sin();
    if !playing {
        return 0.08;
    }
    let wave = 0.5 + 0.25 * (secs * 7.3 + i as f32 * 1.7).sin() + 0.25 * (secs * 3.1 + i as f32 * 0.9).sin();
    (bell * wave).clamp(0.08, 1.0)
}

fn equalizer(ui: &mut egui::Ui, p: &Palette, secs: f32, playing: bool) {
    const BARS: usize = 32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::hover());
    let w = rect.width() / BARS as f32;
    for i in 0..BARS {
        let h = rect.height() * eq_level(i, BARS, secs, playing);
        let x = rect.left() + i as f32 * w;
        let bar = egui::Rect::from_min_max(
            egui::pos2(x + 1.0, rect.bottom() - h),
            egui::pos2(x + w - 1.5, rect.bottom()),
        );
        ui.painter()
            .rect_filled(bar, 2, p.spectrum(i as f32 / (BARS - 1) as f32));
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
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let (c, painter) = (rect.center(), ui.painter());
    let color = if response.hovered() { p.brand } else { p.fg };
    let tri = |dir: f32, x: f32| {
        let pts = vec![
            egui::pos2(x - 6.5 * dir, c.y - 8.0),
            egui::pos2(x + 6.5 * dir, c.y),
            egui::pos2(x - 6.5 * dir, c.y + 8.0),
        ];
        egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE)
    };
    let bar = |x: f32| egui::Rect::from_center_size(egui::pos2(x, c.y), egui::vec2(3.5, 16.0));
    match icon {
        Icon::Play => {
            painter.add(tri(1.0, c.x + 1.5));
        }
        Icon::Pause => {
            painter.rect_filled(bar(c.x - 5.0), 1.0, color);
            painter.rect_filled(bar(c.x + 5.0), 1.0, color);
        }
        Icon::Previous => {
            painter.add(tri(-1.0, c.x + 2.5));
            painter.rect_filled(bar(c.x - 7.0), 1.0, color);
        }
        Icon::Next => {
            painter.add(tri(1.0, c.x - 2.5));
            painter.rect_filled(bar(c.x + 7.0), 1.0, color);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_fit_and_crop_square() {
        assert_eq!(art_size(1280, 720), (256, 144));
        assert_eq!(art_size(300, 300), (256, 256));
        assert_eq!(art_size(64, 0), (64, 1));
        let uv = cover_uv(1600, 900);
        assert!((uv.width() - 900.0 / 1600.0).abs() < 1e-6 && uv.center().x == 0.5);
        assert_eq!(
            cover_uv(10, 10),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
        );
        assert_eq!(cover_uv(9, 16).height(), 9.0 / 16.0);
    }

    #[test]
    fn equalizer_rests_when_paused() {
        assert_eq!(eq_level(5, 32, 1.0, false), 0.08);
        for i in 0..32 {
            let v = eq_level(i, 32, 2.5, true);
            assert!((0.08..=1.0).contains(&v));
        }
    }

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
        let line = parse_tabbed("Song\tBand\tpaused\tSpotify\t65\t180")
            .unwrap()
            .timeline
            .unwrap();
        assert_eq!((line.position, line.length), (65.0, 180.0));
    }

    #[test]
    fn timeline_runs_only_while_playing() {
        let line = Timeline::new(170.0, 180.0).unwrap();
        let later = |s| line.at + Duration::from_secs(s);
        assert_eq!(line.now(true, later(5)), 175.0);
        assert_eq!(line.now(true, later(60)), 180.0);
        assert_eq!(line.now(false, later(60)), 170.0);
        assert_eq!(Timeline::new(3.0, 0.0), None);
        assert_eq!((minutes(187.9), minutes(3723.0)), ("3:07".into(), "1:02:03".into()));
    }

    #[test]
    fn forgets_a_picked_player_that_left() {
        let pick: Chosen = Arc::new(Mutex::new(Some("vlc".to_owned())));
        let both = ["spotify".to_owned(), "vlc".to_owned()];
        assert_eq!(chosen(&pick, both.iter()).as_deref(), Some("vlc"));
        assert_eq!(chosen(&pick, both[..1].iter()), None);
        assert_eq!(chosen(&pick, both.iter()), None);
    }
}
