use crate::config;
use crate::poll::Shared;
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

/// Runs from the Microsoft Store package. The name matters: a terminal inside another packaged app lends us its identity.
#[cfg(target_os = "windows")]
pub fn from_store() -> bool {
    static FROM_STORE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        windows::ApplicationModel::Package::Current()
            .and_then(|p| p.Id()?.Name())
            .is_ok_and(|name| name == "hectorolisan.dynamic-island")
    });
    *FROM_STORE
}

#[cfg(not(target_os = "windows"))]
pub fn from_store() -> bool {
    false
}

/// A package can't use the `Run` key: its registry writes are private.
#[cfg(target_os = "windows")]
fn startup_task(set: Option<bool>) -> windows::core::Result<bool> {
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    let task = StartupTask::GetAsync(&APP.into())?.join()?;
    let state = match set {
        Some(true) => task.RequestEnableAsync()?.join()?,
        Some(false) => {
            task.Disable()?;
            task.State()?
        }
        None => task.State()?,
    };
    Ok(matches!(
        state,
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
    ))
}

pub fn autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    if from_store() {
        return startup_task(None).unwrap_or(false);
    }
    launcher().and_then(|l| l.is_enabled().ok()).unwrap_or(false)
}

pub fn set_autostart(on: bool) {
    #[cfg(target_os = "windows")]
    if from_store() {
        let _ = startup_task(Some(on));
        return;
    }
    if let Some(l) = launcher() {
        let _ = if on { l.enable() } else { l.disable() };
    }
}

/// Enables autostart once, on the first release run; later the user's choice wins.
pub fn init_autostart() {
    // The package's manifest already enables it.
    if cfg!(debug_assertions) || from_store() {
        return;
    }
    let marker = config::data_dir().join("autostart-initialized");
    if marker.exists() {
        return;
    }
    set_autostart(true);
    config::ensure_data_dir();
    let _ = std::fs::write(marker, "");
}

#[cfg(target_os = "windows")]
fn hwnd(window: &impl raw_window_handle::HasWindowHandle) -> Option<windows::Win32::Foundation::HWND> {
    let raw_window_handle::RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _))
}

/// egui-winit asks winit for the undecorated-window shadow, and winit pays for it by moving the client area 1px down:
/// a stray line on top and the pill's bottom edge cut off. A subclass answers `WM_NCCALCSIZE` first so the client
/// area is the whole window. DWM's shadow, border and rounded corners are stripped too.
#[cfg(target_os = "windows")]
pub fn flatten_window(window: &impl raw_window_handle::HasWindowHandle) {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_NCCALCSIZE,
    };

    unsafe extern "system" fn proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_NCCALCSIZE && wparam.0 != 0 {
            return LRESULT(0);
        }
        // SAFETY: forwards the message untouched to the next window procedure.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    let Some(hwnd) = hwnd(window) else { return };
    let (none, square) = (DWMWA_COLOR_NONE, DWMWCP_DONOTROUND);
    // SAFETY: valid HWND of our own window, used on its UI thread; attribute pointers live for the call.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(proc), 1, 0);
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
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

/// The island refuses focus, so a text field has to ask for it. Returns the window to give it back to.
#[cfg(target_os = "windows")]
pub fn take_focus(window: &impl raw_window_handle::HasWindowHandle) -> isize {
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, WS_EX_NOACTIVATE,
    };
    let Some(hwnd) = hwnd(window) else { return 0 };
    // SAFETY: valid HWND of our own window.
    unsafe {
        let front = GetForegroundWindow();
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize));
        let _ = SetForegroundWindow(hwnd);
        // Hiding the island takes its keyboard away, and activating it does not bring it back.
        let _ = SetFocus(Some(hwnd));
        front.0 as isize
    }
}

/// Returns the focus to `previous` unless the user already moved to another window.
#[cfg(target_os = "windows")]
pub fn give_back_focus(window: &impl raw_window_handle::HasWindowHandle, previous: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
    // SAFETY: a stale handle only makes the call fail.
    unsafe {
        if hwnd(window) == Some(GetForegroundWindow()) {
            let _ = SetForegroundWindow(HWND(previous as *mut _));
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn take_focus<T>(_window: &T) -> isize {
    0
}

#[cfg(not(target_os = "windows"))]
pub fn give_back_focus<T>(_window: &T, _previous: isize) {}

/// Clicks on the island must not pull focus away from the app the user is typing in. winit rewrites the extended
/// style when it handles some window changes, so call this every frame: it only writes when the flag is gone.
#[cfg(target_os = "windows")]
pub fn keep_no_activate(window: &impl raw_window_handle::HasWindowHandle) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE,
    };
    let Some(hwnd) = hwnd(window) else { return };
    let flag = WS_EX_NOACTIVATE.0 as isize;
    // SAFETY: valid HWND of our own window.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if ex & flag == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | flag);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn keep_no_activate<T>(_window: &T) {}

/// True while the window in front covers our whole monitor without a title bar: a game, a video or a browser in F11.
#[cfg(target_os = "windows")]
fn fullscreen_in_front(own: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, WS_CAPTION,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut rect, mut class) = (RECT::default(), [0u16; 32]);
    // SAFETY: plain queries on window handles; a stale one makes the call fail.
    unsafe {
        let front = GetForegroundWindow();
        let monitor = MonitorFromWindow(own, MONITOR_DEFAULTTONEAREST);
        if front.is_invalid() || front == own || MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST) != monitor {
            return false;
        }
        let len = GetClassNameW(front, &mut class).max(0) as usize;
        let caption = GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        if caption
            || is_shell(&String::from_utf16_lossy(&class[..len]))
            || GetWindowRect(front, &mut rect).is_err()
            || !GetMonitorInfoW(monitor, &mut info).as_bool()
        {
            return false;
        }
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}

/// What the app has to react to and nothing announces.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outside {
    pub fullscreen: bool,
    /// Size and place of the monitor: egui only reads it when it paints.
    pub monitor: [i32; 4],
    /// Minutes since 1970, for the clock in the pill. Also right after the computer wakes up.
    minute: i64,
}

