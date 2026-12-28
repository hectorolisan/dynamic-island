use crate::i18n::{self, t};
use crate::{
    ai::Ai,
    clipboard::Clipboard,
    clock::Clock,
    color::Colors,
    config,
    controls::Controls,
    convert::Convert,
    credit,
    hotkeys::{self, Hotkey, Hotkeys},
    icons::Icon,
    media::Media,
    notes::Notes,
    notify::Notifications,
    poll::Shared,
    reminders::Reminders,
    search::Search,
    stats::Stats,
    system::{self, Action, Outside, Tray},
    theme,
    update::Update,
    usage::Usage,
    weather::Weather,
    widgets,
};
use eframe::egui::{self, Align, Layout, RichText, Vec2, ViewportCommand, pos2, vec2};
use std::time::{Duration, Instant};

pub const COLLAPSED: Vec2 = vec2(150.0, 32.0);
const EXPANDED: Vec2 = vec2(560.0, 270.0);
/// Width of a tab without its name.
const TAB_ICON: f32 = 26.0;
/// Seconds for the tab highlight slide and the pane fade-in.
const TAB_ANIMATION: f32 = 0.2;
/// Grace period before collapsing once the pointer leaves.
const CLOSE_DELAY: Duration = Duration::from_millis(350);
const MARGIN: f32 = 8.0;
/// Top edge below the tabs of a maximized browser (`State::lowered`).
const LOWERED: f32 = 44.0;
/// Accent swatches per row in settings (18 colors: 2 rows).
const SWATCH_COLUMNS: usize = 9;
const CREDIT_HEIGHT: f32 = 22.0;
/// Seconds for the expand/collapse animation.
const ANIMATION: f32 = 0.22;

/// Time for the OS to hand over the keyboard after a click on a text field.
const FOCUS_GRACE: Duration = Duration::from_millis(500);
/// The OS may shove windows around right after a display change: keep placing the island for this long.
const SETTLE: Duration = Duration::from_secs(1);

/// Expanded size, shrunk to fit narrow (portrait) monitors.
pub fn expanded_on(monitor: Vec2, top: f32) -> Vec2 {
    EXPANDED.min(monitor - vec2(MARGIN * 2.0, top + MARGIN)).max(COLLAPSED)
}

/// Window size at animation progress `t` (0 collapsed, 1 `expanded`), whole pixels.
pub fn size_at(t: f32, expanded: Vec2) -> Vec2 {
    (COLLAPSED + (expanded - COLLAPSED) * t.clamp(0.0, 1.0)).round()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Clock,
    Weather,
    Search,
    Controls,
    Agenda,
    Notes,
    Media,
    Ai,
    Notifications,
    Clipboard,
    Convert,
    Color,
    Stats,
    Usage,
}

impl Tab {
    pub const ALL: [Tab; 14] = [
        Tab::Clock,
        Tab::Weather,
        Tab::Search,
        Tab::Controls,
        Tab::Agenda,
        Tab::Notes,
        Tab::Media,
        Tab::Ai,
        Tab::Notifications,
        Tab::Clipboard,
        Tab::Convert,
        Tab::Color,
        Tab::Stats,
        Tab::Usage,
    ];

