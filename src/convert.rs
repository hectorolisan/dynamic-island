//! Converts dropped files. The new file goes next to the original and never replaces another one.
//! Pictures need nothing else; sound and video need `ffmpeg`, documents LibreOffice.
use crate::github::find_in;
use crate::i18n::t;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::{system, widgets};
use eframe::egui::{self, RichText, vec2};
use image::codecs::{jpeg::JpegEncoder, webp::WebPEncoder};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const JPEG_QUALITY: u8 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Picture,
    Sound,
    Video,
    Document,
}

impl Kind {
    fn of(path: &Path) -> Option<Self> {
        Some(match extension(path).as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "bmp" => Kind::Picture,
            "mp3" | "m4a" | "wav" | "flac" | "ogg" | "opus" | "aac" | "wma" => Kind::Sound,
            "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" => Kind::Video,
            "doc" | "docx" | "odt" | "rtf" | "txt" | "xls" | "xlsx" | "ods" | "csv" | "ppt" | "pptx" | "odp" => {
                Kind::Document
            }
            _ => return None,
        })
    }

    /// Endings it can become.
    fn targets(self) -> &'static [&'static str] {
        match self {
            Kind::Picture => &["png", "jpg", "webp", "bmp"],
            Kind::Sound => &["mp3", "m4a", "wav", "flac"],
            Kind::Video => &["mp4", "mp3", "m4a"],
            Kind::Document => &["pdf"],
        }
    }

    /// Program it needs, when it is missing.
    fn missing(self) -> Option<&'static str> {
        match self {
            Kind::Picture => None,
            Kind::Sound | Kind::Video => ffmpeg().is_none().then_some("ffmpeg"),
            Kind::Document => office().is_none().then_some("LibreOffice"),
        }
    }
}

/// Lowercase, with `jpeg` as `jpg`.
fn extension(path: &Path) -> String {
    let ext = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    match ext.to_lowercase().as_str() {
        "jpeg" => "jpg".to_owned(),
        ext => ext.to_owned(),
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    find_in(&std::env::var_os("PATH")?, name)
}

fn ffmpeg() -> Option<PathBuf> {
    on_path(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })
}

fn office() -> Option<PathBuf> {
    let known = if cfg!(windows) {
        // The `.com` one waits for the conversion to end.
        r"C:\Program Files\LibreOffice\program\soffice.com"
    } else {
        "/Applications/LibreOffice.app/Contents/MacOS/soffice"
    };
    let known = PathBuf::from(known);
    if known.is_file() {
        return Some(known);
    }
    on_path(if cfg!(windows) { "soffice.com" } else { "soffice" })
}

/// Creates `name.ext` next to the source, or `name (1).ext`... so nothing is overwritten.
fn reserve(source: &Path, ext: &str) -> io::Result<(File, PathBuf)> {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    for n in 0..1000 {
        let name = if n == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let path = source.with_file_name(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn convert(source: &Path, ext: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let kind = Kind::of(source).ok_or("?")?;
    let (file, path) = reserve(source, ext).map_err(|e| e.to_string())?;
    let done = match kind {
        Kind::Picture => picture(source, ext, file),
        Kind::Sound | Kind::Video => media(source, ext, &path, cancel),
        Kind::Document => document(source, file, cancel),
    };
    done.map(|()| path.clone()).inspect_err(|_| {
        // Ours: `reserve` created it.
        let _ = std::fs::remove_file(&path);
    })
}

fn picture(source: &Path, ext: &str, file: File) -> Result<(), String> {
    let read = || -> image::ImageResult<DynamicImage> {
        let mut decoder = ImageReader::open(source)?.with_guessed_format()?.into_decoder()?;
        // Phone photos are stored sideways with a note to turn them.
        let orientation = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Ok(image)
    };
    let image = read().map_err(|e| e.to_string())?;
    let mut out = BufWriter::new(file);
    let eight_bits = |image: DynamicImage| -> DynamicImage {
        if image.has_alpha() {
            image.into_rgba8().into()
        } else {
            image.into_rgb8().into()
        }
    };
    let written = match ext {
        "jpg" => on_white(image).write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)),
        "webp" => eight_bits(image).write_with_encoder(WebPEncoder::new_lossless(&mut out)),
        "bmp" => eight_bits(image).write_to(&mut out, ImageFormat::Bmp),
        _ => image.write_to(&mut out, ImageFormat::Png),
    };
    written.map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

/// JPG has no transparency: without this, clear areas come out black.
fn on_white(image: DynamicImage) -> DynamicImage {
    if !image.has_alpha() {
        return image.into_rgb8().into();
    }
    let rgba = image.into_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|c| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8))
    })
    .into()
}

