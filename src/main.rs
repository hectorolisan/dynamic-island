#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod calendar;
mod claude_api;
mod clipboard;
mod clock;
mod color;
mod config;
mod controls;
mod convert;
mod credit;
mod github;
mod hotkeys;
mod i18n;
mod icons;
mod media;
mod notes;
mod notify;
mod picker;
mod poll;
mod reminders;
mod search;
mod sessions;
mod stats;
#[cfg(target_os = "windows")]
mod switches;
mod system;
mod theme;
mod update;
mod usage;
mod weather;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    i18n::set(i18n::resolve(&config::load_state().lang));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "hook") {
        std::process::exit(notify::run_hook(&args[1..]));
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("desk-island")
            .with_inner_size(app::COLLAPSED)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_has_shadow(false)
            .with_active(false),
        ..Default::default()
    };
    eframe::run_native(
        "dynamic-island",
        options,
        Box::new(|cc| Ok(Box::new(app::IslandApp::new(cc)))),
    )
}
