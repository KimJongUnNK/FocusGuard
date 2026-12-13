//! Immer dunkel. Schwarz, helle Schrift, Rot nur als Alarm. Weiche Ecken überall.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke,
};

pub const INK: Color32 = Color32::from_rgb(0xED, 0xEB, 0xE6);
pub const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const PAPER: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x0D);
pub const FIELD: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
pub const LINE: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x38);
pub const MUTE: Color32 = Color32::from_rgb(0x9A, 0x98, 0x92);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x2D, 0x3A);
pub const RED_FILL: Color32 = Color32::from_rgb(0xE3, 0x06, 0x13);

pub const R: u8 = 16; // Standard-Rundung

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn black(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("black".into()))
}
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Windows-Schrift (Segoe UI) laden. Fehlt sie, nimmt egui seine eingebaute.
fn system_font(names: &[&str]) -> Option<Vec<u8>> {
    let dirs: Vec<std::path::PathBuf> = if cfg!(windows) {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        vec![std::path::Path::new(&win).join("Fonts")]
    } else if cfg!(target_os = "macos") {
        vec![
            "/System/Library/Fonts/Supplemental".into(),
            "/Library/Fonts".into(),
            "/System/Library/Fonts".into(),
        ]
    } else {
        vec![
            "/usr/share/fonts/truetype/dejavu".into(),
            "/usr/share/fonts/truetype/liberation".into(),
        ]
    };
    for d in &dirs {
        for n in names {
            if let Ok(b) = std::fs::read(d.join(n)) {
                return Some(b);
            }
        }
    }
    None
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut family = |name: &str, files: &[&str]| -> Vec<String> {
        let mut list = Vec::new();
        if let Some(b) = system_font(files) {
            fonts
                .font_data
                .insert(name.into(), std::sync::Arc::new(FontData::from_owned(b)));
            list.push(name.to_string());
        }
        list.extend(fallback.iter().cloned());
        list
    };
    let reg = family(
        "ui-regular",
        &[
            "segoeui.ttf",
            "Arial.ttf",
            "DejaVuSans.ttf",
            "LiberationSans-Regular.ttf",
        ],
    );
    let bld = family(
        "ui-bold",
        &[
            "seguisb.ttf",
            "segoeuib.ttf",
            "Arial Bold.ttf",
            "DejaVuSans-Bold.ttf",
            "LiberationSans-Bold.ttf",
        ],
    );
    let blk = family(
        "ui-black",
        &[
            "seguibl.ttf",
            "segoeuib.ttf",
            "Arial Black.ttf",
            "Arial Bold.ttf",
            "DejaVuSans-Bold.ttf",
            "LiberationSans-Bold.ttf",
        ],
    );
    fonts.families.insert(FontFamily::Proportional, reg);
    fonts.families.insert(FontFamily::Name("bold".into()), bld);
    fonts.families.insert(FontFamily::Name("black".into()), blk);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark)); // dunkle Titelleiste
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Heading, bold(28.0)),
            (Body, regular(15.0)),
            (Button, bold(15.0)),
            (Small, regular(13.0)),
            (Monospace, FontId::monospace(14.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(18.0, 10.0);
        s.spacing.interact_size.y = 40.0;
        s.animation_time = 0.16;
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(INK);
        v.panel_fill = PAPER;
        v.window_fill = PAPER;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(20);
        v.menu_corner_radius = CornerRadius::same(12);
        v.extreme_bg_color = FIELD;
        v.text_edit_bg_color = Some(FIELD);
        v.faint_bg_color = FIELD;
        v.selection.bg_fill = INK;
        v.selection.stroke = Stroke::new(2.0, PAPER);
        v.hyperlink_color = INK;
        v.error_fg_color = RED;
        v.warn_fg_color = RED;
        v.window_shadow = egui::Shadow {
            offset: [0, 10],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(160),
        };
        v.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(140),
        };
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(R);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
        v.widgets.inactive.bg_fill = FIELD;
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.inactive.bg_stroke = Stroke::new(2.0, LINE);
        v.widgets.inactive.fg_stroke = Stroke::new(1.5, INK);
        v.widgets.hovered.bg_fill = FIELD;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x22, 0x22, 0x21);
        v.widgets.hovered.bg_stroke = Stroke::new(2.0, INK);
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, WHITE);
        v.widgets.active.bg_fill = FIELD;
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x2A, 0x2A, 0x29);
        v.widgets.active.bg_stroke = Stroke::new(2.0, INK);
        v.widgets.active.fg_stroke = Stroke::new(1.5, WHITE);
        v.widgets.open = v.widgets.active;
        v.text_cursor.stroke = Stroke::new(2.0, INK);
    });
}
