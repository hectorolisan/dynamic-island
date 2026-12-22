//! Finds installed apps and the user's files by name and opens them.
use crate::i18n::{fold, t};
use crate::icons::Icon;
use crate::poll::{self, Shared};
use crate::theme::Palette;
use crate::widgets;
use eframe::egui::{self, Align2, FontId, Key, RichText, Sense, pos2, vec2};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(10 * 60);
/// Files listed at most, and how deep under Desktop, Documents, Downloads...
const FILES: usize = 60_000;
const DEPTH: usize = 7;
const SHOWN: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    App,
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    name: String,
    /// `fold`ed name, compared with what is typed.
    key: String,
    kind: Kind,
    /// Path, or the id the OS launches the app by.
    target: OsString,
}

impl Item {
    fn new(name: String, kind: Kind, target: OsString) -> Self {
        Self {
            key: fold(&name),
            name,
            kind,
            target,
        }
    }

    /// Folder it is in, for files.
    fn place(&self) -> String {
        if self.kind == Kind::App {
            return String::new();
        }
        let parent = Path::new(&self.target).parent().and_then(Path::file_name);
        parent.unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// How well a name fits, `None` when a typed word is missing. The start of the name beats the start of a word.
fn score(key: &str, words: &[String]) -> Option<u32> {
    words
        .iter()
        .map(|w| {
            let at = key.find(w.as_str())?;
            let word_start = |at: usize| !key[..at].ends_with(char::is_alphanumeric);
            Some(match at {
                0 => 3,
                _ if key.match_indices(w.as_str()).any(|(at, _)| word_start(at)) => 2,
                _ => 1,
            })
        })
        .sum()
}

/// Best first: score, then apps before folders before files, then the shorter name.
fn find(items: &[Item], query: &str) -> Vec<Item> {
    let words: Vec<String> = query.split_whitespace().map(fold).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<_> = items
        .iter()
        .filter_map(|i| Some((std::cmp::Reverse(score(&i.key, &words)?), i.kind as u8, i.name.len(), i)))
        .collect();
    hits.sort_by_key(|(score, kind, len, _)| (*score, *kind, *len));
    hits.into_iter().take(SHOWN).map(|(.., i)| i.clone()).collect()
}

fn skipped(name: &str) -> bool {
    name.starts_with(['.', '$', '~']) || matches!(name, "node_modules" | "target" | "desktop.ini" | "Thumbs.db")
}

/// Everything under `dir`, nearest first, without following links.
fn walk(roots: Vec<PathBuf>, limit: usize) -> Vec<Item> {
    let mut found = Vec::new();
    let mut level = roots;
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for entry in level
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if skipped(&name) {
                continue;
            }
            if found.len() == limit {
                return found;
            }
            let path = entry.path();
            let kind = if kind.is_dir() { Kind::Folder } else { Kind::File };
            found.push(Item::new(name, kind, path.clone().into_os_string()));
            // A macOS bundle is one thing, not a folder to look into.
            if kind == Kind::Folder && path.extension().is_none_or(|e| e != "app") {
                next.push(path);
            }
        }
        level = next;
    }
    found
}

