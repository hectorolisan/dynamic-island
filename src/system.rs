use crate::config;
use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use eframe::egui;
use std::sync::mpsc::Receiver;

const APP: &str = "dynamic-island";

fn launcher() -> Option<AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    AutoLaunchBuilder::new()
        .set_app_name(APP)
        .set_app_path(&exe.to_string_lossy())
        .build()
        .ok()
}

pub fn autostart_enabled() -> bool {
    launcher().and_then(|l| l.is_enabled().ok()).unwrap_or(false)
}

pub fn set_autostart(on: bool) {
    if let Some(l) = launcher() {
        let _ = if on { l.enable() } else { l.disable() };
    }
}

/// Enables autostart once, on the first release run; later the user's choice wins.
pub fn init_autostart() {
    if cfg!(debug_assertions) {
        return;
    }
    let marker = config::data_dir().join("autostart-initialized");
    if marker.exists() {
        return;
    }
    set_autostart(true);
    let _ = std::fs::create_dir_all(config::data_dir());
    let _ = std::fs::write(marker, "");
}

/// White capsule on transparent background, `w`x`h` RGBA.
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub fn pill_icon(w: u32, h: u32) -> Vec<u8> {
    let r = h as f32 * 0.3;
    let (cy, left, right) = (h as f32 / 2.0, r + 1.0, w as f32 - r - 1.0);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = fx - fx.clamp(left, right);
            let d = (dx * dx + (fy - cy) * (fy - cy)).sqrt();
            let a = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
            px.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    px
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub enum Action {
    Toggle,
    Quit,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
    rx: Receiver<Action>,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl Tray {
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        let toggle = MenuItem::new("Mostrar / ocultar", true, None);
        let quit = MenuItem::new("Salir", true, None);
        let menu = Menu::with_items(&[&toggle, &PredefinedMenuItem::separator(), &quit]).ok()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let (toggle_id, ctx) = (toggle.id().clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = tx.send(if e.id == toggle_id {
                Action::Toggle
            } else {
                Action::Quit
            });
            ctx.request_repaint();
        })));
        let icon = tray_icon::Icon::from_rgba(pill_icon(32, 32), 32, 32).ok()?;
        let builder = tray_icon::TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Dynamic Island");
        // Template icons follow the macOS menu bar color.
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        let tray = builder.build().ok()?;
        Some(Self { _icon: tray, rx })
    }

    pub fn actions(&self) -> Vec<Action> {
        self.rx.try_iter().collect()
    }
}

/// No tray on Linux: it would pull GTK into an otherwise GTK-free binary.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub struct Tray {
    _rx: Receiver<Action>,
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
impl Tray {
    pub fn new(_ctx: &egui::Context) -> Option<Self> {
        None
    }

    pub fn actions(&self) -> Vec<Action> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_icon_is_capsule() {
        let px = pill_icon(32, 32);
        assert_eq!(px.len(), 32 * 32 * 4);
        let alpha = |x: usize, y: usize| px[(y * 32 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(16, 16), 255);
        assert_eq!(alpha(16, 2), 0);
    }
}
