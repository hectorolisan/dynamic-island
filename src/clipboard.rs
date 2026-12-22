use crate::config;
use crate::i18n::t;
use crate::icons::Icon;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, RichText};
use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const LIMIT: usize = 30;
/// Room for the pin button on the right of a card.
const PIN: f32 = 24.0;
/// Pinned texts, kept between runs.
const PINS: &str = "pins.json";
const CODE_HINTS: [&str; 22] = [
    "fn ",
    "let ",
    "const ",
    "def ",
    "class ",
    "import ",
    "from ",
    "use ",
    "function ",
    "return ",
    "pub ",
    "impl ",
    "#include",
    "SELECT ",
    "<div",
    "</",
    "=>",
    "->",
    "::",
    "console.",
    "print(",
    "$ ",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Code,
    Image,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => t("Texto", "Text"),
            Kind::Code => t("Código", "Code"),
            Kind::Image => t("Imagen", "Image"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Text,
    Code,
    Images,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Text, Filter::Code, Filter::Images];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => t("Todo", "All"),
            Filter::Text => t("Texto", "Text"),
            Filter::Code => t("Código", "Code"),
            Filter::Images => t("Imágenes", "Images"),
        }
    }

    pub fn matches(self, kind: Kind) -> bool {
        matches!(
            (self, kind),
            (Filter::All, _) | (Filter::Text, Kind::Text) | (Filter::Code, Kind::Code) | (Filter::Images, Kind::Image)
        )
    }
}

#[derive(Debug, PartialEq)]
pub enum Content {
    Text(String),
    Image { width: usize, height: usize, rgba: Vec<u8> },
}

#[derive(Debug)]
pub struct Entry {
    pub id: u64,
    pub kind: Kind,
    pub content: Content,
    hash: u64,
    /// Set by the UI, read by the sampler: pinned entries go first and survive "Clear" and the cap.
    pinned: AtomicBool,
}

/// Ids are never reused and the content behind one never changes.
impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Entry {
    pub fn pinned(&self) -> bool {
        self.pinned.load(Ordering::Relaxed)
    }

    /// `query` must be lowercase. Images only match an empty one.
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || matches!(&self.content, Content::Text(t) if t.to_lowercase().contains(query))
    }
}

/// Heuristic: enough code-like signals (symbols, keywords, indentation, line endings).
pub fn looks_like_code(s: &str) -> bool {
    let t = s.trim();
    if t.starts_with("```") {
        return true;
    }
    let chars = t.chars().count().max(1);
    let symbols = t.chars().filter(|c| "{}[]();=<>".contains(*c)).count();
    let lines: Vec<&str> = t.lines().collect();
    let keyword = lines.iter().any(|l| {
        CODE_HINTS
            .iter()
            .any(|k| l.trim_start().starts_with(k) || l.contains(k))
    });
    let indented = lines.len() > 1 && lines.iter().skip(1).any(|l| l.starts_with("  ") || l.starts_with('\t'));
    let endings = lines.iter().filter(|l| l.trim_end().ends_with([';', '{', '}'])).count();
    let score = usize::from(symbols * 100 / chars >= 6)
        + usize::from(keyword)
        + usize::from(indented)
        + usize::from(endings * 2 >= lines.len().max(2));
    score >= 2
}

fn hash_of(content: &Content) -> u64 {
    let mut h = DefaultHasher::new();
    match content {
        Content::Text(t) => t.hash(&mut h),
        Content::Image { rgba, .. } => rgba.hash(&mut h),
    }
    h.finish()
}

/// Newest first, no duplicates, capped at `LIMIT` plus the pinned ones.
#[derive(Default)]
pub struct History {
    entries: VecDeque<Arc<Entry>>,
    next_id: u64,
    last: Option<u64>,
}

