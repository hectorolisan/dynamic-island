//! Volume, brightness, radios, night light and which screens are on. What a machine does not have is not shown.
use crate::i18n::t;
use crate::icons::Icon;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Align2, FontId, RichText, Sense, Vec2, vec2};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// How long a change made here is trusted over what the system says: radios and drivers take a moment.
const SETTLE: Duration = Duration::from_secs(3);

/// What is shown when there is a second screen, like Win+P.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Main,
    Duplicate,
    Extend,
    Second,
}

impl Display {
    pub const ALL: [Self; 4] = [Self::Main, Self::Duplicate, Self::Extend, Self::Second];

    fn label(self) -> &'static str {
        match self {
            Self::Main => t("Solo PC", "PC only"),
            Self::Duplicate => t("Duplicar", "Duplicate"),
            Self::Extend => t("Ampliar", "Extend"),
            Self::Second => t("Solo la segunda", "Second only"),
        }
    }
}

/// Levels go from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Levels {
    volume: Option<f32>,
    muted: bool,
    brightness: Option<f32>,
    wifi: Option<bool>,
    bluetooth: Option<bool>,
    airplane: Option<bool>,
    night_light: Option<bool>,
    display: Option<Display>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Set {
    Volume(f32),
    Mute(bool),
    Brightness(f32),
    Wifi(bool),
    Bluetooth(bool),
    Airplane(bool),
    NightLight(bool),
    Display(Display),
}

impl Levels {
    fn apply(&mut self, set: Set) {
        match set {
            Set::Volume(v) => (self.volume, self.muted) = (Some(v), false),
            Set::Mute(on) => self.muted = on,
            Set::Brightness(v) => self.brightness = Some(v),
            Set::Wifi(on) => self.wifi = Some(on),
            Set::Bluetooth(on) => self.bluetooth = Some(on),
            Set::Airplane(on) => self.airplane = Some(on),
            Set::NightLight(on) => self.night_light = Some(on),
            Set::Display(d) => self.display = Some(d),
        }
    }
}