    /// Stable id stored in `State::hidden`.
    pub fn key(self) -> &'static str {
        match self {
            Tab::Clock => "clock",
            Tab::Weather => "weather",
            Tab::Search => "search",
            Tab::Controls => "controls",
            Tab::Agenda => "agenda",
            Tab::Notes => "notes",
            Tab::Media => "media",
            Tab::Ai => "ai",
            Tab::Notifications => "notifications",
            Tab::Clipboard => "clipboard",
            Tab::Convert => "convert",
            Tab::Color => "color",
            Tab::Stats => "stats",
            Tab::Usage => "usage",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::Clock => t("Reloj", "Clock"),
            Tab::Weather => t("Tiempo", "Weather"),
            Tab::Search => t("Buscar", "Search"),
            Tab::Controls => t("Controles", "Controls"),
            Tab::Agenda => t("Agenda", "Calendar"),
            Tab::Notes => t("Notas", "Notes"),
            Tab::Media => t("Multimedia", "Media"),
            Tab::Ai => t("IA", "AI"),
            Tab::Notifications => t("Avisos", "Alerts"),
            Tab::Clipboard => t("Portapapeles", "Clipboard"),
            Tab::Convert => t("Convertir", "Convert"),
            Tab::Color => "Color",
            Tab::Stats => t("Sistema", "System"),
            Tab::Usage => t("Uso", "Usage"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::Clock => Icon::Clock,
            Tab::Weather => Icon::PartCloud,
            Tab::Search => Icon::Search,
            Tab::Controls => Icon::Sliders,
            Tab::Agenda => Icon::Calendar,
            Tab::Notes => Icon::Page,
            Tab::Media => Icon::Note,
            Tab::Ai => Icon::Spark,
            Tab::Notifications => Icon::Bell,
            Tab::Clipboard => Icon::Clipboard,
            Tab::Convert => Icon::Convert,
            Tab::Color => Icon::Dropper,
            Tab::Stats => Icon::Pulse,
            Tab::Usage => Icon::Hourglass,
        }
    }
}

/// How alerts come into the pill (`State::toast`), empty for the default.
pub const TOASTS: [&str; 3] = ["", "side", "none"];
/// Seconds an alert takes to push the clock out, and the clock to come back.
const SWAP: f32 = 0.35;

/// Offsets of what enters and what leaves a pill of `size`, `t` (0 to 1) into the change.
fn swap_offsets(choice: &str, t: f32, size: Vec2) -> (Vec2, Vec2) {
    let from = match choice {
        "side" => vec2(size.x, 0.0),
        _ => vec2(0.0, size.y),
    };
    (from * (1.0 - t), from * -t)
}

/// What the pill shows, `None` for the clock, and what it showed before.
struct Pill {
    now: Option<String>,
    before: Option<String>,
    changed: Instant,
}

pub const POSITIONS: [&str; 3] = ["left", "", "right"];

/// Top position (`left`, `right`, else center) for a window of `size` on a monitor of `monitor` width.
pub fn place(monitor: Vec2, size: Vec2, position: &str, top: f32) -> egui::Pos2 {
    let x = match position {
        "left" => MARGIN * 2.0,
        "right" => monitor.x - size.x - MARGIN * 2.0,
        _ => (monitor.x - size.x) / 2.0,
    };
    pos2(x.max(0.0), top)
}

/// Visible tabs; the clock is always kept.
pub fn shown_tabs(hidden: &[String]) -> Vec<Tab> {
    Tab::ALL
        .into_iter()
        // Only Windows tells which app is in front, see `system::front_app`.
        .filter(|t| *t != Tab::Usage || cfg!(target_os = "windows"))
        .filter(|t| *t == Tab::Clock || !hidden.iter().any(|h| h == t.key()))
        .collect()
}

pub struct IslandApp {
    expanded: bool,
    pinned: bool,
    settings: bool,
    last_hover: Instant,
    tab: Tab,
    switched: Instant,
    /// Monitor (size in points, place in pixels) and window size of the last placement.
    placed_for: Option<(Vec2, [i32; 4], Vec2)>,
    monitor_changed: Instant,
    pill: Pill,
    state: config::State,
    clock: Clock,
    search: Search,
    controls: Controls,
    reminders: Reminders,
    notes: Notes,
    convert: Convert,
    color: Colors,
    stats: Stats,
    update: Update,
    usage: Usage,
    weather: Weather,
    clipboard: Clipboard,
    media: Media,
    ai: Ai,
    notifications: Notifications,
    tray: Option<Tray>,
    hotkeys: Option<Hotkeys>,
    /// Shown by the user (tray).
    visible: bool,
    /// Hidden for now behind a fullscreen app.
    covered: bool,
    /// What the window was last told, see `show_window`.
    shown: bool,
    outside: Option<Shared<Outside>>,
    /// A text field has the keyboard: since when, and the window that had it before.
    typing: Option<(Instant, isize)>,
    autostart: bool,
}