fn media_args(ext: &str) -> &'static [&'static str] {
    match ext {
        "mp4" => &[
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            // H.264 in 4:2:0 needs even sides.
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ],
        "mp3" => &["-vn", "-q:a", "2"],
        "m4a" => &["-vn", "-c:a", "aac", "-b:a", "192k"],
        _ => &["-vn"],
    }
}

fn media(source: &Path, ext: &str, out: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg().ok_or("ffmpeg")?);
    // `file` only: a crafted playlist can't make it fetch URLs. `-y` replaces the empty file we reserved.
    cmd.args(["-nostdin", "-v", "error", "-y", "-protocol_whitelist", "file", "-i"])
        .arg(source)
        .args(media_args(ext))
        .arg(out);
    run(cmd, cancel)
}

fn document(source: &Path, mut out: File, cancel: &AtomicBool) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("dynamic-island-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let made = (|| {
        // Its own profile, or a LibreOffice already open would take the job and return at once.
        let profile = dir.join("profile").to_string_lossy().replace('\\', "/");
        let mut cmd = Command::new(office().ok_or("LibreOffice")?);
        cmd.arg(format!(
            "-env:UserInstallation=file:///{}",
            profile.trim_start_matches('/').replace(' ', "%20")
        ))
        .args(["--headless", "--convert-to", "pdf", "--outdir"])
        .arg(&dir)
        .arg(source);
        run(cmd, cancel)?;
        let name = Path::new(source.file_name().unwrap_or_default()).with_extension("pdf");
        let mut pdf = File::open(dir.join(name)).map_err(|e| e.to_string())?;
        io::copy(&mut pdf, &mut out).map_err(|e| e.to_string())?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(dir);
    made
}

fn run(mut cmd: Command, cancel: &AtomicBool) -> Result<(), String> {
    system::hide_console(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(t("cancelado", "cancelled").to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(t("no se pudo leer el archivo", "the file could not be read").to_owned()),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[derive(Default)]
struct Progress {
    done: Vec<Result<PathBuf, String>>,
}

struct Job {
    total: usize,
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Convert {
    /// All of the same kind.
    files: Vec<PathBuf>,
    /// Program to install first; looked up once per drop, not per frame.
    missing: Option<&'static str>,
    job: Option<Job>,
}

impl Convert {
    fn busy(&self) -> bool {
        let done = |j: &Job| j.progress.lock().unwrap_or_else(PoisonError::into_inner).done.len();
        self.job.as_ref().is_some_and(|j| done(j) < j.total)
    }

    /// Takes the dropped files of the first kind it knows.
    pub fn drop_files(&mut self, files: Vec<PathBuf>) {
        if self.busy() {
            return;
        }
        let kind = files.iter().find_map(|f| Kind::of(f));
        self.job = None;
        self.missing = kind.and_then(Kind::missing);
        self.files = files;
        if kind.is_some() {
            self.files.retain(|f| Kind::of(f) == kind);
        }
    }

    fn start(&mut self, ctx: &egui::Context, ext: &'static str) {
        let files: Vec<_> = self.files.iter().filter(|f| extension(f) != ext).cloned().collect();
        let job = Job {
            total: files.len(),
            progress: Arc::default(),
            cancel: Arc::default(),
        };
        let (progress, cancel, ctx) = (job.progress.clone(), job.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            for file in files {
                let made = convert(&file, ext, &cancel);
                progress.lock().unwrap_or_else(PoisonError::into_inner).done.push(made);
                ctx.request_repaint();
            }
        });
        self.job = Some(job);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, hovering: bool) {
        let Some(first) = self.files.first().filter(|_| !hovering) else {
            drop_zone(ui, p, hovering);
            return;
        };
        let name = first.file_name().unwrap_or_default().to_string_lossy();
        let name = match self.files.len() {
            1 => name.into_owned(),
            n => format!("{name} {} {}", t("y otros", "and"), more(n - 1)),
        };
        let kind = Kind::of(first);
        let busy = self.busy();
        let mut close = false;
        widgets::card(ui, p, 8, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                    let hint = if busy {
                        t("Cancelar", "Cancel")
                    } else {
                        t("Quitar", "Remove")
                    };
                    let id = ui.scope_id().with("close");
                    close = widgets::icon_button(ui, p, rect, id, Icon::Close, false)
                        .on_hover_text(hint)
                        .clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(name).color(p.fg)).truncate());
                    });
                });
            });
        });
        ui.add_space(4.0);
        let mut chosen = None;
        match kind.map(|k| (k, self.missing)) {
            None => {
                let text = t(
                    "No sé convertir este tipo de archivo",
                    "This kind of file can't be converted",
                );
                ui.label(RichText::new(text).color(p.muted));
            }
            Some((_, Some(program))) => {
                let text = format!(
                    "{} {program}",
                    t("Para este archivo hace falta instalar", "This file needs")
                );
                ui.label(RichText::new(text).color(p.muted));
            }
            Some((kind, None)) if !busy => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Convertir a", "Convert to")).color(p.muted));
                    for ext in kind.targets() {
                        if self.files.iter().any(|f| extension(f) != *ext) && ui.button(ext.to_uppercase()).clicked() {
                            chosen = Some(*ext);
                        }
                    }
                });
            }
            Some(_) => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(p.tint("cyan")));
                    ui.label(RichText::new(t("Convirtiendo…", "Converting…")).color(p.muted));
                });
            }
        }
        if let Some(job) = &self.job {
            results(ui, p, job);
        }
        if let Some(ext) = chosen {
            self.start(ui.ctx(), ext);
        }
        if close {
            match &self.job {
                Some(job) if busy => job.cancel.store(true, Ordering::Relaxed),
                _ => *self = Self::default(),
            }
        }
    }
}