impl History {
    /// Returns false when `content` is what the clipboard held last time.
    pub fn push(&mut self, content: Content) -> bool {
        let hash = hash_of(&content);
        if self.last.replace(hash) == Some(hash) {
            return false;
        }
        let pinned = self.entries.iter().any(|e| e.hash == hash && e.pinned());
        self.entries.retain(|e| e.hash != hash);
        let kind = match &content {
            Content::Text(t) if looks_like_code(t) => Kind::Code,
            Content::Text(_) => Kind::Text,
            Content::Image { .. } => Kind::Image,
        };
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push_front(Arc::new(Entry {
            id,
            kind,
            content,
            hash,
            pinned: AtomicBool::new(pinned),
        }));
        let mut loose = 0;
        self.entries.retain(|e| {
            loose += usize::from(!e.pinned());
            e.pinned() || loose <= LIMIT
        });
        true
    }

    /// Puts back the texts pinned in an earlier run.
    pub fn restore(&mut self, pins: Vec<String>) {
        for text in pins.into_iter().rev() {
            self.push(Content::Text(text));
            self.entries[0].pinned.store(true, Ordering::Relaxed);
        }
        self.last = None;
    }

    pub fn pins(&self) -> Vec<String> {
        let text = |e: &Arc<Entry>| match &e.content {
            Content::Text(t) => Some(t.clone()),
            Content::Image { .. } => None,
        };
        self.entries.iter().filter(|e| e.pinned()).filter_map(text).collect()
    }

    /// Keeps `last`, so the content still on the clipboard does not come right back.
    pub fn clear(&mut self) {
        self.entries.retain(|e| e.pinned());
    }

    pub fn list(&self) -> Vec<Arc<Entry>> {
        let mut list: Vec<_> = self.entries.iter().cloned().collect();
        list.sort_by_key(|e| !e.pinned());
        list
    }
}

/// Password managers tag secrets so clipboard tools skip them.
#[cfg(target_os = "windows")]
fn concealed() -> bool {
    use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
    use windows::core::w;
    [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("Clipboard Viewer Ignore"),
    ]
    .into_iter()
    // SAFETY: plain Win32 calls with static wide strings.
    .any(|name| unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(name)).is_ok() })
}

#[cfg(target_os = "macos")]
fn concealed() -> bool {
    let types = objc2_app_kit::NSPasteboard::generalPasteboard().types();
    types.is_some_and(|types| {
        types.iter().any(|t| {
            let t = t.to_string();
            t == "org.nspasteboard.ConcealedType" || t == "org.nspasteboard.TransientType"
        })
    })
}

/// arboard exposes no MIME types on Linux, so hints like `x-kde-passwordManagerHint` can't be read.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn concealed() -> bool {
    false
}

/// Changes with every copy, so an unchanged clipboard is not read again. `None` when the system does not say.
#[cfg(target_os = "windows")]
fn revision() -> Option<i64> {
    // SAFETY: no arguments.
    let n = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    (n != 0).then_some(i64::from(n))
}

