#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod clipboard;
mod clock;
mod credit;
mod media;
mod poll;
mod stats;
mod theme;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Dynamic Island")
            .with_inner_size([360.0, 40.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false),
        ..Default::default()
    };
    eframe::run_native(
        "dynamic-island",
        options,
        Box::new(|cc| Ok(Box::new(app::IslandApp::new(cc)))),
    )
}