fn more(n: usize) -> String {
    format!("{n} {}", t("más", "more"))
}

fn results(ui: &mut egui::Ui, p: &Palette, job: &Job) {
    let progress = job.progress.lock().unwrap_or_else(PoisonError::into_inner);
    ui.add_space(4.0);
    for made in &progress.done {
        let (text, color) = match made {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                (
                    format!(
                        "{} {name}",
                        t("Guardado junto al original:", "Saved next to the original:")
                    ),
                    p.tint("green"),
                )
            }
            Err(e) => (format!("{} {e}", t("Error:", "Error:")), p.tint("rose")),
        };
        let text = RichText::new(text).font(theme::mono(10.0)).color(color);
        ui.add(egui::Label::new(text).truncate());
    }
}

fn drop_zone(ui: &mut egui::Ui, p: &Palette, hovering: bool) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size() - vec2(0.0, 4.0), egui::Sense::hover());
    let color = if hovering { p.tint("cyan") } else { p.border };
    let r = rect.shrink(1.0);
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    let stroke = egui::Stroke::new(1.0, color);
    ui.painter()
        .extend(egui::Shape::dashed_line(&corners, stroke, 6.0, 4.0));
    let center = rect.center();
    let at = |y: f32| center + vec2(0.0, y);
    let paint = ui.painter();
    let icon = if hovering { p.fg } else { p.muted };
    Icon::Convert.paint(paint, at(-26.0), 26.0, icon);
    let text = |y, s: &str, size, color| {
        paint.text(
            at(y),
            egui::Align2::CENTER_CENTER,
            s,
            egui::FontId::proportional(size),
            color,
        );
    };
    text(6.0, t("Suelta un archivo aquí", "Drop a file here"), 14.0, p.fg);
    let kinds = t(
        "Imágenes, audio, vídeo y documentos",
        "Pictures, sound, video and documents",
    );
    text(26.0, kinds, 11.0, p.muted);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("di-convert-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn converts_pictures_without_touching_others() {
        let dir = Dir::new("pictures");
        let source = dir.0.join("a.png");
        let clear = image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 0, 0, 0]));
        clear.save(&source).unwrap();
        std::fs::write(dir.0.join("a.jpg"), "mine").unwrap();
        for (ext, name) in [
            ("jpg", "a (1).jpg"),
            ("webp", "a.webp"),
            ("bmp", "a.bmp"),
            ("png", "a (1).png"),
        ] {
            let made = convert(&source, ext, &AtomicBool::new(false)).unwrap();
            assert_eq!(made, dir.0.join(name));
            let image = image::open(&made).unwrap();
            assert_eq!((image.width(), image.height()), (3, 2), "{ext}");
        }
        assert_eq!(std::fs::read(dir.0.join("a.jpg")).unwrap(), b"mine");
        let jpg = image::open(dir.0.join("a (1).jpg")).unwrap().into_rgb8();
        assert!(jpg.get_pixel(0, 0).0.iter().all(|c| *c > 250), "clear turns white");
    }

    #[test]
    fn a_failed_conversion_leaves_nothing() {
        let dir = Dir::new("broken");
        let source = dir.0.join("a.png");
        std::fs::write(&source, "not a picture").unwrap();
        assert!(convert(&source, "jpg", &AtomicBool::new(false)).is_err());
        assert!(!dir.0.join("a.jpg").exists());
        assert!(source.exists());
    }

    #[test]
    fn keeps_one_kind_of_file() {
        let mut c = Convert::default();
        c.drop_files(["x.zip", "a.PNG", "b.mp3", "c.jpeg"].map(PathBuf::from).to_vec());
        assert_eq!(c.files, ["a.PNG", "c.jpeg"].map(PathBuf::from));
        assert_eq!(extension(&c.files[1]), "jpg");
        c.drop_files(vec!["x.zip".into()]);
        assert_eq!(c.files.len(), 1, "unknown files are shown as such");
    }
}
