//! Lernen aus Fehlalarmen. Klickt man im Alarm auf "Fehlalarm", merkt sich die App, wie die
//! vermeintlichen Handys aussahen (kleines Graustufenbild) und wo sie im Bild waren. Spätere Treffer,
//! die einem gemerkten Fehlalarm gleichen (z.B. Hand mit Stift auf dem Papier), zählen nicht mehr.
//! Alles bleibt lokal in `learned.json`, Bilder werden nicht gespeichert, nur 24×24-Merkmale.

use crate::detector::{Det, Rgb};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const SIDE: usize = 24;
pub const MAX_ITEMS: usize = 40;
/// Mindest-Ähnlichkeit des Aussehens (Kosinus, -1..1)
const MIN_SIMILARITY: f32 = 0.80;
/// Höchster Abstand der Mittelpunkte, relativ zur Bildgröße
const MAX_SHIFT: f32 = 0.15;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Signature {
    /// Mitte und Größe relativ zum Bild (0..1)
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// 24×24 Graustufen, mittelwertfrei, Länge 1
    pub look: Vec<f32>,
}

/// Merkmale eines Treffers im Bild.
pub fn signature(img: &Rgb, d: &Det) -> Signature {
    let (iw, ih) = (img.w as f32, img.h as f32);
    let (bw, bh) = ((d.x1 - d.x0).max(1.0), (d.y1 - d.y0).max(1.0));
    // etwas Rand dazu: Hand und Umgebung gehören zum Muster
    let (x0, y0) = (
        (d.x0 - bw * 0.15).clamp(0.0, iw - 1.0),
        (d.y0 - bh * 0.15).clamp(0.0, ih - 1.0),
    );
    let (x1, y1) = (
        (d.x1 + bw * 0.15).clamp(x0 + 1.0, iw),
        (d.y1 + bh * 0.15).clamp(y0 + 1.0, ih),
    );
    let mut look = Vec::with_capacity(SIDE * SIDE);
    for gy in 0..SIDE {
        for gx in 0..SIDE {
            // Mittelwert eines kleinen Blocks statt eines einzelnen Pixels: robust gegen Rauschen
            let sx0 = x0 + (x1 - x0) * gx as f32 / SIDE as f32;
            let sx1 = x0 + (x1 - x0) * (gx + 1) as f32 / SIDE as f32;
            let sy0 = y0 + (y1 - y0) * gy as f32 / SIDE as f32;
            let sy1 = y0 + (y1 - y0) * (gy + 1) as f32 / SIDE as f32;
            let (mut sum, mut n) = (0f32, 0f32);
            let step = ((sx1 - sx0).max(sy1 - sy0) / 3.0).max(1.0);
            let mut yy = sy0;
            while yy < sy1 {
                let mut xx = sx0;
                while xx < sx1 {
                    let (px, py) = ((xx as usize).min(img.w - 1), (yy as usize).min(img.h - 1));
                    let i = (py * img.w + px) * 3;
                    sum += 0.299 * img.data[i] as f32
                        + 0.587 * img.data[i + 1] as f32
                        + 0.114 * img.data[i + 2] as f32;
                    n += 1.0;
                    xx += step;
                }
                yy += step;
            }
            look.push(if n > 0.0 { sum / n } else { 0.0 });
        }
    }
    let mean = look.iter().sum::<f32>() / look.len() as f32;
    look.iter_mut().for_each(|v| *v -= mean);
    let norm = look.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-3 {
        look.iter_mut().for_each(|v| *v /= norm);
    }
    Signature {
        cx: (d.x0 + d.x1) / 2.0 / iw,
        cy: (d.y0 + d.y1) / 2.0 / ih,
        w: bw / iw,
        h: bh / ih,
        look,
    }
}

pub fn similar(a: &Signature, b: &Signature) -> bool {
    if a.look.len() != b.look.len() || a.look.is_empty() {
        return false;
    }
    let shift = ((a.cx - b.cx).powi(2) + (a.cy - b.cy).powi(2)).sqrt();
    let size = (a.w * a.h).max(1e-6) / (b.w * b.h).max(1e-6);
    let cos: f32 = a.look.iter().zip(&b.look).map(|(x, y)| x * y).sum();
    shift <= MAX_SHIFT && (0.4..=2.5).contains(&size) && cos >= MIN_SIMILARITY
}