fn user_folders() -> Vec<PathBuf> {
    let Some(dirs) = directories::UserDirs::new() else {
        return Vec::new();
    };
    [
        dirs.desktop_dir(),
        dirs.document_dir(),
        dirs.download_dir(),
        dirs.picture_dir(),
        dirs.video_dir(),
        dirs.audio_dir(),
    ]
    .into_iter()
    .flatten()
    .map(Path::to_path_buf)
    .collect()
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{Item, Kind};
    use std::ffi::OsStr;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, IBindCtx};
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
        SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    fn text(item: &IShellItem, form: SIGDN) -> Option<String> {
        // SAFETY: the shell allocates the string; it is copied and then freed once.
        unsafe {
            let raw = item.GetDisplayName(form).ok()?;
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const _));
            text
        }
    }

    /// The Start menu's own list: desktop and Store apps alike.
    pub fn apps() -> Vec<Item> {
        let mut apps = Vec::new();
        // SAFETY: plain COM calls on this thread; every interface is released on drop.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let folder = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None);
            let Ok(list) =
                folder.and_then(|f| f.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems))
            else {
                return apps;
            };
            let mut next = [None];
            while list.Next(&mut next, None).is_ok() {
                let Some(item) = next[0].take() else { break };
                if let (Some(name), Some(id)) = (
                    text(&item, SIGDN_NORMALDISPLAY),
                    text(&item, SIGDN_PARENTRELATIVEPARSING),
                ) {
                    apps.push(Item::new(name, Kind::App, id.into()));
                }
            }
        }
        apps
    }

    pub fn open(kind: Kind, target: &OsStr) {
        let file = if kind == Kind::App {
            let mut path = std::ffi::OsString::from(r"shell:AppsFolder\");
            path.push(target);
            HSTRING::from(path.as_os_str())
        } else {
            HSTRING::from(target)
        };
        // SAFETY: the strings outlive the call.
        unsafe {
            ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{Item, Kind};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    pub fn apps() -> Vec<Item> {
        let mut dirs: Vec<PathBuf> = [
            "/Applications",
            "/Applications/Utilities",
            "/System/Applications",
            "/System/Applications/Utilities",
        ]
        .map(PathBuf::from)
        .into();
        dirs.extend(directories::UserDirs::new().map(|d| d.home_dir().join("Applications")));
        let entries = dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .flatten();
        entries
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .map(|p| {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                Item::new(name, Kind::App, p.into_os_string())
            })
            .collect()
    }

    pub fn open(_kind: Kind, target: &OsStr) {
        let _ = std::process::Command::new("open").arg(target).status();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Item, Kind, desktop_name};
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::process::Command;

    pub fn apps() -> Vec<Item> {
        let shared = std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut dirs: Vec<PathBuf> = std::env::split_paths(&shared).collect();
        dirs.extend(directories::BaseDirs::new().map(|d| d.data_dir().to_path_buf()));
        let entries = dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d.join("applications")).ok())
            .flatten()
            .flatten();
        entries
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "desktop"))
            .filter_map(|p| {
                let name = desktop_name(&std::fs::read_to_string(&p).ok()?)?;
                Some(Item::new(name, Kind::App, p.file_name()?.to_owned()))
            })
            .collect()
    }

    pub fn open(kind: Kind, target: &OsStr) {
        let program = if kind == Kind::App { "gtk-launch" } else { "xdg-open" };
        let _ = Command::new(program).arg(target).status();
    }
}

/// Name in a `.desktop` file, unless it asks not to be listed.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_name(text: &str) -> Option<String> {
    let entry = text
        .split("\n[")
        .find(|s| s.trim_start_matches('[').starts_with("Desktop Entry]"))?;
    let value = |key: &str| entry.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    let hidden = ["NoDisplay", "Hidden"].iter().any(|k| value(k) == Some("true"));
    value("Name").filter(|_| !hidden).map(str::to_owned)
}

fn sampler() -> impl FnMut() -> Arc<Vec<Item>> {
    || {
        let mut items = platform::apps();
        items.extend(walk(user_folders(), FILES));
        Arc::new(items)
    }
}

pub struct Search {
    items: Shared<Arc<Vec<Item>>>,
    query: String,
    /// Results for this query and list, so a frame without changes does not search again.
    done: (String, Arc<Vec<Item>>),
    results: Vec<Item>,
    selected: usize,
    /// The field takes the keyboard when the tab opens.
    focus: bool,
    visible: bool,
}

