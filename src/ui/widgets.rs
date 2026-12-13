//! Knöpfe und Linien im Swiss-Stil: weiche Ecken, klare Zustände.

use eframe::egui::{self, Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, Vec2};

use super::theme::*;

/// Volle helle Fläche, dunkle Schrift. Für die Hauptaktion.
pub fn solid_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let fill = if enabled { INK } else { LINE };
    let fg = if enabled { PAPER } else { MUTE };
    let b = egui::Button::new(RichText::new(text).font(bold(15.0)).color(fg))
        .fill(fill)
        .corner_radius(CornerRadius::same(R))
        .min_size(Vec2::new(120.0, 44.0));
    let r = ui.add_enabled(enabled, b);
    if r.hovered() && enabled {
        ui.painter()
            .rect_filled(r.rect, CornerRadius::same(R), Color32::from_white_alpha(18));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Heller Rahmen, transparent. Für Nebenaktionen.
pub fn ghost_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let col = if enabled { INK } else { LINE };
    let b = egui::Button::new(RichText::new(text).font(bold(15.0)).color(if enabled {
        INK
    } else {
        MUTE
    }))
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::new(2.0, col))
    .corner_radius(CornerRadius::same(R))
    .min_size(Vec2::new(0.0, 44.0));
    ui.add_enabled(enabled, b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Text-Link (ohne Rahmen). danger = rot unterstrichen.
pub fn link(ui: &mut Ui, text: &str, danger: bool) -> Response {
    let r = ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(bold(15.0))
                .color(Color32::TRANSPARENT),
        )
        .sense(Sense::click()),
    );
    let hover = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.12);
    let col = if danger {
        mix(RED, INK, hover)
    } else {
        mix(MUTE, INK, hover)
    };
    ui.painter().text(
        r.rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        bold(15.0),
        col,
    );
    if danger {
        let y = r.rect.bottom() + 1.0;
        ui.painter().line_segment(
            [egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)],
            Stroke::new(2.0, col),
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Dicke Linie mit runden Enden.
pub fn rule(ui: &mut Ui, thick: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), thick), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same((thick / 2.0) as u8), INK);
}

/// Fortschritt als Linie (0..1).
pub fn progress(ui: &mut Ui, t: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), LINE);
    let mut done = rect;
    done.set_width(rect.width() * t.clamp(0.0, 1.0));
    if done.width() > 0.5 {
        ui.painter().rect_filled(done, CornerRadius::same(3), INK);
    }
}

/// Runder Schritt-Knopf (− / +).
pub fn step_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let size = 46.0;
    let (rect, r) = ui.allocate_exact_size(
        Vec2::splat(size),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui
        .ctx()
        .animate_bool_with_time(r.id, enabled && r.hovered(), 0.12);
    let press = ui.ctx().animate_bool_with_time(
        r.id.with("p"),
        enabled && r.is_pointer_button_down_on(),
        0.08,
    );
    let c = rect.center();
    let rad = size / 2.0 - 1.0 - press * 1.5;
    let p = ui.painter();
    let col = if enabled { INK } else { LINE };
    p.circle_filled(c, rad, mix(PAPER, INK, hover));
    super::draw::ring(p, c, rad - 1.0, 2.0, col);
    let fg = if enabled {
        mix(INK, PAPER, hover)
    } else {
        LINE
    };
    // Zeichen als Linien, damit es exakt mittig sitzt
    let s = 8.0;
    p.line_segment(
        [c - egui::vec2(s, 0.0), c + egui::vec2(s, 0.0)],
        Stroke::new(2.5, fg),
    );
    if text == "+" {
        p.line_segment(
            [c - egui::vec2(0.0, s), c + egui::vec2(0.0, s)],
            Stroke::new(2.5, fg),
        );
    }
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Schnellwahl-Chip.
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let font = bold(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), INK);
    let size = Vec2::new(galley.size().x + 28.0, 32.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.12);
    let sel = ui.ctx().animate_bool_with_time(r.id.with("on"), on, 0.16);
    let p = ui.painter();
    let radius = CornerRadius::same(16);
    p.rect_filled(rect, radius, mix(PAPER, INK, sel));
    let border = mix(mix(LINE, INK, hover), INK, sel);
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, border),
        egui::StrokeKind::Inside,
    );
    let fg = mix(mix(MUTE, INK, hover), PAPER, sel);
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, fg);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
