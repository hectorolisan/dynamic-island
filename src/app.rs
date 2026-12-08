use crate::i18n::{self, t};
use crate::{
    ai::Ai,
    clipboard::Clipboard,
    clock::Clock,
    config, credit,
    hotkeys::{self, Hotkey, Hotkeys},
    media::Media,
    notify::Notifications,
    stats::Stats,
    system::{self, Action, Tray},
    theme,
};
use eframe::egui::{self, Align, Layout, RichText, Vec2, ViewportCommand, pos2, vec2};
use std::time::{Duration, Instant};

pub const COLLAPSED: Vec2 = vec2(150.0, 32.0);
const EXPANDED: Vec2 = vec2(560.0, 250.0);
/// Grace period before collapsing once the pointer leaves.
const CLOSE_DELAY: Duration = Duration::from_millis(350);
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
            Tab::Clock => t("Reloj", "Clock"),
            Tab::Media => "Media",
            Tab::Ai => t("IA", "AI"),
            Tab::Notifications => t("Avisos", "Alerts"),
            Tab::Clipboard => t("Portapapeles", "Clipboard"),
            Tab::Stats => t("Sistema", "System"),
        }
    }
}

/// Top-center position for a window of `size` on a monitor of `monitor` width.
pub fn top_center(monitor: Vec2, size: Vec2) -> egui::Pos2 {
    pos2(((monitor.x - size.x) / 2.0).max(0.0), TOP_MARGIN)
}

pub struct IslandApp {
    expanded: bool,
    pinned: bool,
    settings: bool,
    last_hover: Instant,
    tab: Tab,
    placed_for: Option<Vec2>,
    clock: Clock,
    stats: Stats,
    clipboard: Clipboard,
    media: Media,
    ai: Ai,
    notifications: Notifications,
    tray: Option<Tray>,
    hotkeys: Option<Hotkeys>,
    visible: bool,
    autostart: bool,
}

impl IslandApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        theme::set_accent(theme::accent_index(&config::load_state().accent));
        system::flatten_window(cc);
        system::no_activate(cc);
        system::init_autostart();
        Self {
            expanded: false,
            pinned: false,
            settings: false,
            last_hover: Instant::now(),
            tab: Tab::Clock,
            placed_for: None,
            clock: Clock::default(),
            stats: Stats::new(&cc.egui_ctx),
            clipboard: Clipboard::new(&cc.egui_ctx),
            media: Media::new(&cc.egui_ctx),
            ai: Ai::new(&cc.egui_ctx),
            notifications: Notifications::new(&cc.egui_ctx),
            tray: Tray::new(&cc.egui_ctx),
            hotkeys: Hotkeys::new(&cc.egui_ctx),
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
        ui.centered_and_justified(|ui| match self.notifications.toast() {
            Some(toast) => ui.add(egui::Label::new(RichText::new(toast).small().color(p.brand)).truncate()),
            None => ui.label(self.clock.compact(p)),
        });
    }

    /// Expands on hover, collapses shortly after the pointer leaves. Hovering ends a hotkey pin.
    fn hover(&mut self, ctx: &egui::Context) {
        if self.pinned && ctx.input(|i| i.pointer.hover_pos().is_none()) {
            self.expanded = true;
        } else if ctx.input(|i| i.pointer.hover_pos().is_some()) {
            self.pinned = false;
            self.last_hover = Instant::now();
            self.expanded = true;
        } else if self.expanded {
            if self.last_hover.elapsed() >= CLOSE_DELAY {
                self.expanded = false;
                self.settings = false;
            } else {
                ctx.request_repaint_after(CLOSE_DELAY);
            }
        }
    }

    fn expanded_view(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                let active = !self.settings && self.tab == tab;
                let text = RichText::new(tab.label()).color(if active { p.brand } else { p.muted });
                if ui.selectable_label(active, text).clicked() {
                    self.tab = tab;
                    self.settings = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if gear(ui, p, self.settings)
                    .on_hover_text(t("Ajustes", "Settings"))
                    .clicked()
                {
                    self.settings = !self.settings;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.settings {
                self.settings_view(ui, p);
                return;
            }
            match self.tab {
                Tab::Clock => self.clock.ui(ui, p),
                Tab::Stats => self.stats.ui(ui, p),
                Tab::Clipboard => self.clipboard.ui(ui, p),
                Tab::Media => self.media.ui(ui, p),
                Tab::Ai => self.ai.ui(ui, p),
                Tab::Notifications => self.notifications.ui(ui, p),
            }
        });
    }

    fn hotkey(&mut self, ctx: &egui::Context, key: Hotkey) {
        if !self.visible {
            self.visible = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        }
        match key {
            Hotkey::Pin => {
                self.pinned = !self.pinned;
                self.expanded = self.pinned;
            }
            Hotkey::Clipboard => {
                (self.pinned, self.expanded, self.settings) = (true, true, false);
                self.tab = Tab::Clipboard;
            }
            Hotkey::Pomodoro => self.clock.pomodoro.toggle(Instant::now()),
        }
    }

    fn settings_view(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        let start = ui.checkbox(&mut self.autostart, t("Abrir al iniciar el sistema", "Open at login"));
        if start.changed() {
            system::set_autostart(self.autostart);
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Color principal", "Accent color")).color(p.fg));
        ui.horizontal_wrapped(|ui| {
            let theme = ui.ctx().theme();
            for (i, (name, ..)) in theme::ACCENTS.iter().enumerate() {
                if swatch(ui, p, theme::accent_color(i, theme), i == theme::accent())
                    .on_hover_text(*name)
                    .clicked()
                {
                    theme::set_accent(i);
                    theme::apply_style(ui.ctx());
                    config::save_state(&config::State {
                        accent: (*name).to_owned(),
                        ..config::load_state()
                    });
                }
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(t("Idioma", "Language")).color(p.fg));
        ui.horizontal(|ui| {
            let current = config::load_state();
            for (code, name) in i18n::CHOICES {
                if ui.selectable_label(current.lang == code, name).clicked() {
                    i18n::set(i18n::resolve(code));
                    config::save_state(&config::State {
                        lang: code.to_owned(),
                        ..current
                    });
                    break;
                }
            }
        });
        if self.hotkeys.is_some() {
            ui.add_space(10.0);
            ui.label(RichText::new(t("Atajos", "Shortcuts")).color(p.fg));
            for (keys, what) in hotkeys::hints() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(keys).font(theme::mono(11.0)).color(p.brand));
                    ui.label(RichText::new(what).color(p.muted));
                });
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| credit::show(ui, p));
    }
}

