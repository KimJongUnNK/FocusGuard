//! Zeichen-Helfer: weiche Formen ohne harte Kanten.

use eframe::egui::{epaint::PathStroke, pos2, vec2, Color32, Painter, Pos2, Shape, Stroke};
use std::f32::consts::{PI, TAU};

/// Dreieck mit abgerundeten Ecken (Radius r), gefüllt.
pub fn rounded_triangle(p: &Painter, pts: [Pos2; 3], r: f32, fill: Color32) {
    let mut path = Vec::with_capacity(3 * 12);
    for i in 0..3 {
        let (prev, cur, next) = (pts[(i + 2) % 3], pts[i], pts[(i + 1) % 3]);
        let a = (prev - cur).normalized();
        let b = (next - cur).normalized();
        let half = a.dot(b).clamp(-1.0, 1.0).acos() / 2.0;
        let d = r / half.tan(); // Abstand der Tangentenpunkte von der Ecke
        let bis = (a + b).normalized();
        let center = cur + bis * (r / half.sin());
        let t0 = cur + a * d;
        let t1 = cur + b * d;
        let a0 = (t0 - center).angle();
        let mut a1 = (t1 - center).angle();
        // kürzester Bogen von t0 nach t1
        while a1 - a0 > PI {
            a1 -= TAU;
        }
        while a1 - a0 < -PI {
            a1 += TAU;
        }
        for k in 0..=10 {
            let t = a0 + (a1 - a0) * k as f32 / 10.0;
            path.push(center + vec2(t.cos(), t.sin()) * r);
        }
    }
    p.add(Shape::convex_polygon(path, fill, Stroke::NONE));
}

/// Bogen ab 12 Uhr im Uhrzeigersinn (frac 0..1), mit runden Enden.
pub fn arc(
    p: &Painter,
    c: Pos2,
    radius: f32,
    start_turn: f32,
    frac: f32,
    width: f32,
    color: Color32,
) {
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0005 {
        return;
    }
    let a0 = -PI / 2.0 + start_turn * TAU;
    let n = ((frac * 180.0).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let t = a0 + frac * TAU * k as f32 / n as f32;
            c + vec2(t.cos(), t.sin()) * radius
        })
        .collect();
    if frac >= 0.9995 {
        ring(p, c, radius, width, color);
        return;
    }
    let (first, last) = (pts[0], pts[pts.len() - 1]);
    p.add(Shape::line(pts, PathStroke::new(width, color)));
    p.circle_filled(first, width / 2.0, color);
    p.circle_filled(last, width / 2.0, color);
}

/// Ring mit Linienmitte auf `r` (egui zeichnet Kreisränder sonst außen).
pub fn ring(p: &Painter, c: Pos2, r: f32, width: f32, color: Color32) {
    p.circle_stroke(c, (r - width / 2.0).max(0.0), Stroke::new(width, color));
}

/// Play-Dreieck optisch mittig im Kreis mit Durchmesser `side`.
pub fn play_triangle(p: &Painter, c: Pos2, side: f32, color: Color32) {
    let h = side * 0.30;
    let w = h * 0.88;
    let x0 = c.x - w * 0.38;
    let y0 = c.y - h / 2.0 - side * 0.04;
    rounded_triangle(
        p,
        [pos2(x0, y0), pos2(x0, y0 + h), pos2(x0 + w, y0 + h / 2.0)],
        side * 0.022,
        color,
    );
}