impl IslandApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let state = config::load_state();
        theme::set_accent(theme::accent_index(&state.accent));
        cc.egui_ctx.set_theme(theme::preference(&state.theme));
        system::flatten_window(cc);
        system::no_activate(cc);
        system::init_autostart();
        let tab = debug_tab();
        let usage = Usage::new(state.usage);
        let weather = Weather::new(&cc.egui_ctx, state.place.clone());
        Self {
            expanded: false,
            pinned: tab.is_some(),
            settings: false,
            last_hover: Instant::now(),
            tab: tab.unwrap_or(Tab::Clock),
            switched: Instant::now(),
            placed_for: None,
            monitor_changed: Instant::now(),
            pill: Pill {
                now: None,
                before: None,
                changed: Instant::now(),
            },
            state,
            clock: Clock::default(),
            search: Search::new(&cc.egui_ctx),
            controls: Controls::new(&cc.egui_ctx),
            reminders: Reminders::new(),
            notes: Notes::new(),
            convert: Convert::default(),
            color: Colors::default(),
            stats: Stats::new(&cc.egui_ctx),
            update: Update::new(&cc.egui_ctx),
            usage,
            weather,
            clipboard: Clipboard::new(&cc.egui_ctx),
            media: Media::new(&cc.egui_ctx),
            ai: Ai::new(&cc.egui_ctx),
            notifications: Notifications::new(&cc.egui_ctx),
            tray: Tray::new(&cc.egui_ctx),
            hotkeys: Hotkeys::new(&cc.egui_ctx),
            visible: true,
            covered: false,
            shown: true,
            outside: system::outside(cc),
            typing: None,
            autostart: system::autostart_enabled(),
        }
    }

    /// Resizes and recenters when the island or the monitor (rotation, resolution, scale) changes size.
    fn place_window(&mut self, ctx: &egui::Context, t: f32) {
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else {
            return;
        };
        let top = if self.state.lowered { LOWERED } else { MARGIN };
        let size = size_at(t, expanded_on(monitor, top));
        // Another screen can have the same size in points.
        let area = self.outside.as_ref().map(|o| o.get().monitor).unwrap_or_default();
        if self.placed_for.is_some_and(|(m, a, _)| (m, a) != (monitor, area)) {
            self.monitor_changed = Instant::now();
        }
        let settling = self.monitor_changed.elapsed() <= SETTLE;
        if self.placed_for == Some((monitor, area, size)) && !settling {
            return;
        }
        if settling {
            ctx.request_repaint_after(SETTLE / 2);
        }
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(place(
            monitor,
            size,
            &self.state.position,
            top,
        )));
        self.placed_for = Some((monitor, area, size));
    }

    fn collapsed(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        let toast = self.notifications.toast();
        if toast != self.pill.now {
            self.pill.before = std::mem::replace(&mut self.pill.now, toast);
            self.pill.changed = Instant::now();
        }
        let rect = ui.max_rect();
        let paint = |text: &Option<String>, offset: Vec2, opacity: f32| {
            let text: egui::WidgetText = match text {
                Some(toast) => RichText::new(toast).small().color(p.brand).into(),
                None => self.clock.compact(p).into(),
            };
            let wrap = Some(egui::TextWrapMode::Truncate);
            let galley = text.into_galley(ui, wrap, rect.width(), egui::TextStyle::Body);
            let mut painter = ui.painter().with_clip_rect(rect);
            painter.multiply_opacity(opacity);
            painter.galley(rect.center() - galley.size() / 2.0 + offset, galley, p.fg);
        };
        let t = (self.pill.changed.elapsed().as_secs_f32() / SWAP).min(1.0);
        if t >= 1.0 || self.pill.now == self.pill.before || self.state.toast == "none" {
            paint(&self.pill.now, Vec2::ZERO, 1.0);
            return;
        }
        let t = egui::emath::easing::cubic_out(t);
        let (enter, leave) = swap_offsets(&self.state.toast, t, rect.size());
        paint(&self.pill.before, leave, 1.0 - t);
        paint(&self.pill.now, enter, t);
        ui.ctx().request_repaint();
    }

    /// Files dragged over the island open the converter, which stays open after the drop until the pointer comes and goes.
    fn drops(&mut self, ctx: &egui::Context) {
        if self.state.hidden.iter().any(|h| h == Tab::Convert.key()) {
            return;
        }
        let (over, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if over || !dropped.is_empty() {
            self.switch(Tab::Convert, false);
            self.last_hover = Instant::now();
            self.expanded = true;
        }
        let files: Vec<_> = dropped.into_iter().map(|f| f.path().into()).collect();
        if !files.is_empty() {
            self.convert.drop_files(files);
            self.pinned = true;
        }
    }

    /// Expands on hover, collapses shortly after the pointer leaves. Hovering ends a hotkey pin.
    fn hover(&mut self, ctx: &egui::Context) {
        let hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
        if self.typing.is_some() || (self.pinned && !hovered) {
            self.expanded = true;
        } else if hovered {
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

    /// Lends the keyboard to the island while a text field is focused; clicking another window ends it.
    fn keyboard(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        match (ctx.text_edit_focused(), self.typing) {
            (true, None) => {
                self.typing = Some((Instant::now(), system::take_focus(frame)));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            (true, Some((since, _))) => {
                let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
                if !focused && since.elapsed() > FOCUS_GRACE {
                    ctx.memory_mut(|m| m.stop_text_input());
                }
            }
            (false, Some((_, previous))) => {
                self.typing = None;
                self.last_hover = Instant::now();
                system::give_back_focus(frame, previous);
            }
            (false, None) => system::keep_no_activate(frame),
        }
    }

    fn switch(&mut self, tab: Tab, settings: bool) {
        if (self.tab, self.settings) != (tab, settings) {
            self.switched = Instant::now();
        }
        (self.tab, self.settings) = (tab, settings);
    }

    /// Icon tabs, the active one with its name, over a filled highlight that slides to it.
    fn tab_bar(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        let highlight = ui.painter().add(egui::Shape::Noop);
        let mut active_rect = None;
        for tab in shown_tabs(&self.state.hidden) {
            let active = !self.settings && self.tab == tab;
            let name = active.then(|| {
                ui.painter().layout_no_wrap(
                    tab.label().to_owned(),
                    egui::FontId::proportional(12.5),
                    egui::Color32::PLACEHOLDER,
                )
            });
            let width = TAB_ICON + name.as_ref().map_or(0.0, |n| n.size().x + 4.0);
            let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), egui::Sense::click());
            let color = if active || response.hovered() { p.fg } else { p.muted };
            let center = pos2(rect.left() + TAB_ICON / 2.0, rect.center().y);
            tab.icon().paint(ui.painter(), center, 15.0, color);
            if let Some(name) = name {
                let min = pos2(center.x + 12.0, rect.center().y - name.size().y / 2.0);
                ui.painter().galley(min, name, color);
                active_rect = Some(rect);
            }
            if response.on_hover_text(tab.label()).clicked() {
                self.switch(tab, false);
            }
        }
        if let Some(r) = active_rect {
            let id = ui.scope_id().with("tab-highlight");
            let ctx = ui.ctx();
            let x = ctx.animate_value_with_time(id.with("x"), r.left(), TAB_ANIMATION);
            let w = ctx.animate_value_with_time(id.with("w"), r.width(), TAB_ANIMATION);
            let rect = egui::Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
            ui.painter().set(highlight, egui::Shape::rect_filled(rect, 8, p.border));
        }
    }

    fn expanded_view(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            self.tab_bar(ui, p);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if gear(ui, p, self.settings)
                    .on_hover_text(t("Ajustes", "Settings"))
                    .clicked()
                {
                    self.switch(self.tab, !self.settings);
                }
                if let Some((tag, url)) = self.update.available() {
                    ui.add_space(6.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                    let hint = format!("{} {tag}", t("Descargar la versión", "Download version"));
                    if widgets::icon_button(ui, p, rect, ui.scope_id().with("update"), Icon::Download, true)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            });
        });
        ui.separator();
        let fade = fade_in(self.switched.elapsed().as_secs_f32());
        if fade < 1.0 {
            ui.multiply_opacity(fade);
            ui.ctx().request_repaint();
        }
        // These scroll only their list, so the heatmap, the month and the note stay put.
        if !self.settings && matches!(self.tab, Tab::Notifications | Tab::Agenda | Tab::Notes | Tab::Search) {
            match self.tab {
                Tab::Agenda => self.reminders.ui(ui, p),
                Tab::Notes => self.notes.ui(ui, p),
                Tab::Search => self.search.ui(ui, p),
                _ => self.notifications.ui(ui, p),
            }
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.settings {
                self.settings_view(ui, p);
                return;
            }
            match self.tab {
                Tab::Clock => self.clock.ui(ui, p),
                Tab::Weather => {
                    if let Some(place) = self.weather.ui(ui, p) {
                        self.state.place = place;
                        config::save_state(&self.state);
                    }
                }
                Tab::Controls => self.controls.ui(ui, p),
                Tab::Usage => {
                    if let Some(on) = self.usage.ui(ui, p) {
                        self.state.usage = on;
                        config::save_state(&self.state);
                    }
                }
                Tab::Convert => {
                    let over = ui.input(|i| !i.raw.hovered_files.is_empty());
                    self.convert.ui(ui, p, over);
                }
                Tab::Color => {
                    self.color.ui(ui, p);
                }
                Tab::Stats => self.stats.ui(ui, p),
                Tab::Clipboard => self.clipboard.ui(ui, p),
                Tab::Media => self.media.ui(ui, p),
                Tab::Ai => self.ai.ui(ui, p),
                Tab::Agenda | Tab::Notes | Tab::Notifications | Tab::Search => {}
            }
        });
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        let show = self.visible && !self.covered && !self.color.picking();
        if show != self.shown {
            self.shown = show;
            ctx.send_viewport_cmd(ViewportCommand::Visible(show));
        }
    }

    /// Hides the island behind fullscreen apps and brings it back after.
    fn check_cover(&mut self) {
        let fullscreen = self.outside.as_ref().is_some_and(|o| o.get().fullscreen);
        let covered = fullscreen && !self.state.over_fullscreen && !self.pinned;
        self.covered = covered;
    }

    fn hotkey(&mut self, key: Hotkey) {
        self.visible = true;
        match key {
            Hotkey::Pin => {
                self.pinned = !self.pinned;
                self.expanded = self.pinned;
            }
            Hotkey::Clipboard => {
                (self.pinned, self.expanded) = (true, true);
                self.switch(Tab::Clipboard, false);
            }
            Hotkey::Pomodoro => self.clock.pomodoro.toggle(Instant::now()),
        }
    }

    fn settings_view(&mut self, ui: &mut egui::Ui, p: &theme::Palette) {
        let start = tinted(ui, p.tint("yellow"), |ui| {
            ui.checkbox(&mut self.autostart, t("Abrir al iniciar el sistema", "Open at login"))
        });
        if start.changed() {
            system::set_autostart(self.autostart);
            // Windows keeps a startup turned off from Task Manager off.
            self.autostart = system::autostart_enabled();
        }
        // Only Windows needs it, see `system::fullscreen_in_front`.
        if cfg!(target_os = "windows") {
            let over = tinted(ui, p.tint("yellow"), |ui| {
                ui.checkbox(
                    &mut self.state.over_fullscreen,
                    t("Mostrar sobre apps en pantalla completa", "Show over fullscreen apps"),
                )
            });
            if over.changed() {
                config::save_state(&self.state);
            }
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Color principal", "Accent color")).color(p.fg));
        let theme = ui.ctx().theme();
        for row in 0..theme::ACCENTS.len().div_ceil(SWATCH_COLUMNS) {
            ui.horizontal(|ui| {
                let start = row * SWATCH_COLUMNS;
                let end = (start + SWATCH_COLUMNS).min(theme::ACCENTS.len());
                for i in start..end {
                    let name = theme::ACCENTS[i].0;
                    if swatch(ui, p, i, theme, i == theme::accent())
                        .on_hover_text(name)
                        .clicked()
                    {
                        theme::set_accent(i);
                        theme::apply_style(ui.ctx());
                        self.state.accent = name.to_owned();
                        config::save_state(&self.state);
                    }
                }
            });
        }
        ui.add_space(6.0);
        let themes = theme::THEMES.map(|c| (c, theme_label(c)));
        if let Some(c) = choice(ui, p, p.tint("violet"), t("Tema", "Theme"), &themes, &self.state.theme) {
            ui.ctx().set_theme(theme::preference(c));
            self.state.theme = c.to_owned();
            config::save_state(&self.state);
        }
        let positions = POSITIONS.map(|c| (c, position_label(c)));
        if let Some(c) = choice(
            ui,
            p,
            p.tint("cyan"),
            t("Posición", "Position"),
            &positions,
            &self.state.position,
        ) {
            self.state.position = c.to_owned();
            self.placed_for = None;
            config::save_state(&self.state);
        }
        let lowered = tinted(ui, p.tint("cyan"), |ui| {
            ui.checkbox(
                &mut self.state.lowered,
                t(
                    "Bajarla para no tapar las pestañas del navegador",
                    "Lower it to clear the browser tabs",
                ),
            )
        });
        if lowered.changed() {
            self.placed_for = None;
            config::save_state(&self.state);
        }
        let toasts = TOASTS.map(|c| (c, toast_label(c)));
        if let Some(c) = choice(
            ui,
            p,
            p.tint("yellow"),
            t("Avisos", "Alerts"),
            &toasts,
            &self.state.toast,
        ) {
            self.state.toast = c.to_owned();
            config::save_state(&self.state);
        }
        if let Some(c) = choice(
            ui,
            p,
            p.tint("green"),
            t("Idioma", "Language"),
            &i18n::choices(),
            &self.state.lang,
        ) {
            i18n::set(i18n::resolve(c));
            self.state.lang = c.to_owned();
            config::save_state(&self.state);
        }
        ui.add_space(6.0);
        ui.label(RichText::new(t("Pestañas", "Tabs")).color(p.fg));
        ui.horizontal_wrapped(|ui| {
            for (k, tab) in shown_tabs(&[]).into_iter().skip(1).enumerate() {
                let mut on = !self.state.hidden.iter().any(|h| h == tab.key());
                let color = p.spectrum(k as f32 / (Tab::ALL.len() - 2) as f32);
                if tinted(ui, color, |ui| ui.checkbox(&mut on, tab.label())).changed() {
                    self.state.hidden.retain(|h| h != tab.key());
                    if !on {
                        self.state.hidden.push(tab.key().to_owned());
                    }
                    config::save_state(&self.state);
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
        // Pinned to the bottom when there is room, else right after the content.
        ui.add_space((ui.available_height() - CREDIT_HEIGHT).max(10.0));
        credit::show(ui, p);
    }
}

/// Debug builds open pinned on the tab named in `ISLAND_TAB` (a `Tab::key`), to look at one without the mouse.
fn debug_tab() -> Option<Tab> {
    let key = std::env::var("ISLAND_TAB").ok().filter(|_| cfg!(debug_assertions))?;
    Tab::ALL.into_iter().find(|t| t.key() == key)
}

/// Pane opacity `secs` after a tab switch (cubic out).
pub fn fade_in(secs: f32) -> f32 {
    egui::emath::easing::cubic_out((secs / TAB_ANIMATION).clamp(0.0, 1.0))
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

fn theme_label(choice: &str) -> &'static str {
    match choice {
        "light" => t("Claro", "Light"),
        "dark" => t("Oscuro", "Dark"),
        _ => t("Sistema", "System"),
    }
}

fn toast_label(choice: &str) -> &'static str {
    match choice {
        "side" => t("Desde un lado", "From the side"),
        "none" => t("Sin animación", "No animation"),
        _ => t("Desde abajo", "From below"),
    }
}

fn position_label(choice: &str) -> &'static str {
    match choice {
        "left" => t("Izquierda", "Left"),
        "right" => t("Derecha", "Right"),
        _ => t("Centro", "Center"),
    }
}

/// Runs `add` with checkmarks and selected options drawn in `color`. No `scope`: it breaks the wrapping of a row.
fn tinted<R>(ui: &mut egui::Ui, color: egui::Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let style = ui.style().clone();
    let v = ui.visuals_mut();
    v.selection.bg_fill = color.linear_multiply(0.22);
    v.selection.stroke = egui::Stroke::new(1.0, color);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.fg_stroke.color = color;
    }
    let out = add(ui);
    ui.set_style(style);
    out
}

/// Label plus one selectable option per choice; returns the clicked one.
fn choice<'a>(
    ui: &mut egui::Ui,
    p: &theme::Palette,
    color: egui::Color32,
    label: &str,
    options: &[(&'a str, &str)],
    current: &str,
) -> Option<&'a str> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(72.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(72.0);
            ui.label(RichText::new(label).color(p.fg));
        });
        for (code, name) in options {
            if tinted(ui, color, |ui| ui.selectable_label(current == *code, *name)).clicked() {
                picked = Some(*code);
            }
        }
    });
    picked
}