impl Search {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            items: poll::spawn(ctx, REFRESH, false, sampler),
            query: String::new(),
            done: Default::default(),
            results: Vec::new(),
            selected: 0,
            focus: false,
            visible: false,
        }
    }

    /// Lists again every time its tab opens.
    pub fn set_visible(&mut self, on: bool) {
        self.focus |= on && !self.visible;
        self.visible = on;
        self.items.set_active(on);
    }

    fn open(&mut self, i: usize) {
        if let Some(item) = self.results.get(i).cloned() {
            // The shell can take a while: off the UI thread.
            std::thread::spawn(move || platform::open(item.kind, &item.target));
            self.query.clear();
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let hint = t("Buscar apps y archivos", "Search apps and files");
        // Before the field, which would use them to move its cursor.
        let (up, down) = ui.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            (i.consume_key(none, Key::ArrowUp), i.consume_key(none, Key::ArrowDown))
        });
        let field = widgets::field(ui, p, &mut self.query, hint, ui.available_width());
        if std::mem::take(&mut self.focus) {
            field.request_focus();
        }
        let items = self.items.get();
        if self.done.0 != self.query || !Arc::ptr_eq(&self.done.1, &items) {
            self.results = find(&items, &self.query);
            self.selected = 0;
            self.done = (self.query.clone(), items.clone());
        }
        let last = self.results.len().saturating_sub(1);
        self.selected = (self.selected + usize::from(down))
            .saturating_sub(usize::from(up))
            .min(last);
        let mut chosen = None;
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            chosen = Some(self.selected);
        }
        if self.results.is_empty() {
            let text = match (self.query.trim().is_empty(), items.is_empty()) {
                (true, _) => t("Intro abre el primero", "Enter opens the first one"),
                (_, true) => t("Buscando…", "Searching…"),
                _ => t("Sin resultados", "No results"),
            };
            ui.label(RichText::new(text).small().color(p.muted));
            return;
        }
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical().id_salt("results").show(ui, |ui| {
            for (i, item) in self.results.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
                let on = i == self.selected;
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, 8, if on { p.border } else { p.card });
                }
                if on && (up || down) {
                    response.scroll_to_me(None);
                }
                let icon = match item.kind {
                    Kind::App => Icon::App,
                    Kind::Folder => Icon::Folder,
                    Kind::File => Icon::Page,
                };
                let y = rect.center().y;
                icon.paint(ui.painter(), pos2(rect.left() + 15.0, y), 14.0, p.tint("cyan"));
                let small = FontId::proportional(11.0);
                let right = pos2(rect.right() - 8.0, y);
                let place = ui
                    .painter()
                    .text(right, Align2::RIGHT_CENTER, item.place(), small, p.muted);
                let clip = rect.with_max_x(place.left() - 10.0);
                let at = pos2(rect.left() + 29.0, y);
                let font = FontId::proportional(13.0);
                ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
                    at,
                    Align2::LEFT_CENTER,
                    &item.name,
                    font,
                    p.fg,
                );
                if response.clicked() {
                    chosen = Some(i);
                }
            }
        });
        if let Some(i) = chosen {
            self.open(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, kind: Kind) -> Item {
        Item::new(name.into(), kind, name.into())
    }

    #[test]
    fn ranks_starts_then_apps_then_short_names() {
        let items = [
            item("mi código.txt", Kind::File),
            item("Visual Studio Code", Kind::App),
            item("codigo", Kind::Folder),
            item("Códec largo", Kind::App),
            item("barcode.png", Kind::File),
        ];
        let names = |q| find(&items, q).into_iter().map(|i| i.name).collect::<Vec<_>>();
        assert_eq!(
            names("cod"),
            [
                "Códec largo",
                "codigo",
                "Visual Studio Code",
                "mi código.txt",
                "barcode.png"
            ]
        );
        assert_eq!(names("code visual"), ["Visual Studio Code"]);
        assert!(names("  ").is_empty() && names("zzz").is_empty());
    }

    #[test]
    fn walks_without_hidden_things() {
        let dir = std::env::temp_dir().join(format!("di-search-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/node_modules")).unwrap();
        for f in ["a/uno.txt", "a/node_modules/no.js", ".oculto", "dos.txt"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let mut names: Vec<_> = walk(vec![dir.clone()], 100).into_iter().map(|i| i.name).collect();
        names.sort();
        assert_eq!(names, ["a", "dos.txt", "uno.txt"]);
        assert_eq!(walk(vec![dir.clone()], 2).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_desktop_entries() {
        let entry = "[Desktop Entry]\nName=Files\nName[es]=Archivos\n[Desktop Action new]\nName=New window\n";
        assert_eq!(desktop_name(entry).as_deref(), Some("Files"));
        assert_eq!(desktop_name("[Desktop Entry]\nName=X\nNoDisplay=true\n"), None);
    }
}
