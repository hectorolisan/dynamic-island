//! Color of a point of the screen chosen by the user. `pick` blocks: call it from its own thread.
use crate::color::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    Cancelled,
    /// No program to pick with (Linux).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Missing,
}

#[cfg(target_os = "windows")]
pub use windows_impl::pick;

/// Covers the screens with a picture of themselves, so the click reaches no app, and reads the color from it.
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::Fail;
    use crate::color::{Rgb, hex};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey, VK_ESCAPE};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    /// Pixels across the lens (odd, the middle one is picked) and the size it shows them at.
    const CELLS: i32 = 11;
    const CELL: i32 = 12;
    const SIDE: i32 = CELLS * CELL;
    /// Strip with the color and its hex code under the lens.
    const LABEL: i32 = 26;
    const GAP: i32 = 20;
    /// Time for the island to leave the screen.
    const HIDE: std::time::Duration = std::time::Duration::from_millis(200);

    /// Screen-sized picture in memory.
    struct Canvas {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
    }

    impl Canvas {
        fn new(screen: HDC, w: i32, h: i32) -> Self {
            // SAFETY: plain GDI calls; everything is released in `drop`.
            unsafe {
                let dc = CreateCompatibleDC(Some(screen));
                let bitmap = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(dc, bitmap.into());
                Self { dc, bitmap, old }
            }
        }

        fn copy(&self, from: HDC, r: RECT, x: i32, y: i32) {
            blit(self.dc, r, from, x, y);
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            // SAFETY: created in `new` and not used after.
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap.into());
                let _ = DeleteDC(self.dc);
            }
        }
    }

    /// Fills `r` of `to` with what `from` has at (`x`, `y`).
    fn blit(to: HDC, r: RECT, from: HDC, x: i32, y: i32) {
        // SAFETY: a wrong handle only makes the call fail.
        let _ = unsafe {
            BitBlt(
                to,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(from),
                x,
                y,
                SRCCOPY,
            )
        };
    }

    fn fill(dc: HDC, r: RECT, color: COLORREF, frame: bool) {
        // SAFETY: the brush is deleted right after its use.
        unsafe {
            let brush = CreateSolidBrush(color);
            if frame {
                FrameRect(dc, &r, brush);
            } else {
                FillRect(dc, &r, brush);
            }
            let _ = DeleteObject(brush.into());
        }
    }

    fn from_colorref(c: COLORREF) -> Rgb {
        [c.0 as u8, (c.0 >> 8) as u8, (c.0 >> 16) as u8]
    }

    /// Next to the pointer, on the other side when it would leave the `monitor`.
    fn lens_at(at: POINT, monitor: RECT) -> RECT {
        let (w, h) = (SIDE, SIDE + LABEL);
        let left = if at.x + GAP + w > monitor.right {
            at.x - GAP - w
        } else {
            at.x + GAP
        };
        let top = if at.y + GAP + h > monitor.bottom {
            at.y - GAP - h
        } else {
            at.y + GAP
        };
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    fn draw_lens(shot: &Canvas, back: &Canvas, r: RECT, at: POINT, font: HFONT) {
        let (black, white) = (COLORREF(0), COLORREF(0x00FF_FFFF));
        // SAFETY: GDI calls on our own canvases; `text` outlives them.
        unsafe {
            let color = GetPixel(shot.dc, at.x, at.y);
            fill(back.dc, r, black, false);
            let half = CELLS / 2;
            SetStretchBltMode(back.dc, COLORONCOLOR);
            let _ = StretchBlt(
                back.dc,
                r.left,
                r.top,
                SIDE,
                SIDE,
                Some(shot.dc),
                at.x - half,
                at.y - half,
                CELLS,
                CELLS,
                SRCCOPY,
            );
            let (x, y) = (r.left + half * CELL, r.top + half * CELL);
            for (grow, line) in [(1, black), (0, white)] {
                let cell = RECT {
                    left: x - grow,
                    top: y - grow,
                    right: x + CELL + grow,
                    bottom: y + CELL + grow,
                };
                fill(back.dc, cell, line, true);
            }
            let mut label = RECT {
                top: r.bottom - LABEL,
                ..r
            };
            fill(back.dc, label, color, false);
            let rgb = from_colorref(color);
            let light = 299 * u32::from(rgb[0]) + 587 * u32::from(rgb[1]) + 114 * u32::from(rgb[2]) > 140_000;
            let mut text: Vec<u16> = hex(rgb).encode_utf16().collect();
            let old = SelectObject(back.dc, font.into());
            SetBkMode(back.dc, TRANSPARENT);
            SetTextColor(back.dc, if light { black } else { white });
            DrawTextW(back.dc, &mut text, &mut label, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(back.dc, old);
            fill(back.dc, r, black, true);
        }
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: called by Windows with valid arguments.
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    pub fn pick() -> Result<Rgb, Fail> {
        std::thread::sleep(HIDE);
        // SAFETY: plain Win32 calls from the thread that owns the window; all handles are released before returning.
        unsafe {
            let (x0, y0) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            );
            let all = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            let screen = GetDC(None);
            let (shot, back) = (Canvas::new(screen, w, h), Canvas::new(screen, w, h));
            shot.copy(screen, all, x0, y0);
            back.copy(shot.dc, all, 0, 0);
            ReleaseDC(None, screen);

            let name = w!("desk-island-picker");
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&class);
            // No activation: the app in front keeps its focus and its menus.
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = CreateWindowExW(style, name, w!(""), WS_POPUP, x0, y0, w, h, None, None, None, None);
            let Ok(window) = window else {
                return Err(Fail::Cancelled);
            };
            let font = CreateFontW(
                -16,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Consolas"),
            );
            let dc = GetDC(Some(window));
            let mut lens = RECT::default();
            let mut follow = |at: POINT| {
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let on_screen = POINT {
                    x: at.x + x0,
                    y: at.y + y0,
                };
                let _ = GetMonitorInfoW(MonitorFromPoint(on_screen, MONITOR_DEFAULTTONEAREST), &mut info);
                let monitor = RECT {
                    right: info.rcMonitor.right - x0,
                    bottom: info.rcMonitor.bottom - y0,
                    ..Default::default()
                };
                let new = lens_at(at, monitor);
                back.copy(shot.dc, lens, lens.left, lens.top);
                draw_lens(&shot, &back, new, at, font);
                blit(dc, lens, back.dc, lens.left, lens.top);
                blit(dc, new, back.dc, new.left, new.top);
                lens = new;
            };
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            // The window never has the keyboard, so Esc comes as a hotkey while it is open.
            let _ = RegisterHotKey(Some(window), 1, HOT_KEY_MODIFIERS(0), u32::from(VK_ESCAPE.0));
            let mut at = POINT::default();
            if GetCursorPos(&mut at).is_ok() {
                follow(POINT {
                    x: at.x - x0,
                    y: at.y - y0,
                });
            }

            let mut picked = Err(Fail::Cancelled);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let at = POINT {
                    x: i32::from(msg.lParam.0 as i16),
                    y: i32::from((msg.lParam.0 >> 16) as i16),
                };
                match msg.message {
                    WM_PAINT if msg.hwnd == window => {
                        let mut paint = PAINTSTRUCT::default();
                        let target = BeginPaint(window, &mut paint);
                        blit(target, all, back.dc, 0, 0);
                        let _ = EndPaint(window, &paint);
                    }
                    WM_MOUSEMOVE => follow(at),
                    // On release, or the app below would get half a click.
                    WM_LBUTTONUP => {
                        picked = Ok(from_colorref(GetPixel(shot.dc, at.x, at.y)));
                        break;
                    }
                    WM_RBUTTONUP | WM_HOTKEY => break,
                    _ => {
                        DispatchMessageW(&msg);
                    }
                }
            }
            let _ = UnregisterHotKey(Some(window), 1);
            ReleaseDC(Some(window), dc);
            let _ = DestroyWindow(window);
            let _ = UnregisterClassW(name, None);
            let _ = DeleteObject(font.into());
            picked
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn lens_stays_on_the_monitor() {
            let monitor = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            let near = lens_at(POINT { x: 100, y: 100 }, monitor);
            assert_eq!((near.left, near.top), (120, 120));
            let corner = lens_at(POINT { x: 1919, y: 1079 }, monitor);
            assert!(corner.right < 1919 && corner.bottom < 1079);
        }

        #[test]
        fn colorref_is_backwards() {
            assert_eq!(from_colorref(COLORREF(0x00FF_901E)), [0x1E, 0x90, 0xFF]);
        }
    }
}

