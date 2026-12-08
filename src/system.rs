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

/// Windows forces a DWM drop shadow plus a 1px top border and rounded corners on undecorated windows:
/// strip them so only the egui pill is visible.
#[cfg(target_os = "windows")]
pub fn flatten_window(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::Controls::MARGINS;
    let Ok(handle) = cc.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut _);
    let (none, square) = (DWMWA_COLOR_NONE, DWMWCP_DONOTROUND);
    // SAFETY: valid HWND of our own window; attribute pointers live for the call.
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const square).cast(),
            size_of_val(&square) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const none).cast(),
            size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn flatten_window(_cc: &eframe::CreationContext<'_>) {}

/// Clicks on the island must not pull focus away from the app the user is typing in.
#[cfg(target_os = "windows")]
pub fn no_activate(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE,
    };
    let Ok(handle) = cc.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut _);
    // SAFETY: valid HWND of our own window.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
    }
}

/// Accessory apps have no Dock icon and don't take over the menu bar.
#[cfg(target_os = "macos")]
pub fn no_activate(_cc: &eframe::CreationContext<'_>) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn no_activate(_cc: &eframe::CreationContext<'_>) {}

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
        let toggle = MenuItem::new(crate::i18n::t("Mostrar / ocultar", "Show / hide"), true, None);
        let quit = MenuItem::new(crate::i18n::t("Salir", "Quit"), true, None);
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