/// Windows minimizes the windows of a monitor that goes away (lid closed, cable out), and without a taskbar entry
/// nobody can bring the island back.
#[cfg(target_os = "windows")]
fn undo_minimize(own: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible, SW_SHOWNOACTIVATE, ShowWindowAsync};
    // SAFETY: plain calls on our own window; a hidden one stays hidden.
    unsafe {
        if IsIconic(own).as_bool() && IsWindowVisible(own).as_bool() {
            let _ = ShowWindowAsync(own, SW_SHOWNOACTIVATE);
        }
    }
}

/// Looks outside once a second so the app can sleep until something changes.
#[cfg(target_os = "windows")]
pub fn outside(cc: &eframe::CreationContext<'_>) -> Option<Shared<Outside>> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    let own = hwnd(cc)?.0 as isize;
    let look = move || {
        let own = HWND(own as *mut _);
        undo_minimize(own);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: plain queries on our own window; `info` outlives the call.
        let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(own, MONITOR_DEFAULTTONEAREST), &mut info) };
        let m = info.rcMonitor;
        Outside {
            fullscreen: fullscreen_in_front(own),
            monitor: [m.left, m.top, m.right, m.bottom],
            minute: chrono::Utc::now().timestamp().div_euclid(60),
        }
    };
    let every = std::time::Duration::from_secs(1);
    Some(crate::poll::spawn(&cc.egui_ctx, every, true, move || look))
}

/// Elsewhere the OS keeps fullscreen windows above or on their own space, and the clock ticks every second.
#[cfg(not(target_os = "windows"))]
pub fn outside(_cc: &eframe::CreationContext<'_>) -> Option<Shared<Outside>> {
    None
}

/// Desktop and Start/task view windows also cover the monitor.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_shell(class: &str) -> bool {
    [
        "Progman",
        "WorkerW",
        "Windows.UI.Core.CoreWindow",
        "XamlExplorerHostIslandWindow",
        "ForegroundStaging",
    ]
    .contains(&class)
}

/// Accessory apps have no Dock icon and don't take over the menu bar.
#[cfg(target_os = "macos")]
pub fn no_activate(_cc: &eframe::CreationContext<'_>) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// Windows uses `keep_no_activate` every frame.
#[cfg(not(target_os = "macos"))]
pub fn no_activate(_cc: &eframe::CreationContext<'_>) {}

/// White capsule on transparent background, `w`x`h` RGBA.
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
pub enum Action {
    Toggle,
    Quit,
}

pub struct Tray {
    _icon: tray_icon::TrayIcon,
    rx: Receiver<Action>,
}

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
            .with_tooltip("desk-island");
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

/// Exe file name of the process owning `hwnd`.
#[cfg(target_os = "windows")]
pub fn exe_name(hwnd: windows::Win32::Foundation::HWND) -> Option<String> {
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
    Some(path.rsplit('\\').next()?.to_owned())
}

/// Name of the app in use, `None` when the user has been `away` that long or nothing is in front.
#[cfg(target_os = "windows")]
pub fn front_app(away: std::time::Duration) -> Option<String> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    let mut title = [0u16; 256];
    // SAFETY: plain Win32 calls; both buffers outlive them.
    let (exe, title) = unsafe {
        let known = GetLastInputInfo(&mut input).as_bool();
        // Wraps every 49 days, like the time it is compared with.
        let idle = GetTickCount().wrapping_sub(input.dwTime);
        if known && u128::from(idle) >= away.as_millis() {
            return None;
        }
        let window = GetForegroundWindow();
        let len = GetWindowTextW(window, &mut title);
        (exe_name(window)?, String::from_utf16_lossy(&title[..len as usize]))
    };
    app_label(&exe, &title)
}

#[cfg(not(target_os = "windows"))]
pub fn front_app(_away: std::time::Duration) -> Option<String> {
    None
}

/// The exe without its ending. Store apps share a host, so theirs is the end of the title ("photo.jpg - Photos").
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn app_label(exe: &str, title: &str) -> Option<String> {
    let name = exe.strip_suffix(".exe").or(exe.strip_suffix(".EXE")).unwrap_or(exe);
    let name = match name.to_lowercase().as_str() {
        "lockapp" | "logonui" => return None,
        "applicationframehost" => title.rsplit(" - ").next().unwrap_or_default(),
        _ => name,
    };
    let mut chars = name.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// No console flash when the GUI process runs a command line program.
pub fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_is_not_fullscreen() {
        assert!(is_shell("Progman"));
        assert!(!is_shell("Chrome_WidgetWin_1"));
    }

    #[test]
    fn pill_icon_is_capsule() {
        let px = pill_icon(32, 32);
        assert_eq!(px.len(), 32 * 32 * 4);
        let alpha = |x: usize, y: usize| px[(y * 32 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(16, 16), 255);
        assert_eq!(alpha(16, 2), 0);
    }

    #[test]
    fn names_the_app_in_front() {
        assert_eq!(app_label("Code.exe", "x").as_deref(), Some("Code"));
        assert_eq!(app_label("brave.exe", "bank").as_deref(), Some("Brave"));
        let host = "ApplicationFrameHost.exe";
        assert_eq!(app_label(host, "a - b.jpg - Photos").as_deref(), Some("Photos"));
        assert_eq!(app_label(host, ""), None);
        assert_eq!(app_label("LockApp.exe", "x"), None);
    }
}