/// Gear icon painted by hand: no font in the binary has the glyph.
fn gear(ui: &mut egui::Ui, p: &theme::Palette, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
    let color = if active || response.hovered() { p.fg } else { p.muted };
    let (c, painter) = (rect.center(), ui.painter());
    for i in 0..8 {
        let dir = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
        painter.line_segment([c + dir * 5.0, c + dir * 8.0], egui::Stroke::new(2.6, color));
    }
    painter.circle_stroke(c, 4.6, egui::Stroke::new(2.2, color));
    response
}

fn swatch(ui: &mut egui::Ui, p: &theme::Palette, color: egui::Color32, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::click());
    let painter = ui.painter();
    let radius = if selected || response.hovered() { 9.5 } else { 8.5 };
    painter.circle_filled(rect.center(), radius, color);
    if selected {
        painter.circle_stroke(rect.center(), 12.0, egui::Stroke::new(2.0, p.fg));
    }
    response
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
        let keys = self.hotkeys.as_ref().map(Hotkeys::pressed).unwrap_or_default();
        for key in keys {
            self.hotkey(ctx, key);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.hover(&ctx);
        self.place_window(&ctx);
        self.clock.update(&ctx);
        self.notifications.update(&ctx);
        let showing = |tab| self.expanded && !self.settings && self.tab == tab;
        self.stats.set_visible(showing(Tab::Stats));
        self.ai.set_visible(showing(Tab::Ai));
        self.media.set_visible(showing(Tab::Media));
        let p = theme::palette(ctx.theme());
        let (radius, margin) = if self.expanded {
            (18, egui::Margin::symmetric(14, 10))
        } else {
            (16, egui::Margin::symmetric(12, 0))
        };
        egui::Frame::new()
            .fill(p.bg)
            .stroke(egui::Stroke::new(1.0, p.border))
            .corner_radius(radius)
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if self.expanded {
                    self.expanded_view(ui, &p);
                } else {
                    self.collapsed(ui, &p);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_on_monitor() {
        let pos = top_center(vec2(1920.0, 1080.0), COLLAPSED);
        assert_eq!(pos, pos2(885.0, TOP_MARGIN));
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