/// The last change of each kind: a dragged slider sends many and only where it stops matters.
fn latest(sets: impl Iterator<Item = Set>) -> Vec<Set> {
    let mut last: Vec<Set> = Vec::new();
    for set in sets {
        last.retain(|s| std::mem::discriminant(s) != std::mem::discriminant(&set));
        last.push(set);
    }
    last
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{Levels, Set};
    use crate::switches;
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
    use windows::Win32::Devices::Display::{
        DISPLAY_BRIGHTNESS, IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS, IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::core::{Result, w};

    pub fn start() {
        // SAFETY: once per thread, before any COM call on it.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    /// Asked every time: the default output changes when headphones are plugged in.
    fn speakers() -> Result<IAudioEndpointVolume> {
        // SAFETY: plain COM calls; interfaces are released on drop.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            devices
                .GetDefaultAudioEndpoint(eRender, eConsole)?
                .Activate(CLSCTX_ALL, None)
        }
    }

    struct Panel(HANDLE);

    impl Drop for Panel {
        fn drop(&mut self) {
            // SAFETY: opened by `Panel::open`, closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// The laptop's own screen. shortcut: external monitors need DDC/CI, add it if someone asks.
    impl Panel {
        fn open() -> Result<Self> {
            // SAFETY: plain call with constant arguments.
            unsafe {
                CreateFileW(
                    w!(r"\\.\LCD"),
                    (GENERIC_READ | GENERIC_WRITE).0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
                .map(Self)
            }
        }

        fn get(&self) -> Result<f32> {
            let mut now = DISPLAY_BRIGHTNESS::default();
            let mut read = 0;
            let size = size_of::<DISPLAY_BRIGHTNESS>() as u32;
            // SAFETY: the buffer is as big as said and outlives the call.
            unsafe {
                DeviceIoControl(
                    self.0,
                    IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
                    None,
                    0,
                    Some((&raw mut now).cast()),
                    size,
                    Some(&mut read),
                    None,
                )?;
            }
            // Policy 1 is on mains, 2 on battery.
            let percent = if now.ucDisplayPolicy == 2 {
                now.ucDCBrightness
            } else {
                now.ucACBrightness
            };
            Ok(f32::from(percent) / 100.0)
        }

        fn set(&self, level: f32) -> Result<()> {
            let percent = (level * 100.0).round() as u8;
            let new = DISPLAY_BRIGHTNESS {
                // Both on mains and on battery.
                ucDisplayPolicy: 3,
                ucACBrightness: percent,
                ucDCBrightness: percent,
            };
            let mut read = 0;
            let size = size_of::<DISPLAY_BRIGHTNESS>() as u32;
            // SAFETY: the buffer is as big as said and outlives the call.
            unsafe {
                DeviceIoControl(
                    self.0,
                    IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
                    Some((&raw const new).cast()),
                    size,
                    None,
                    0,
                    Some(&mut read),
                    None,
                )
            }
        }
    }

    fn radios() -> Vec<Radio> {
        let list = Radio::GetRadiosAsync().and_then(|op| op.join());
        list.map(|l| l.into_iter().collect()).unwrap_or_default()
    }

    fn radio(list: &[Radio], kind: RadioKind) -> Option<&Radio> {
        list.iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
    }

    pub fn read() -> Levels {
        let speakers = speakers().ok();
        let radios = radios();
        let on = |kind| Some(radio(&radios, kind)?.State().ok()? == RadioState::On);
        // SAFETY: calls on a live interface.
        let (volume, muted) = unsafe {
            let volume = speakers.as_ref().and_then(|s| s.GetMasterVolumeLevelScalar().ok());
            let muted = speakers.as_ref().and_then(|s| s.GetMute().ok());
            (volume, muted.is_some_and(|m| m.as_bool()))
        };
        Levels {
            volume,
            muted,
            brightness: Panel::open().and_then(|p| p.get()).ok(),
            wifi: on(RadioKind::WiFi),
            bluetooth: on(RadioKind::Bluetooth),
            // The Store does not allow undocumented ways of changing Windows settings.
            airplane: (!crate::system::from_store()).then(switches::airplane).flatten(),
            night_light: (!crate::system::from_store()).then(switches::night_light).flatten(),
            display: switches::display(),
        }
    }

    fn switch(kind: RadioKind, on: bool) -> Result<()> {
        if Radio::RequestAccessAsync()?.join()? == RadioAccessStatus::Allowed
            && let Some(radio) = radio(&radios(), kind)
        {
            let state = if on { RadioState::On } else { RadioState::Off };
            radio.SetStateAsync(state)?.join()?;
        }
        Ok(())
    }

    pub fn write(set: Set) {
        match set {
            Set::Airplane(on) => return switches::set_airplane(on),
            Set::NightLight(on) => return switches::set_night_light(on),
            Set::Display(d) => return switches::set_display(d),
            _ => {}
        }
        // SAFETY: calls on a live interface; no event context.
        let _ = unsafe {
            match set {
                Set::Volume(v) => speakers().and_then(|s| {
                    s.SetMasterVolumeLevelScalar(v, std::ptr::null())?;
                    s.SetMute(false, std::ptr::null())
                }),
                Set::Mute(on) => speakers().and_then(|s| s.SetMute(on, std::ptr::null())),
                Set::Brightness(v) => Panel::open().and_then(|p| p.set(v)),
                Set::Wifi(on) => switch(RadioKind::WiFi, on),
                Set::Bluetooth(on) => switch(RadioKind::Bluetooth, on),
                _ => Ok(()),
            }
        };
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{Levels, Set};
    use std::process::Command;

    pub fn start() {}

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let out = Command::new(program).args(args).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    #[cfg(target_os = "macos")]
    pub fn read() -> Levels {
        let script = "set v to get volume settings\n(output volume of v as string) & \" \" & (output muted of v)";
        let (volume, muted) = run("osascript", &["-e", script])
            .as_deref()
            .and_then(super::parse_mac_volume)
            .unzip();
        Levels {
            volume,
            muted: muted.unwrap_or(false),
            ..Default::default()
        }
    }

    #[cfg(target_os = "macos")]
    pub fn write(set: Set) {
        let script = match set {
            Set::Volume(v) => format!("set volume output volume {} output muted false", (v * 100.0).round()),
            Set::Mute(on) => format!("set volume output muted {on}"),
            _ => return,
        };
        run("osascript", &["-e", &script]);
    }

    #[cfg(not(target_os = "macos"))]
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";

    #[cfg(not(target_os = "macos"))]
    pub fn read() -> Levels {
        let volume = run("wpctl", &["get-volume", SINK]);
        let (volume, muted) = volume.as_deref().and_then(super::parse_wpctl).unzip();
        Levels {
            volume,
            muted: muted.unwrap_or(false),
            brightness: run("brightnessctl", &["-m", "-c", "backlight"])
                .as_deref()
                .and_then(super::parse_brightnessctl),
            wifi: run("nmcli", &["-t", "radio", "wifi"]).map(|s| s == "enabled"),
            ..Default::default()
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn write(set: Set) {
        let on_off = |on| if on { "1" } else { "0" };
        match set {
            Set::Volume(v) => {
                run("wpctl", &["set-volume", SINK, &format!("{v:.2}")]);
                run("wpctl", &["set-mute", SINK, "0"]);
            }
            Set::Mute(on) => {
                run("wpctl", &["set-mute", SINK, on_off(on)]);
            }
            Set::Brightness(v) => {
                let level = format!("{}%", (v * 100.0).round());
                run("brightnessctl", &["-c", "backlight", "set", &level]);
            }
            Set::Wifi(on) => {
                run("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
            }
            _ => {}
        }
    }
}

/// `Volume: 0.45 [MUTED]`; it can go over 1.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_wpctl(s: &str) -> Option<(f32, bool)> {
    let rest = s.strip_prefix("Volume:")?;
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((level.clamp(0.0, 1.0), rest.contains("[MUTED]")))
}

/// `intel_backlight,backlight,4500,45%,10000`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_brightnessctl(s: &str) -> Option<f32> {
    let percent = s.lines().next()?.split(',').nth(3)?.strip_suffix('%')?;
    Some(percent.parse::<f32>().ok()? / 100.0)
}

/// `45 false`; the volume is `missing value` on outputs without one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_mac_volume(s: &str) -> Option<(f32, bool)> {
    let (level, muted) = s.split_once(' ')?;
    Some((level.parse::<f32>().ok()? / 100.0, muted == "true"))
}

pub struct Controls {
    data: Shared<Levels>,
    sets: Sender<Set>,
    /// What was changed here lately and when.
    changed: Vec<(Set, Instant)>,
}

impl Controls {
    pub fn new(ctx: &egui::Context) -> Self {
        let (sets, inbox) = channel();
        // One thread keeps the changes in order and off the UI.
        std::thread::spawn(move || {
            platform::start();
            while let Ok(first) = inbox.recv() {
                latest(std::iter::once(first).chain(inbox.try_iter()))
                    .into_iter()
                    .for_each(platform::write);
            }
        });
        let make = || {
            platform::start();
            platform::read
        };
        Self {
            data: poll::spawn(ctx, Duration::from_secs(2), false, make),
            sets,
            changed: Vec::new(),
        }
    }

    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut now = self.data.get();
        self.changed.retain(|(_, at)| at.elapsed() < SETTLE);
        for (set, _) in &self.changed {
            now.apply(*set);
        }
        let mut sets = Vec::new();
        ui.add_space(4.0);
        if let Some(volume) = now.volume {
            let icon = if now.muted { Icon::Muted } else { Icon::Speaker };
            let (level, icon_clicked) = level(ui, p, icon, t("Volumen", "Volume"), volume, now.muted);
            sets.extend(level.map(Set::Volume));
            sets.extend(icon_clicked.then_some(Set::Mute(!now.muted)));
        }
        if let Some(brightness) = now.brightness {
            let (level, _) = level(ui, p, Icon::Sun, t("Brillo", "Brightness"), brightness, false);
            sets.extend(level.map(Set::Brightness));
        }
        ui.add_space(6.0);
        let switch = |on: Option<bool>, set: fn(bool) -> Set| on.map(|on| (on, set(!on)));
        let toggles = [
            (switch(now.wifi, Set::Wifi), Icon::Wifi, "Wi-Fi"),
            (switch(now.bluetooth, Set::Bluetooth), Icon::Bluetooth, "Bluetooth"),
            (
                switch(now.airplane, Set::Airplane),
                Icon::Plane,
                t("Modo avión", "Airplane mode"),
            ),
            (
                switch(now.night_light, Set::NightLight),
                Icon::Moon,
                t("Luz nocturna", "Night light"),
            ),
        ];
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0;
            for (switch, icon, name) in toggles {
                if let Some((on, set)) = switch
                    && toggle(ui, p, icon, name, on, width)
                {
                    sets.push(set);
                }
            }
        });
        if let Some(display) = now.display {
            sets.extend(displays(ui, p, display).map(Set::Display));
        }
        if now == Levels::default() {
            let text = t(
                "No hay nada que controlar en este equipo",
                "Nothing to control on this computer",
            );
            ui.label(RichText::new(text).color(p.muted));
        }
        for set in sets {
            let _ = self.sets.send(set);
            self.changed.push((set, Instant::now()));
        }
    }
}

/// Icon, slider and percentage. Returns the new level and whether the icon was clicked.
fn level(ui: &mut egui::Ui, p: &Palette, icon: Icon, name: &str, value: f32, dim: bool) -> (Option<f32>, bool) {
    let mut out = (None, false);
    widgets::card(ui, p, 10, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            icon.paint(ui.painter(), rect.center(), 18.0, if dim { p.muted } else { p.fg });
            out.1 = response.on_hover_text(name).clicked();
            let mut v = value;
            ui.spacing_mut().slider_width = ui.available_width() - 52.0;
            let slider = egui::Slider::new(&mut v, 0.0..=1.0)
                .show_value(false)
                .trailing_fill(true);
            let slider = ui.add(slider).on_hover_cursor(egui::CursorIcon::PointingHand);
            if slider.changed() {
                out.0 = Some(v);
            }
            let percent = format!("{}%", (v * 100.0).round());
            ui.label(RichText::new(percent).font(theme::mono(11.0)).color(p.muted));
        });
    });
    out
}

