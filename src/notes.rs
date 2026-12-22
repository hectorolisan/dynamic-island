//! Plain text notes, saved on their own to `notes.json`.
use crate::config;
use crate::i18n::t;
use crate::icons::Icon;
use crate::theme::Palette;
use crate::widgets;
use eframe::egui::{self, RichText, Sense, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const FILE: &str = "notes.json";
/// Pause in the typing before a save.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// Time to click the bin again to really delete.
const CONFIRM: Duration = Duration::from_secs(3);
const LIST: f32 = 150.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Note(String);

impl Note {
    /// First line with text.
    fn title(&self) -> &str {
        self.0
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(t("Nota nueva", "New note"))
    }
}

pub struct Notes {
    /// Newest first.
    list: Vec<Note>,
    open: usize,
    edited: Option<Instant>,
    deleting: Option<Instant>,
    /// Another note is open: the field forgets the cursor and the undo history of the last one.
    switched: bool,
    /// A new note wants the keyboard.
    focus: bool,
}

impl Notes {
    pub fn new() -> Self {
        Self {
            list: config::load_json(FILE),
            open: 0,
            edited: None,
            deleting: None,
            switched: false,
            focus: false,
        }
    }

    /// Saves once the typing pauses.
    pub fn update(&mut self, ctx: &egui::Context) {
        let Some(at) = self.edited else { return };
        match SAVE_AFTER.checked_sub(at.elapsed()) {
            Some(wait) if !wait.is_zero() => ctx.request_repaint_after(wait),
            _ => self.save(),
        }
    }

    /// Writes pending changes, leaving empty notes out.
    pub fn save(&mut self) {
        if self.edited.take().is_some() {
            let kept: Vec<_> = self.list.iter().filter(|n| !n.0.trim().is_empty()).collect();
            config::save_json(FILE, &kept);
        }
    }

    /// Opens an empty note, reusing the one already at the top.
    fn add(&mut self) {
        if self.list.first().is_none_or(|n| !n.0.trim().is_empty()) {
            self.list.insert(0, Note::default());
        }
        self.open = 0;
        self.switched = true;
    }

    fn remove_open(&mut self) {
        if self.open < self.list.len() {
            self.list.remove(self.open);
            self.open = self.open.min(self.list.len().saturating_sub(1));
            self.switched = true;
            self.edited = Some(Instant::now());
            self.save();
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let size = ui.available_size();
        let top_down = egui::Layout::top_down(egui::Align::Min);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(LIST, size.y), top_down, |ui| {
                ui.set_width(LIST);
                self.titles(ui, p);
            });
            ui.allocate_ui_with_layout(ui.available_size(), top_down, |ui| self.editor(ui, p));
        });
    }

    fn titles(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if ui
            .add_sized([LIST, 26.0], egui::Button::new(t("+ Nota nueva", "+ New note")))
            .clicked()
        {
            self.add();
            self.focus = true;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical().id_salt("notes").show(ui, |ui| {
            for (i, note) in self.list.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(LIST - 6.0, 24.0), Sense::click());
                if i == self.open || response.hovered() {
                    ui.painter().rect_filled(rect, 8, p.card);
                }
                let color = if i == self.open { p.fg } else { p.muted };
                let title = egui::Label::new(RichText::new(note.title()).color(color))
                    .truncate()
                    .selectable(false);
                let row = egui::UiBuilder::new()
                    .max_rect(rect.shrink2(vec2(8.0, 0.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center));
                ui.scope_builder(row, |ui| ui.add(title));
                if response.clicked() {
                    self.open = i;
                    self.switched = true;
                    self.deleting = None;
                }
            }
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.list.is_empty() {
            self.list.push(Note::default());
        }
        self.open = self.open.min(self.list.len() - 1);
        if std::mem::take(&mut self.switched) {
            egui::text_edit::TextEditState::default().store(ui.ctx(), egui::Id::unique("note"));
        }
        let bin = egui::Rect::from_min_size(ui.max_rect().right_top() - vec2(22.0, -4.0), Vec2::splat(18.0));
        let height = ui.available_height();
        widgets::card(ui, p, 4, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("note", self.open))
                .max_height(height - 10.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let text = egui::TextEdit::multiline(&mut self.list[self.open].0)
                        .id(egui::Id::unique("note"))
                        .hint_text(RichText::new(t("Escribe algo…", "Write something…")).color(p.muted))
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::symmetric(8, 6))
                        .desired_width(ui.available_width() - 24.0)
                        .min_size(vec2(0.0, height - 12.0));
                    let field = ui.add(text);
                    if std::mem::take(&mut self.focus) {
                        field.request_focus();
                    }
                    if field.changed() {
                        self.edited = Some(Instant::now());
                    }
                });
        });
        if self.deleting.is_some_and(|at| at.elapsed() > CONFIRM) {
            self.deleting = None;
        }
        let armed = self.deleting.is_some();
        let hint = if armed {
            t("Pulsa otra vez para borrar", "Click again to delete")
        } else {
            t("Borrar nota", "Delete note")
        };
        let id = ui.scope_id().with("bin");
        if widgets::icon_button(ui, p, bin, id, Icon::Trash, armed)
            .on_hover_text(hint)
            .clicked()
        {
            if armed {
                self.remove_open();
                self.deleting = None;
            } else {
                self.deleting = Some(Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_is_the_first_line_with_text() {
        assert_eq!(Note("\n  Compra \nleche".into()).title(), "Compra");
        assert_eq!(Note("  ".into()).title(), "Nota nueva");
    }

    #[test]
    fn adding_twice_keeps_one_empty_note() {
        let mut notes = Notes {
            list: vec![Note("a".into())],
            open: 0,
            edited: None,
            deleting: None,
            switched: false,
            focus: false,
        };
        notes.add();
        notes.add();
        assert_eq!((notes.list.len(), notes.open), (2, 0));
    }
}