#[cfg(target_os = "macos")]
fn revision() -> Option<i64> {
    Some(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as i64)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn revision() -> Option<i64> {
    None
}

fn sampler(clear: Arc<AtomicBool>) -> impl FnMut() -> Vec<Arc<Entry>> {
    let mut board = arboard::Clipboard::new().ok();
    let mut history = History::default();
    let mut saved: Vec<String> = config::load_json(PINS);
    history.restore(saved.clone());
    let mut seen = None;
    move || {
        if clear.swap(false, Ordering::Relaxed) {
            history.clear();
        }
        let now = revision();
        if (now.is_none() || now != seen)
            && let Some(board) = board.as_mut().filter(|_| !concealed())
        {
            seen = now;
            match board.get_text() {
                Ok(text) if text.trim().is_empty() => {}
                Ok(text) => _ = history.push(Content::Text(text)),
                Err(arboard::Error::ClipboardOccupied) => seen = None,
                Err(_) => match board.get_image() {
                    Ok(img) => {
                        _ = history.push(Content::Image {
                            width: img.width,
                            height: img.height,
                            rgba: img.bytes.into_owned(),
                        })
                    }
                    Err(arboard::Error::ClipboardOccupied) => seen = None,
                    Err(_) => {}
                },
            }
        }
        let pins = history.pins();
        if pins != saved {
            config::save_json(PINS, &pins);
            saved = pins;
        }
        history.list()
    }
}

pub struct Clipboard {
    data: Shared<Vec<Arc<Entry>>>,
    clear: Arc<AtomicBool>,
    filter: Filter,
    query: String,
    textures: HashMap<u64, egui::TextureHandle>,
    writer: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn new(ctx: &egui::Context) -> Self {
        let clear = Arc::new(AtomicBool::new(false));
        let flag = clear.clone();
        Self {
            data: poll::spawn(ctx, Duration::from_secs(1), true, move || sampler(flag)),
            clear,
            filter: Filter::All,
            query: String::new(),
            textures: HashMap::new(),
            writer: None,
        }
    }

    /// Stops reading the clipboard while the tab is turned off in settings.
    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    fn copy(&mut self, entry: &Entry) {
        if self.writer.is_none() {
            self.writer = arboard::Clipboard::new().ok();
        }
        let Some(w) = self.writer.as_mut() else { return };
        // Errors only mean the OS clipboard was busy; the user can click again.
        let _ = match &entry.content {
            Content::Text(t) => w.set_text(t.as_str()),
            Content::Image { width, height, rgba } => w.set_image(arboard::ImageData {
                width: *width,
                height: *height,
                bytes: rgba.as_slice().into(),
            }),
        };
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let entries = self.data.get();
        self.textures.retain(|id, _| entries.iter().any(|e| e.id == *id));
        ui.horizontal(|ui| {
            for f in Filter::ALL {
                if ui.selectable_label(self.filter == f, f.label()).clicked() {
                    self.filter = f;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !entries.is_empty() && ui.button(t("Vaciar", "Clear")).clicked() {
                    self.clear.store(true, Ordering::Relaxed);
                    self.data.wake();
                }
                widgets::field(ui, p, &mut self.query, t("Buscar", "Search"), 130.0);
            });
        });
        let query = self.query.trim().to_lowercase();
        let shown: Vec<_> = entries
            .iter()
            .filter(|e| self.filter.matches(e.kind) && e.matches(&query))
            .collect();
        if shown.is_empty() {
            let text = if entries.is_empty() {
                t("Nada copiado todavía", "Nothing copied yet")
            } else {
                t("Sin resultados", "No results")
            };
            ui.label(RichText::new(text).color(p.muted));
        }
        for entry in shown {
            let card = widgets::card(ui, p, 10, |ui| {
                let width = ui.available_width();
                ui.set_width(width);
                let right_top = ui.max_rect().right_top();
                ui.horizontal(|ui| {
                    ui.set_max_width(width - widgets::CHIP.x - PIN - 8.0);
                    self.preview(ui, p, entry);
                });
                widgets::chip(ui.painter(), p, right_top - egui::vec2(PIN, 0.0), entry.kind.label());
                egui::Rect::from_min_size(right_top - egui::vec2(18.0, 0.0), egui::Vec2::splat(18.0))
            });
            let copy = card
                .response
                .interact(egui::Sense::click())
                .on_hover_text(t("Clic para copiar", "Click to copy"));
            // After the card, so the pin gets its own clicks.
            let id = ui.scope_id().with(("pin", entry.id));
            let pin =
                widgets::icon_button(ui, p, card.inner, id, Icon::Pin, entry.pinned()).on_hover_text(t("Fijar", "Pin"));
            if pin.clicked() {
                entry.pinned.store(!entry.pinned(), Ordering::Relaxed);
                self.data.wake();
            } else if copy.clicked() {
                self.copy(entry);
            }
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui, p: &Palette, entry: &Entry) {
        match &entry.content {
            Content::Text(t) => {
                let preview: String = t.lines().take(3).collect::<Vec<_>>().join("\n");
                let text = RichText::new(preview).color(p.fg);
                let text = if entry.kind == Kind::Code {
                    text.font(theme::mono(11.0))
                } else {
                    text
                };
                ui.add(egui::Label::new(text).truncate());
            }
            Content::Image { width, height, rgba } => {
                let tex = self.textures.entry(entry.id).or_insert_with(|| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([*width, *height], rgba);
                    ui.ctx()
                        .load_texture(format!("clip-{}", entry.id), img, Default::default())
                });
                let scale = (64.0 / *height as f32).min(1.0);
                ui.horizontal(|ui| {
                    ui.image((tex.id(), egui::vec2(*width as f32, *height as f32) * scale));
                    ui.label(
                        RichText::new(format!("{width}×{height}"))
                            .font(theme::mono(10.0))
                            .color(p.muted),
                    );
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_code() {
        assert!(looks_like_code("fn main() {\n    println!(\"hola\");\n}"));
        assert!(looks_like_code("const x = { a: 1 };"));
        assert!(looks_like_code("```\nls -la\n```"));
    }

    #[test]
    fn plain_text_is_not_code() {
        assert!(!looks_like_code("Nos vemos mañana a las 10 en la oficina."));
        assert!(!looks_like_code("https://hectorolisan.dev/"));
    }

    #[test]
    fn history_dedupes_and_orders() {
        let mut h = History::default();
        assert!(h.push(Content::Text("a".into())));
        assert!(!h.push(Content::Text("a".into())));
        h.push(Content::Text("b".into()));
        h.push(Content::Text("a".into()));
        let texts: Vec<_> = h
            .list()
            .iter()
            .map(|e| match &e.content {
                Content::Text(t) => t.clone(),
                Content::Image { .. } => String::new(),
            })
            .collect();
        assert_eq!(texts, ["a", "b"]);
    }

    #[test]
    fn cleared_history_ignores_current_clipboard() {
        let mut h = History::default();
        h.push(Content::Text("secreto".into()));
        h.clear();
        assert!(!h.push(Content::Text("secreto".into())));
        assert!(h.list().is_empty());
        assert!(h.push(Content::Text("nuevo".into())));
        assert!(h.push(Content::Text("secreto".into())));
    }

    #[test]
    fn history_is_capped() {
        let mut h = History::default();
        for i in 0..LIMIT + 5 {
            h.push(Content::Text(i.to_string()));
        }
        assert_eq!(h.list().len(), LIMIT);
    }

    #[test]
    fn pins_go_first_and_survive_clear_and_cap() {
        let mut h = History::default();
        h.restore(vec!["fijo".into()]);
        for i in 0..LIMIT + 5 {
            h.push(Content::Text(i.to_string()));
        }
        assert_eq!(h.list().len(), LIMIT + 1);
        assert!(h.list()[0].pinned());
        h.push(Content::Text("fijo".into()));
        assert_eq!(h.pins(), ["fijo"]);
        h.clear();
        assert_eq!(h.list().len(), 1);
    }

    #[test]
    fn search_ignores_case_and_images() {
        let mut h = History::default();
        h.push(Content::Text("Hola Mundo".into()));
        h.push(Content::Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        });
        let found = |q: &str| h.list().iter().filter(|e| e.matches(q)).count();
        assert_eq!((found(""), found("mundo"), found("nada")), (2, 1, 0));
    }

    #[test]
    fn kinds_have_labels() {
        assert_eq!(Kind::Code.label(), "Código");
        assert_eq!(Kind::Image.label(), "Imagen");
    }

    #[test]
    fn filters_match_kinds() {
        assert!(Filter::All.matches(Kind::Image));
        assert!(Filter::Code.matches(Kind::Code));
        assert!(!Filter::Text.matches(Kind::Code));
        let img = Content::Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        let mut h = History::default();
        h.push(img);
        assert_eq!(h.list()[0].kind, Kind::Image);
    }
}
