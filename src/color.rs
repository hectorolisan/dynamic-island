//! Color tab: a color from the screen or typed in any format, shown in all of them.
use crate::i18n::t;
use crate::icons::Icon;
use crate::picker::{self, Fail};
use crate::theme::Palette;
use crate::widgets;
use eframe::egui::{self, Color32, RichText, Sense, Stroke, vec2};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub type Rgb = [u8; 3];

/// Time the copied row stays lit.
const COPIED: Duration = Duration::from_millis(1200);
/// Space between rows.
const GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Oklch,
    Cmyk,
}

/// Up to one decimal: whole numbers alone would come back as another color.
fn short(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn percent(v: f64) -> String {
    format!("{}%", short(v * 100.0))
}

pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn to_bytes(c: [f64; 3]) -> Rgb {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Hue in degrees, chroma (max - min) and value (max).
fn hue([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    let sextant = if chroma == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    (sextant * 60.0, chroma, max)
}

fn from_hue(h: f64, chroma: f64, min: f64) -> Rgb {
    let sextant = h.rem_euclid(360.0) / 60.0;
    let x = chroma * (1.0 - (sextant % 2.0 - 1.0).abs());
    let c = match sextant as u8 {
        0 => [chroma, x, 0.0],
        1 => [x, chroma, 0.0],
        2 => [0.0, chroma, x],
        3 => [0.0, x, chroma],
        4 => [x, 0.0, chroma],
        _ => [chroma, 0.0, x],
    };
    to_bytes(c.map(|v| v + min))
}

/// Lightness, chroma and hue. Matrices from <https://bottosson.github.io/posts/oklab/>.
fn to_oklch(c: [f64; 3]) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let light = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    let chroma = a.hypot(b);
    // Greys leave only rounding noise, which has no hue.
    if chroma < 1e-4 {
        return (light, 0.0, 0.0);
    }
    (light, chroma, b.atan2(a).to_degrees().rem_euclid(360.0))
}

/// Colors a screen can't show end at the nearest value of each channel.
fn from_oklch(light: f64, chroma: f64, h: f64) -> Rgb {
    let (sin, cos) = h.to_radians().sin_cos();
    let (a, b) = (chroma * cos, chroma * sin);
    let l = (light + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (light - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (light - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    let linear = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    to_bytes(linear.map(|v| {
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    }))
}

/// The numbers of "hsl(210, 50%, 40%)" and whether each one is a percentage.
fn numbers(text: &str) -> Option<Vec<(f64, bool)>> {
    text.split(|c: char| !(c.is_ascii_digit() || ".-%".contains(c)))
        .filter(|n| !n.is_empty())
        .map(|n| {
            let value = n.trim_end_matches('%');
            Some((value.parse().ok()?, value.len() < n.len()))
        })
        .collect()
}

impl Format {
    const ALL: [Format; 6] = [
        Format::Hex,
        Format::Rgb,
        Format::Hsl,
        Format::Hsv,
        Format::Oklch,
        Format::Cmyk,
    ];

    fn label(self) -> &'static str {
        match self {
            Format::Hex => "Hex",
            Format::Rgb => "RGB",
            Format::Hsl => "HSL",
            Format::Hsv => "HSV",
            Format::Oklch => "OKLCH",
            Format::Cmyk => "CMYK",
        }
    }

    /// How a color written in this format starts, in lowercase.
    fn prefix(self) -> &'static str {
        match self {
            Format::Hex => "#",
            Format::Rgb => "rgb",
            Format::Hsl => "hsl",
            Format::Hsv => "hsv",
            Format::Oklch => "oklch",
            Format::Cmyk => "cmyk",
        }
    }

    fn write(self, rgb: Rgb) -> String {
        let c = rgb.map(|v| f64::from(v) / 255.0);
        let (h, chroma, max) = hue(c);
        match self {
            Format::Hex => hex(rgb),
            Format::Rgb => format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2]),
            Format::Hsl => {
                let light = max - chroma / 2.0;
                let s = if chroma == 0.0 {
                    0.0
                } else {
                    chroma / (1.0 - (2.0 * light - 1.0).abs())
                };
                format!("hsl({}, {}, {})", short(h), percent(s), percent(light))
            }
            Format::Hsv => {
                let s = if max == 0.0 { 0.0 } else { chroma / max };
                format!("hsv({}, {}, {})", short(h), percent(s), percent(max))
            }
            Format::Oklch => {
                let (light, chroma, h) = to_oklch(c);
                // Finer than the rest: near black a tenth is already another color.
                let round = |v: f64, by: f64| (v * by).round() / by;
                format!(
                    "oklch({}% {} {})",
                    round(light * 100.0, 100.0),
                    round(chroma, 1e4),
                    round(h, 100.0)
                )
            }
            Format::Cmyk => {
                let ink = |v: f64| percent(if max == 0.0 { 0.0 } else { (max - v) / max });
                format!(
                    "cmyk({}, {}, {}, {})",
                    ink(c[0]),
                    ink(c[1]),
                    ink(c[2]),
                    percent(1.0 - max)
                )
            }
        }
    }

    /// Reads a color typed in this row, or pasted there in any format that says which one it is.
    fn read(self, text: &str) -> Option<Rgb> {
        let text = text.trim().to_ascii_lowercase();
        let format = Format::ALL
            .into_iter()
            .find(|f| text.starts_with(f.prefix()))
            .unwrap_or(self);
        if format == Format::Hex {
            return read_hex(text.trim_start_matches('#'));
        }
        let n = numbers(&text)?;
        // Parts written from 0 to 100, with or without the sign.
        let part = |i: usize| {
            let v = n[i].0;
            (0.0..=100.0).contains(&v).then_some(v / 100.0)
        };
        match (format, n.len()) {
            (Format::Rgb, 3) => {
                let byte = |i: usize| {
                    let v = if n[i].1 { part(i)? * 255.0 } else { n[i].0 };
                    (0.0..=255.0).contains(&v).then_some(v.round() as u8)
                };
                Some([byte(0)?, byte(1)?, byte(2)?])
            }
            (Format::Hsl, 3) => {
                let (s, light) = (part(1)?, part(2)?);
                let chroma = (1.0 - (2.0 * light - 1.0).abs()) * s;
                Some(from_hue(n[0].0, chroma, light - chroma / 2.0))
            }
            (Format::Hsv, 3) => {
                let (s, v) = (part(1)?, part(2)?);
                Some(from_hue(n[0].0, v * s, v - v * s))
            }
            (Format::Oklch, 3) => {
                let light = if n[0].1 { part(0)? } else { n[0].0 };
                // CSS: 100% is 0.4.
                let chroma = if n[1].1 { part(1)? * 0.4 } else { n[1].0 };
                let valid = (0.0..=1.0).contains(&light) && (0.0..=1.0).contains(&chroma);
                valid.then(|| from_oklch(light, chroma, n[2].0))
            }
            (Format::Cmyk, 4) => {
                let light = 1.0 - part(3)?;
                Some(to_bytes([
                    (1.0 - part(0)?) * light,
                    (1.0 - part(1)?) * light,
                    (1.0 - part(2)?) * light,
                ]))
            }
            _ => None,
        }
    }
}

/// A hex color printed by another program.
#[cfg(target_os = "linux")]
pub fn read_hex_line(text: &str) -> Option<Rgb> {
    read_hex(text.trim().trim_start_matches('#'))
}

fn read_hex(digits: &str) -> Option<Rgb> {
    let d: Vec<u8> = digits
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    match d[..] {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [a, b, c, d, e, f] => Some([a * 16 + b, c * 16 + d, e * 16 + f]),
        _ => None,
    }
}

#[derive(Default)]
pub struct Colors {
    color: Option<Rgb>,
    /// Row being typed, left as the user writes it.
    edit: Option<(Format, String)>,
    copied: Option<(Format, Instant)>,
    picking: Option<Receiver<Result<Rgb, Fail>>>,
    /// This system has no program to pick with.
    missing: bool,
}

impl Colors {
    /// The island hides meanwhile, so it doesn't cover what the user wants to pick.
    pub fn picking(&self) -> bool {
        self.picking.is_some()
    }

    fn pick(&mut self, repaint: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = repaint.clone();
        std::thread::spawn(move || {
            let _ = tx.send(picker::pick());
            ctx.request_repaint();
        });
        self.picking = Some(rx);
        // Hides the island, see `IslandApp::show_window`.
        repaint.request_repaint();
    }

    /// True once when picking ends, with a color or without.
    pub fn picked(&mut self) -> bool {
        let Some(rx) = &self.picking else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(rgb)) => {
                (self.color, self.edit, self.missing) = (Some(rgb), None, false);
            }
            Ok(Err(fail)) => self.missing = fail == Fail::Missing,
            Err(TryRecvError::Disconnected) => {}
        }
        self.picking = None;
        true
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut start = false;
        // Height of a `widgets::field`: the button lines up with the last row and the sample with the rest.
        let height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        let others = (Format::ALL.len() - 1) as f32;
        ui.spacing_mut().item_spacing.y = GAP;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(150.0);
                let sample = vec2(150.0, others * (height + GAP) - GAP);
                let (rect, _) = ui.allocate_exact_size(sample, Sense::hover());
                let fill = self.color.map_or(p.card, |[r, g, b]| Color32::from_rgb(r, g, b));
                ui.painter().rect(
                    rect,
                    widgets::CARD_RADIUS,
                    fill,
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                if self.color.is_none() {
                    Icon::Dropper.paint(ui.painter(), rect.center(), 28.0, p.muted);
                }
                let text = t("Elegir de la pantalla", "Pick from the screen");
                start = ui.add_sized(vec2(150.0, height), egui::Button::new(text)).clicked();
                if self.missing {
                    let text = t("Hace falta hyprpicker o xcolor", "It needs hyprpicker or xcolor");
                    ui.label(RichText::new(text).small().color(p.muted));
                }
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                for format in Format::ALL {
                    self.row(ui, p, format, height);
                }
            });
        });
        if start {
            self.pick(ui.ctx());
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, p: &Palette, format: Format, height: f32) {
        let written = self.color.map(|c| format.write(c));
        let editing = self.edit.as_ref().filter(|(f, _)| *f == format).map(|(_, t)| t.clone());
        let wrong = editing
            .as_ref()
            .is_some_and(|t| !t.trim().is_empty() && format.read(t).is_none());
        let mut text = editing.or_else(|| written.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(48.0, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(48.0);
                    ui.label(RichText::new(format.label()).color(p.fg));
                },
            );
            if wrong {
                ui.visuals_mut().override_text_color = Some(ui.visuals().error_fg_color);
            }
            let copy = if written.is_some() {
                24.0 + ui.spacing().item_spacing.x
            } else {
                0.0
            };
            let width = ui.available_width() - copy;
            let field = widgets::field(ui, p, &mut text, "--", width);
            if field.changed() {
                self.color = format.read(&text).or(self.color);
                self.edit = Some((format, text));
            } else if !field.has_focus() && self.edit.as_ref().is_some_and(|(f, _)| *f == format) {
                self.edit = None;
            }
            let Some(written) = written else { return };
            let copied = self.copied.is_some_and(|(f, at)| f == format && at.elapsed() < COPIED);
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, height), Sense::hover());
            let icon = if copied { Icon::Check } else { Icon::Clipboard };
            let id = ui.scope_id().with(("copy", format.label()));
            if widgets::icon_button(ui, p, rect, id, icon, copied)
                .on_hover_text(t("Copiar", "Copy"))
                .clicked()
            {
                ui.ctx().copy_text(written);
                self.copied = Some((format, Instant::now()));
                ui.ctx().request_repaint_after(COPIED);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DODGER: Rgb = [0x1E, 0x90, 0xFF];

    #[test]
    fn writes_every_format() {
        let written = Format::ALL.map(|f| f.write(DODGER));
        assert_eq!(written[0], "#1E90FF");
        assert_eq!(written[1], "rgb(30, 144, 255)");
        assert_eq!(written[2], "hsl(209.6, 100%, 55.9%)");
        assert_eq!(written[3], "hsv(209.6, 88.2%, 100%)");
        assert_eq!(written[5], "cmyk(88.2%, 43.5%, 0%, 0%)");
        assert_eq!(Format::Oklch.write([255, 0, 0]), "oklch(62.8% 0.2577 29.23)");
        assert_eq!(Format::Oklch.write([255; 3]), "oklch(100% 0 0)");
        assert_eq!(Format::Cmyk.write([0; 3]), "cmyk(0%, 0%, 0%, 100%)");
        assert_eq!(Format::Hsl.write([128; 3]), "hsl(0, 0%, 50.2%)");
    }

    #[test]
    fn reads_back_what_it_writes() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let rgb = [r as u8, g as u8, b as u8];
                    for f in Format::ALL {
                        let back = f.read(&f.write(rgb)).unwrap();
                        let off = (0..3).map(|i| rgb[i].abs_diff(back[i])).max().unwrap();
                        assert!(off <= 1, "{f:?} {rgb:?} came back as {back:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn reads_what_people_type() {
        assert_eq!(Format::Hex.read(" 1e90ff "), Some(DODGER));
        assert_eq!(Format::Hex.read("#f0a"), Some([255, 0, 170]));
        assert_eq!(Format::Rgb.read("30 144 255"), Some(DODGER));
        assert_eq!(Format::Rgb.read("rgb(100%, 0%, 0%)"), Some([255, 0, 0]));
        assert_eq!(Format::Hsl.read("-120, 100, 50"), Some([0, 0, 255]));
        assert_eq!(Format::Hsv.read("360, 100, 100"), Some([255, 0, 0]));
        assert_eq!(Format::Oklch.read("0.628 0.2577 29.23"), Some([255, 0, 0]));
        // Pasted in the wrong row.
        assert_eq!(Format::Cmyk.read("#1E90FF"), Some(DODGER));
        assert_eq!(Format::Hex.read("RGB(30, 144, 255)"), Some(DODGER));
    }

    #[test]
    fn refuses_what_is_not_a_color() {
        for text in ["", "#", "#12", "#12345", "#12345678", "#ggg", "ñandú"] {
            assert_eq!(Format::Hex.read(text), None, "{text}");
        }
        for text in ["1, 2", "1, 2, 256", "-1, 2, 3", "1, 2, 3, 4", "1..2, 3, 4", "--, 1, 2"] {
            assert_eq!(Format::Rgb.read(text), None, "{text}");
        }
        assert_eq!(Format::Hsl.read("10, 101%, 50%"), None);
        assert_eq!(Format::Oklch.read("62 0.2 29"), None);
        assert_eq!(Format::Cmyk.read("1, 2, 3"), None);
    }

    #[test]
    fn a_cancelled_pick_keeps_the_color() {
        let mut colors = Colors {
            color: Some(DODGER),
            ..Default::default()
        };
        assert!(!colors.picked());
        for (sent, expected) in [(Err(Fail::Cancelled), DODGER), (Ok([1, 2, 3]), [1, 2, 3])] {
            let (tx, rx) = std::sync::mpsc::channel();
            colors.picking = Some(rx);
            assert!(!colors.picked() && colors.picking());
            tx.send(sent).unwrap();
            assert!(colors.picked() && !colors.picking());
            assert_eq!(colors.color, Some(expected));
        }
    }
}