#[derive(Default, Serialize, Deserialize)]
pub struct Memory {
    pub items: Vec<Signature>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Memory {
    pub fn path() -> PathBuf {
        crate::paths::data_dir().join("learned.json")
    }

    pub fn load_from(path: PathBuf) -> Memory {
        let mut m: Memory = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        m.items.retain(|s| s.look.len() == SIDE * SIDE);
        m.path = Some(path);
        m
    }

    pub fn load() -> Memory {
        Self::load_from(Self::path())
    }

    pub fn known(&self, s: &Signature) -> bool {
        self.items.iter().any(|m| similar(m, s))
    }

    /// Merkt sich neue Fehlalarme (älteste fliegen raus) und speichert.
    pub fn add(&mut self, sigs: Vec<Signature>) -> std::io::Result<()> {
        for s in sigs {
            if !self.known(&s) {
                self.items.push(s);
            }
        }
        let n = self.items.len();
        if n > MAX_ITEMS {
            self.items.drain(..n - MAX_ITEMS);
        }
        match &self.path {
            Some(p) => crate::paths::write_atomic(p, &serde_json::to_vec(self).unwrap_or_default()),
            None => Ok(()),
        }
    }
}

/// Anzahl gemerkter Fehlalarme (für die Anzeige).
pub fn count() -> usize {
    Memory::load().items.len()
}

/// Alles Gelernte vergessen.
pub fn forget() -> std::io::Result<()> {
    match std::fs::remove_file(Memory::path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(f: impl Fn(usize, usize) -> u8) -> Rgb {
        let (w, h) = (320, 240);
        let mut data = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let v = f(x, y);
                data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        Rgb { w, h, data }
    }

    #[test]
    fn same_pattern_is_known_other_pattern_or_place_is_not() {
        // weiche Strukturen wie echte Bilder (Hand, Stift, Papier)
        let stripes =
            img(|x, y| (128.0 + 90.0 * ((x as f32 / 14.0).sin() * (y as f32 / 23.0).cos())) as u8);
        let rings = img(|x, y| {
            (128.0 + 90.0 * ((y as f32 / 9.0).sin() + (x as f32 / 31.0).cos()) / 2.0) as u8
        });
        let d = Det {
            x0: 100.0,
            y0: 80.0,
            x1: 160.0,
            y1: 180.0,
            score: 0.5,
        };
        let a = signature(&stripes, &d);
        assert!((a.look.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-3);
        // gleiches Muster, leicht verschoben: erkannt
        let d2 = Det {
            x0: 102.0,
            y0: 82.0,
            x1: 163.0,
            y1: 183.0,
            score: 0.6,
        };
        assert!(similar(&a, &signature(&stripes, &d2)));
        // anderes Aussehen: nicht erkannt
        assert!(!similar(&a, &signature(&rings, &d)));
        // gleiches Aussehen, ganz anderer Ort: nicht erkannt
        let far = Det {
            x0: 250.0,
            y0: 20.0,
            x1: 310.0,
            y1: 120.0,
            score: 0.5,
        };
        assert!(!similar(&a, &signature(&stripes, &far)));
    }

    #[test]
    fn memory_persists_caps_and_forgets() {
        let dir = std::env::temp_dir().join(format!("fg-learn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("learned.json");
        let _ = std::fs::remove_file(&p);
        let mut m = Memory::load_from(p.clone());
        let base = img(|x, y| ((x * 7 + y * 3) % 255) as u8);
        let sigs: Vec<Signature> = (0..MAX_ITEMS + 5)
            .map(|i| {
                let mut s = signature(
                    &base,
                    &Det {
                        x0: 10.0,
                        y0: 10.0,
                        x1: 60.0,
                        y1: 90.0,
                        score: 0.5,
                    },
                );
                s.cx = i as f32; // jedes an anderem Ort: alle neu
                s
            })
            .collect();
        m.add(sigs).unwrap();
        let again = Memory::load_from(p.clone());
        assert_eq!(again.items.len(), MAX_ITEMS);
        assert_eq!(again.items[0].cx, 5.0); // die ältesten sind raus
        std::fs::write(&p, "kaputt{").unwrap();
        assert!(Memory::load_from(p.clone()).items.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
