use crate::i18n::t;
use eframe::egui;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// Keep the island expanded until pressed again or hovered.
    Pin,
    Clipboard,
    Pomodoro,
}

pub fn hints() -> [(&'static str, &'static str); 3] {
    [
        (t("Ctrl+Alt+Espacio", "Ctrl+Alt+Space"), t("fijar abierta", "pin open")),
        ("Ctrl+Alt+V", t("portapapeles", "clipboard")),
        ("Ctrl+Alt+P", "pomodoro"),
    ]
}

fn bindings() -> [(Hotkey, HotKey); 3] {
    let mods = Some(Modifiers::CONTROL | Modifiers::ALT);
    [
        (Hotkey::Pin, HotKey::new(mods, Code::Space)),
        (Hotkey::Clipboard, HotKey::new(mods, Code::KeyV)),
        (Hotkey::Pomodoro, HotKey::new(mods, Code::KeyP)),
    ]
}

fn which(id: u32) -> Option<Hotkey> {
    bindings().into_iter().find(|(_, k)| k.id() == id).map(|(h, _)| h)
}

pub struct Hotkeys {
    _manager: GlobalHotKeyManager,
    rx: Receiver<Hotkey>,
}

impl Hotkeys {
    /// None when the platform refuses (e.g. Wayland); keys taken by other apps are skipped.
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let manager = GlobalHotKeyManager::new().ok()?;
        for (_, key) in bindings() {
            let _ = manager.register(key);
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed
                && let Some(h) = which(e.id())
            {
                let _ = tx.send(h);
                ctx.request_repaint();
            }
        }));
        Some(Self { _manager: manager, rx })
    }

    pub fn pressed(&self) -> Vec<Hotkey> {
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ids_back_to_hotkeys() {
        for (h, key) in bindings() {
            assert_eq!(which(key.id()), Some(h));
        }
        assert_eq!(which(0), None);
    }
}
