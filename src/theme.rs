use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle, Theme, ThemePreference};
use std::sync::Arc;

/// Design tokens, same values as hectorolisan's web projects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Color32,
    pub card: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub brand: Color32,
}

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x00, 0x00, 0x00),
    card: Color32::from_rgb(0x11, 0x11, 0x11),
    border: Color32::from_rgb(0x22, 0x22, 0x22),
    fg: Color32::from_rgb(0xed, 0xed, 0xef),
    muted: Color32::from_rgb(0xa1, 0xa1, 0xaa),
    brand: Color32::from_rgb(0xaa, 0xb3, 0xc6),
};

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xff, 0xff, 0xff),
    card: Color32::from_rgb(0xf4, 0xf4, 0xf5),
    border: Color32::from_rgb(0xe4, 0xe4, 0xe7),
    fg: Color32::from_rgb(0x18, 0x18, 0x1b),
    muted: Color32::from_rgb(0x52, 0x52, 0x5b),
    brand: Color32::from_rgb(0x33, 0x3b, 0x4b),
};

pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => DARK,
        Theme::Light => LIGHT,
    }
}

pub fn pixel() -> FontFamily {
    FontFamily::Name("pixel".into())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let data = [
        ("geist", &include_bytes!("../assets/fonts/Geist-Regular.ttf")[..]),
        (
            "geist-mono",
            &include_bytes!("../assets/fonts/GeistMono-Regular.ttf")[..],
        ),
        (
            "geist-pixel",
            &include_bytes!("../assets/fonts/GeistPixel-Square.ttf")[..],
        ),
    ];
    for (name, bytes) in data {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    // Keep egui defaults as fallback for icons/emoji.
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "geist".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "geist-mono".into());
    let fallback = fonts.families[&FontFamily::Monospace].clone();
    fonts
        .families
        .insert(pixel(), [vec!["geist-pixel".into()], fallback].concat());
    ctx.set_fonts(fonts);

    for theme in [Theme::Dark, Theme::Light] {
        let p = palette(theme);
        ctx.style_mut_of(theme, |style| {
            style.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
            style.text_styles.insert(TextStyle::Button, FontId::proportional(12.0));
            style.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
            style.text_styles.insert(TextStyle::Monospace, mono(12.0));
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            let v = &mut style.visuals;
            v.override_text_color = Some(p.fg);
            v.panel_fill = p.bg;
            v.window_fill = p.bg;
            v.extreme_bg_color = p.card;
            v.faint_bg_color = p.card;
            v.hyperlink_color = p.fg;
            v.selection.bg_fill = p.border;
            v.selection.stroke = egui::Stroke::new(1.0, p.fg);
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                w.corner_radius = 6.into();
            }
            v.widgets.inactive.weak_bg_fill = p.card;
            v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, p.border);
            v.widgets.hovered.weak_bg_fill = p.border;
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, p.border);
            v.widgets.active.weak_bg_fill = p.border;
        });
    }
    ctx.set_theme(ThemePreference::System);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_follow_theme() {
        assert_eq!(palette(Theme::Dark), DARK);
        assert_eq!(palette(Theme::Light), LIGHT);
        assert_ne!(DARK.fg, LIGHT.fg);
    }
}