/// The color panel of the system, which has its own dropper.
#[cfg(target_os = "macos")]
pub fn pick() -> Result<Rgb, Fail> {
    let out = std::process::Command::new("osascript")
        .args(["-e", "choose color"])
        .output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    text.ok().and_then(|t| from_panel(&t)).ok_or(Fail::Cancelled)
}

/// "65535, 0, 32896": 16 bits per channel.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn from_panel(text: &str) -> Option<Rgb> {
    let parts: Vec<u16> = text.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
    let [r, g, b] = parts[..] else { return None };
    Some([r, g, b].map(|v| (f32::from(v) / 257.0).round() as u8))
}

/// `hyprpicker` on Wayland, `xcolor` on X11: whichever is installed.
#[cfg(target_os = "linux")]
pub fn pick() -> Result<Rgb, Fail> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let program = if wayland { "hyprpicker" } else { "xcolor" };
    // Hex is the default of both; NO_COLOR keeps the terminal codes of hyprpicker out.
    let out = std::process::Command::new(program).env("NO_COLOR", "1").output();
    let out = out.map_err(|_| Fail::Missing)?;
    crate::color::read_hex_line(&String::from_utf8_lossy(&out.stdout)).ok_or(Fail::Cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mac_panel() {
        assert_eq!(from_panel("65535, 0, 32896\n"), Some([255, 0, 128]));
        assert_eq!(from_panel(""), None);
        assert_eq!(from_panel("1, 2"), None);
    }
}