fn swatch(ui: &mut egui::Ui, p: &theme::Palette, index: usize, theme: egui::Theme, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::click());
    let painter = ui.painter();
    let radius = if selected || response.hovered() { 9.5 } else { 8.5 };
    if theme::ACCENTS[index].0 == theme::MULTICOLOR {
        let wheel = theme::SPECTRUM.map(|c| theme::accent_color(theme::accent_index(c), theme));
        widgets::color_wheel(painter, rect.center(), radius, &wheel);
    } else {
        painter.circle_filled(rect.center(), radius, theme::accent_color(index, theme));
    }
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
                Action::Toggle => self.visible = !self.visible,
                Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
        let keys = self.hotkeys.as_ref().map(Hotkeys::pressed).unwrap_or_default();
        for key in keys {
            self.hotkey(key);
        }
        if self.color.picked() {
            // Back on the color, open until the pointer comes and goes.
            (self.pinned, self.expanded) = (true, true);
        }
        self.check_cover();
        self.show_window(ctx);
        self.reminders.update(ctx);
        self.notes.update(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.notes.save();
        self.usage.save();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drops(&ctx);
        self.hover(&ctx);
        let t = ctx.animate_bool_with_time_and_easing(
            ui.scope_id().with("expand"),
            self.expanded,
            ANIMATION,
            egui::emath::easing::cubic_out,
        );
        self.place_window(&ctx, t);
        self.clock.update(&ctx, self.expanded);
        self.notifications.update(&ctx);
        if !shown_tabs(&self.state.hidden).contains(&self.tab) {
            self.tab = Tab::Clock;
        }
        self.clipboard
            .set_visible(!self.state.hidden.iter().any(|h| h == Tab::Clipboard.key()));
        let showing = |tab| self.expanded && !self.settings && self.tab == tab;
        self.stats.set_visible(showing(Tab::Stats));
        self.weather.set_visible(showing(Tab::Weather));
        self.search.set_visible(showing(Tab::Search));
        self.controls.set_visible(showing(Tab::Controls));
        self.ai.set_visible(showing(Tab::Ai));
        self.media.set_visible(showing(Tab::Media));
        let p = theme::palette(ctx.theme());
        // Collapsed content fades out over the first half, expanded content fades in over the second.
        let open = t > 0.5;
        let margin = if open {
            egui::Margin::symmetric(14, 12)
        } else {
            egui::Margin::symmetric(12, 0)
        };
        let radius = (16.0 + 6.0 * t).round() as u8;
        egui::Frame::new()
            .fill(p.bg)
            .stroke(egui::Stroke::new(1.0, p.border))
            .corner_radius(radius)
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.multiply_opacity(((t - 0.5).abs() * 2.0).clamp(0.0, 1.0));
                if open {
                    self.expanded_view(ui, &p);
                } else {
                    self.collapsed(ui, &p);
                }
            });
        self.keyboard(&ctx, frame);
        widgets::hand_cursor(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_sizes_span_both_states() {
        assert_eq!(size_at(0.0, EXPANDED), COLLAPSED);
        assert_eq!(size_at(1.0, EXPANDED), EXPANDED);
        assert_eq!(size_at(2.0, EXPANDED), EXPANDED);
        let mid = size_at(0.5, EXPANDED);
        assert!(mid.x > COLLAPSED.x && mid.x < EXPANDED.x && mid.y == mid.y.round());
    }

    #[test]
    fn alerts_push_the_clock_out() {
        let size = vec2(126.0, 32.0);
        assert_eq!(swap_offsets("", 0.0, size), (vec2(0.0, 32.0), Vec2::ZERO));
        assert_eq!(swap_offsets("", 1.0, size), (Vec2::ZERO, vec2(0.0, -32.0)));
        assert_eq!(swap_offsets("side", 0.0, size), (vec2(126.0, 0.0), Vec2::ZERO));
        assert_eq!(swap_offsets("side", 0.5, size), (vec2(63.0, 0.0), vec2(-63.0, 0.0)));
    }

    #[test]
    fn tinted_checkboxes_wrap_inside_the_row() {
        let mut rects = Vec::new();
        let mut out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            rects.clear();
            ui.set_max_width(300.0);
            let left = ui.max_rect().left();
            ui.horizontal_wrapped(|ui| {
                for _ in 0..9 {
                    let r = tinted(ui, egui::Color32::RED, |ui| ui.checkbox(&mut true, "Clipboard"));
                    rects.push(r.rect.translate(vec2(-left, 0.0)));
                }
            });
        });
        out.textures_delta.clear();
        assert!(rects.iter().all(|r| r.left() >= 0.0 && r.right() <= 300.0), "{rects:?}");
        assert!(rects[8].top() - rects[0].top() < 120.0, "{rects:?}");
        assert!(rects[8].top() > rects[0].top());
    }

    #[test]
    fn places_on_monitor() {
        let monitor = vec2(1920.0, 1080.0);
        assert_eq!(place(monitor, COLLAPSED, "", MARGIN), pos2(885.0, MARGIN));
        assert_eq!(place(monitor, COLLAPSED, "left", MARGIN).x, MARGIN * 2.0);
        assert_eq!(
            place(monitor, COLLAPSED, "right", MARGIN).x,
            1920.0 - 150.0 - MARGIN * 2.0
        );
    }

    #[test]
    fn rotated_monitor_recenters_and_fits() {
        let portrait = vec2(1080.0, 1920.0);
        assert_eq!(place(portrait, COLLAPSED, "", MARGIN).x, 465.0);
        assert_eq!(expanded_on(portrait, MARGIN), EXPANDED);
        let narrow = vec2(480.0, 854.0);
        let size = expanded_on(narrow, MARGIN);
        assert_eq!(size, vec2(464.0, 270.0));
        assert_eq!(place(narrow, size, "", MARGIN).x, 8.0);
        let low = vec2(854.0, 300.0);
        for top in [MARGIN, LOWERED] {
            let size = expanded_on(low, top);
            let bottom = place(low, size, "", top).y + size.y;
            assert!(bottom <= low.y, "the open island ends inside the screen");
        }
    }

    #[test]
    fn never_negative() {
        assert_eq!(place(vec2(100.0, 100.0), EXPANDED, "", MARGIN).x, 0.0);
        assert_eq!(place(vec2(100.0, 100.0), EXPANDED, "right", MARGIN).x, 0.0);
    }

    #[test]
    fn hidden_tabs_keep_the_clock() {
        let hidden = ["clock".to_owned(), "media".to_owned()];
        let tabs = shown_tabs(&hidden);
        assert!(tabs.contains(&Tab::Clock));
        assert!(!tabs.contains(&Tab::Media));
        assert_eq!(tabs.len(), shown_tabs(&[]).len() - 1);
    }

    #[test]
    fn pane_fades_in_after_switch() {
        assert_eq!(fade_in(0.0), 0.0);
        assert!(fade_in(TAB_ANIMATION / 2.0) > 0.5);
        assert_eq!(fade_in(TAB_ANIMATION), 1.0);
        assert_eq!(fade_in(10.0), 1.0);
    }

    #[test]
    fn tabs_have_spanish_labels() {
        assert_eq!(Tab::Clipboard.label(), "Portapapeles");
    }
}
