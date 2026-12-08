use crate::{
    ai::Ai,
    clipboard::Clipboard,
    clock::Clock,
    credit,
    media::Media,
    notify::Notifications,
    stats::Stats,
    system::{self, Action, Tray},
    theme,
};
use eframe::egui::{self, Align, Layout, RichText, Vec2, ViewportCommand, pos2, vec2};

const COLLAPSED: Vec2 = vec2(360.0, 40.0);
const EXPANDED: Vec2 = vec2(560.0, 340.0);
const TOP_MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Clock,
    Media,
    Ai,
    Notifications,
    Clipboard,
    Stats,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Clock,
        Tab::Media,
        Tab::Ai,
        Tab::Notifications,
        Tab::Clipboard,
        Tab::Stats,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Clock => "Reloj",
            Tab::Media => "Media",
            Tab::Ai => "IA",
            Tab::Notifications => "Avisos",
            Tab::Clipboard => "Portapapeles",
            Tab::Stats => "Sistema",
        }
    }
}

/// Top-center position for a window of `size` on a monitor of `monitor` width.
pub fn top_center(monitor: Vec2, size: Vec2) -> egui::Pos2 {
    pos2(((monitor.x - size.x) / 2.0).max(0.0), TOP_MARGIN)
}

pub struct IslandApp {
    expanded: bool,
    tab: Tab,
    placed_for: Option<Vec2>,
    clock: Clock,
    stats: Stats,
    clipboard: Clipboard,
    media: Media,
    ai: Ai,
    notifications: Notifications,
    tray: Option<Tray>,
    visible: bool,
    autostart: bool,
}

impl IslandApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        system::init_autostart();
        Self {
            expanded: false,
            tab: Tab::Clock,
            placed_for: None,
            clock: Clock::default(),
            stats: Stats::new(&cc.egui_ctx),
            clipboard: Clipboard::new(&cc.egui_ctx),
            media: Media::new(&cc.egui_ctx),
            ai: Ai::new(&cc.egui_ctx),
            notifications: Notifications::new(&cc.egui_ctx),
            tray: Tray::new(&cc.egui_ctx),
            visible: true,
            autostart: system::autostart_enabled(),
        }
    }

    fn size(&self) -> Vec2 {
        if self.expanded { EXPANDED } else { COLLAPSED }
    }

    fn place_window(&mut self, ctx: &egui::Context) {
        let size = self.size();
        if self.placed_for == Some(size) {
            return;
        }
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else {
            return;
        };
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(top_center(monitor, size)));
        self.placed_for = Some(size);
    }

    fn collapsed(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        ui.horizontal_centered(|ui| {
            self.clock.compact(ui, p);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.notifications.compact(ui, p) {
                    self.media.compact(ui, p);
                }
            });
        });
    }

    fn expanded_view(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                let text = RichText::new(tab.label()).color(if self.tab == tab { p.fg } else { p.muted });
                if ui.selectable_label(self.tab == tab, text).clicked() {
                    self.tab = tab;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("▲").on_hover_text("Contraer").clicked() {
                    self.expanded = false;
                }
                let start = ui.checkbox(&mut self.autostart, RichText::new("Inicio").small().color(p.muted));
                if start.on_hover_text("Abrir al iniciar el sistema").changed() {
                    system::set_autostart(self.autostart);
                }
            });
        });
        ui.separator();
        let body = ui.available_height() - 28.0;
        egui::ScrollArea::vertical()
            .max_height(body)
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Clock => self.clock.ui(ui, p),
                Tab::Stats => self.stats.ui(ui, p),
                Tab::Clipboard => self.clipboard.ui(ui, p),
                Tab::Media => self.media.ui(ui, p),
                Tab::Ai => self.ai.ui(ui, p),
                Tab::Notifications => self.notifications.ui(ui, p),
            });
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| credit::show(ui, p));
    }
}

impl eframe::App for IslandApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let actions = self.tray.as_ref().map(Tray::actions).unwrap_or_default();
        for action in actions {
            match action {
                Action::Toggle => {
                    self.visible = !self.visible;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(self.visible));
                }
                Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.place_window(&ctx);
        self.clock.update(&ctx);
        self.notifications.update(&ctx);
        let p = theme::palette(ctx.theme());
        let frame = egui::Frame::new()
            .fill(p.bg)
            .stroke(egui::Stroke::new(1.0, p.border))
            .corner_radius(20)
            .inner_margin(egui::Margin::symmetric(14, 8));
        let response = frame
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if self.expanded {
                    self.expanded_view(ui, &p);
                } else {
                    self.collapsed(ui, &p);
                }
            })
            .response;
        if !self.expanded && response.interact(egui::Sense::click()).clicked() {
            self.expanded = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_on_monitor() {
        let pos = top_center(vec2(1920.0, 1080.0), COLLAPSED);
        assert_eq!(pos, pos2(780.0, TOP_MARGIN));
    }

    #[test]
    fn never_negative() {
        assert_eq!(top_center(vec2(100.0, 100.0), EXPANDED).x, 0.0);
    }

    #[test]
    fn tabs_have_spanish_labels() {
        assert_eq!(Tab::ALL.map(Tab::label)[4], "Portapapeles");
    }
}