fn toggle(ui: &mut egui::Ui, p: &Palette, icon: Icon, name: &str, on: bool, width: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let (fill, color) = if on { (p.brand, p.bg) } else { (p.card, p.muted) };
    let painter = ui.painter();
    painter.rect(
        rect,
        12,
        fill,
        egui::Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    let left = rect.left_center();
    icon.paint(painter, left + vec2(20.0, 0.0), 16.0, color);
    let font = FontId::proportional(12.0);
    painter.text(left + vec2(36.0, 0.0), Align2::LEFT_CENTER, name, font, color);
    response.clicked()
}

/// The four modes of a second screen; returns the one clicked.
fn displays(ui: &mut egui::Ui, p: &Palette, now: Display) -> Option<Display> {
    let mut picked = None;
    widgets::card(ui, p, 10, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            Icon::Screens.paint(ui.painter(), rect.center(), 18.0, p.fg);
            response.on_hover_text(t("Pantalla con cable", "Wired display"));
            for display in Display::ALL {
                if ui.selectable_label(display == now, display.label()).clicked() && display != now {
                    picked = Some(display);
                }
            }
        });
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_slider_keeps_its_last_stop() {
        let sets = [Set::Volume(0.1), Set::Wifi(false), Set::Volume(0.2), Set::Volume(0.3)];
        assert_eq!(latest(sets.into_iter()), [Set::Wifi(false), Set::Volume(0.3)]);
    }

    #[test]
    fn moving_the_volume_unmutes() {
        let mut levels = Levels {
            muted: true,
            ..Default::default()
        };
        levels.apply(Set::Volume(0.5));
        assert_eq!((levels.volume, levels.muted), (Some(0.5), false));
    }

    #[test]
    fn reads_command_output() {
        assert_eq!(parse_wpctl("Volume: 0.45"), Some((0.45, false)));
        assert_eq!(parse_wpctl("Volume: 1.20 [MUTED]"), Some((1.0, true)));
        assert_eq!(parse_wpctl("error"), None);
        assert_eq!(
            parse_brightnessctl("intel_backlight,backlight,4500,45%,10000"),
            Some(0.45)
        );
        assert_eq!(parse_mac_volume("50 true"), Some((0.5, true)));
        assert_eq!(parse_mac_volume("missing value false"), None);
    }
}
