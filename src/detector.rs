//! Handy-in-der-Hand-Erkennung.
//!
//! Zwei kleine ONNX-Modelle (Apache-2.0, OpenCV Model Zoo), fest in die exe eingebaut:
//! * YOLOX-S (COCO): findet "cell phone"
//! * MediaPipe Palm Detection: findet Handflächen
//!
//! "Am Handy" = Handy mit genug Konfidenz UND (eine Hand direkt daran ODER das Handy ist sehr eindeutig).
//! Eingemessen auf 349 beschrifteten Fotos (State Farm): tippende Leute 58/84 pro Einzelbild erkannt,
//! 6 Fehlalarme auf 241 Bildern ohne Handy (vorher mit 0,35: 14, davon 10 beim Trinken aus der Flasche).
//! Flasche und Handy sehen für YOLOX fast gleich aus (beide ~0,8 "cell phone"), deshalb entprellt der
//! Tracker im Betrieb zusätzlich über 4 s: ein Schluck ist vorbei, bevor der Alarm kommt.

use anyhow::{Context, Result};
use tract_onnx::prelude::*;

// Gewichte als float16 (examples/pack_models.rs … f16): 20 statt 40 MB in der exe, Ergebnisse identisch
pub const YOLOX_ONNX: &[u8] = include_bytes!("../models/object_detection_yolox_2022nov.f16.onnx");
pub const PALM_ONNX: &[u8] = include_bytes!("../models/palm_detection_mediapipe_2023feb.f16.onnx");

const SCALE_SUFFIX: &str = "__fgscale";

/// Gepackte int8-Gewichte zurück in float32 (Gegenstück zu examples/pack_models.rs).
fn unpack(proto: &mut tract_onnx::pb::ModelProto) -> Result<()> {
    use tract_onnx::pb::tensor_proto::DataType;
    let Some(g) = proto.graph.as_mut() else {
        return Ok(());
    };
    let scales: std::collections::HashMap<String, Vec<f32>> = g
        .initializer
        .iter()
        .filter_map(|t| {
            let base = t.name.strip_suffix(SCALE_SUFFIX)?;
            let v = if t.float_data.is_empty() {
                t.raw_data
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            } else {
                t.float_data.clone()
            };
            Some((base.to_string(), v))
        })
        .collect();
    g.initializer.retain(|t| !t.name.ends_with(SCALE_SUFFIX));
    for t in g.initializer.iter_mut() {
        if t.data_type == DataType::Float16 as i32 {
            let out: Vec<u8> = t
                .raw_data
                .chunks_exact(2)
                .flat_map(|c| {
                    tract_onnx::prelude::f16::from_le_bytes([c[0], c[1]])
                        .to_f32()
                        .to_le_bytes()
                })
                .collect();
            t.raw_data = out;
            t.data_type = DataType::Float as i32;
            continue;
        }
        let Some(sc) = scales.get(&t.name) else {
            continue;
        };
        anyhow::ensure!(
            t.data_type == DataType::Int8 as i32,
            "{}: erwartet int8",
            t.name
        );
        let rows = sc.len();
        let n = t.raw_data.len();
        anyhow::ensure!(rows > 0 && n % rows == 0, "{}: Form passt nicht", t.name);
        let per = n / rows;
        let mut out = Vec::with_capacity(n * 4);
        for (i, &q) in t.raw_data.iter().enumerate() {
            out.extend_from_slice(&(q as i8 as f32 * sc[i / per]).to_le_bytes());
        }
        t.raw_data = out;
        t.data_type = DataType::Float as i32;
    }
    Ok(())
}

const COCO_CELL_PHONE: usize = 67;
const YOLO_SIZE: usize = 640;
const PALM_SIZE: usize = 192;

/// RGB-Bild, 8 Bit pro Kanal, zeilenweise.
#[derive(Clone)]
pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Det {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub score: f32,
}

impl Det {
    fn area(&self) -> f32 {
        (self.x1 - self.x0).max(0.0) * (self.y1 - self.y0).max(0.0)
    }
    fn iou(&self, o: &Det) -> f32 {
        let ix = (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0);
        let iy = (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0);
        let inter = ix * iy;
        inter / (self.area() + o.area() - inter + 1e-9)
    }
    /// Abstand zwischen zwei Rechtecken (0 = sie berühren/überlappen sich).
    fn gap(&self, o: &Det) -> f32 {
        let dx = (o.x0 - self.x1).max(self.x0 - o.x1).max(0.0);
        let dy = (o.y0 - self.y1).max(self.y0 - o.y1).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    /// Mindest-Konfidenz für "Handy"
    pub phone_score: f32,
    /// Ab hier zählt das Handy auch ohne Hand daneben
    pub phone_score_alone: f32,
    pub require_hand: bool,
    /// Maximaler Abstand Handy–Hand in Handgrößen
    pub max_gap: f32,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            phone_score: 0.40,
            phone_score_alone: 0.50,
            require_hand: true,
            max_gap: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Findings {
    pub phones: Vec<Det>,
    pub palms: Vec<Det>,
    pub in_hand: bool,
}

pub fn decide(phones: &[Det], palms: &[Det], r: &Rule) -> bool {
    phones.iter().any(|p| {
        p.score >= r.phone_score
            && (!r.require_hand
                || p.score >= r.phone_score_alone
                || palms
                    .iter()
                    .any(|h| p.gap(h) <= r.max_gap * (h.x1 - h.x0).max(h.y1 - h.y0)))
    })
}

fn nms(mut v: Vec<Det>, thr: f32) -> Vec<Det> {
    v.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Det> = Vec::new();
    for d in v {
        if keep.iter().all(|k| k.iou(&d) <= thr) {
            keep.push(d);
        }
    }
    keep
}

/// Bilinear skalieren wie OpenCV INTER_LINEAR (Pixelmitten), Ergebnis als f32 RGB.
fn resize_bilinear(src: &Rgb, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = vec![0f32; dw * dh * 3];
    let sx = src.w as f32 / dw as f32;
    let sy = src.h as f32 / dh as f32;
    let xs: Vec<(usize, usize, f32)> = (0..dw)
        .map(|x| {
            let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
            let x0 = (fx.floor() as usize).min(src.w - 1);
            let x1 = (x0 + 1).min(src.w - 1);
            (x0, x1, fx - x0 as f32)
        })
        .collect();
    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
        let y0 = (fy.floor() as usize).min(src.h - 1);
        let y1 = (y0 + 1).min(src.h - 1);
        let ty = fy - y0 as f32;
        let r0 = &src.data[y0 * src.w * 3..];
        let r1 = &src.data[y1 * src.w * 3..];
        for (x, &(x0, x1, tx)) in xs.iter().enumerate() {
            for c in 0..3 {
                let a = r0[x0 * 3 + c] as f32 * (1.0 - tx) + r0[x1 * 3 + c] as f32 * tx;
                let b = r1[x0 * 3 + c] as f32 * (1.0 - tx) + r1[x1 * 3 + c] as f32 * tx;
                out[(y * dw + x) * 3 + c] = a * (1.0 - ty) + b * ty;
            }
        }
    }
    out
}

fn palm_anchors() -> Vec<[f32; 2]> {
    let mut a = Vec::with_capacity(2016);
    for (stride, per) in [(8usize, 2usize), (16, 6)] {
        let n = PALM_SIZE / stride;
        for y in 0..n {
            for x in 0..n {
                for _ in 0..per {
                    a.push([(x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32]);
                }
            }
        }
    }
    a
}

fn yolo_grid() -> Vec<(f32, f32, f32)> {
    let mut g = Vec::with_capacity(8400);
    for s in [8usize, 16, 32] {
        let n = YOLO_SIZE / s;
        for y in 0..n {
            for x in 0..n {
                g.push((x as f32, y as f32, s as f32));
            }
        }
    }
    g
}

type Model = std::sync::Arc<TypedSimplePlan>;

pub struct Detector {
    yolo: Model,
    palm: Model,
    anchors: Vec<[f32; 2]>,
    grid: Vec<(f32, f32, f32)>,
    pub rule: Rule,
}

/// Reines Rust (tract): keine DLLs, keine C++-Laufzeit, läuft in der einzelnen exe.
fn load(bytes: &[u8], shape: [usize; 4]) -> Result<Model> {
    let onnx = tract_onnx::onnx();
    let mut proto = onnx
        .proto_model_for_read(&mut std::io::Cursor::new(bytes))
        .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    unpack(&mut proto)?;
    let m = onnx
        .model_for_proto_model(&proto)
        .map_err(|e| anyhow::anyhow!("{e:#}"))?
        .with_input_fact(0, f32::fact(shape).into())
        .and_then(|m| m.into_optimized())
        .and_then(|m| m.into_runnable())
        .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    Ok(m)
}

fn run(m: &Model, shape: [usize; 4], input: Vec<f32>) -> Result<TVec<TValue>> {
    let t = Tensor::from_shape(&shape, &input).map_err(|e| anyhow::anyhow!("{e:#}"))?;
    m.run(tvec!(t.into())).map_err(|e| anyhow::anyhow!("{e:#}"))
}

fn floats(v: &TValue) -> Result<Vec<f32>> {
    let a = v
        .to_plain_array_view::<f32>()
        .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    Ok(a.iter().copied().collect())
}

impl Detector {
    pub fn new(rule: Rule) -> Result<Self> {
        // Rechenpool einmal pro Prozess: ein Kern bleibt für Oberfläche und Kamera frei
        static POOL: std::sync::Once = std::sync::Once::new();
        POOL.call_once(|| {
            // höchstens die Hälfte der Kerne (max. 3): Fenster, Browser und der Rest bleiben flüssig,
            // auch auf Laptops mit wenigen Kernen
            let n = (std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                / 2)
            .clamp(1, 3);
            if n > 1 {
                tract_linalg::multithread::set_default_executor(
                    tract_linalg::multithread::Executor::multithread_with_name(n, "fg-detect"),
                );
            }
        });
        Ok(Detector {
            yolo: load(YOLOX_ONNX, [1, 3, YOLO_SIZE, YOLO_SIZE]).context("Handy-Modell laden")?,
            palm: load(PALM_ONNX, [1, PALM_SIZE, PALM_SIZE, 3]).context("Hand-Modell laden")?,
            anchors: palm_anchors(),
            grid: yolo_grid(),
            rule,
        })
    }

    pub fn detect_phones(&mut self, img: &Rgb, min_score: f32) -> Result<Vec<Det>> {
        self.detect_class(img, COCO_CELL_PHONE, min_score)
    }

    pub fn detect_class(&mut self, img: &Rgb, cls: usize, min_score: f32) -> Result<Vec<Det>> {
        let r = (YOLO_SIZE as f32 / img.h as f32).min(YOLO_SIZE as f32 / img.w as f32);
        let (rw, rh) = ((img.w as f32 * r) as usize, (img.h as f32 * r) as usize);
        let rs = resize_bilinear(img, rw.max(1), rh.max(1));
        // NCHW, BGR (so wurde YOLOX trainiert), Werte 0..255, Rand 114 oben links ausgerichtet
        let plane = YOLO_SIZE * YOLO_SIZE;
        let mut input = vec![114f32; 3 * plane];
        for y in 0..rh {
            for x in 0..rw {
                let s = (y * rw + x) * 3;
                let d = y * YOLO_SIZE + x;
                input[d] = rs[s + 2];
                input[plane + d] = rs[s + 1];
                input[2 * plane + d] = rs[s];
            }
        }
        let out = run(&self.yolo, [1, 3, YOLO_SIZE, YOLO_SIZE], input)?;
        let o = floats(&out[0])?;
        let o = o.as_slice();
        anyhow::ensure!(
            o.len() >= self.grid.len() * 85,
            "Handy-Modell: unerwartete Ausgabe"
        );
        let mut v = Vec::new();
        for (i, &(gx, gy, s)) in self.grid.iter().enumerate() {
            let row = &o[i * 85..(i + 1) * 85];
            let score = row[4] * row[5 + cls];
            if score < min_score {
                continue;
            }
            let (cx, cy) = ((row[0] + gx) * s, (row[1] + gy) * s);
            let (w, h) = (row[2].exp() * s, row[3].exp() * s);
            v.push(Det {
                x0: (cx - w / 2.0) / r,
                y0: (cy - h / 2.0) / r,
                x1: (cx + w / 2.0) / r,
                y1: (cy + h / 2.0) / r,
                score,
            });
        }
        Ok(nms(v, 0.5))
    }

    pub fn detect_palms(&mut self, img: &Rgb, min_score: f32) -> Result<Vec<Det>> {
        let r = (PALM_SIZE as f32 / img.h as f32).min(PALM_SIZE as f32 / img.w as f32);
        let (rw, rh) = ((img.w as f32 * r) as usize, (img.h as f32 * r) as usize);
        let rs = resize_bilinear(img, rw.max(1), rh.max(1));
        let (left, top) = ((PALM_SIZE - rw) / 2, (PALM_SIZE - rh) / 2);
        // NHWC, RGB, 0..1, schwarzer Rand mittig
        let mut input = vec![0f32; PALM_SIZE * PALM_SIZE * 3];
        for y in 0..rh {
            for x in 0..rw {
                let s = (y * rw + x) * 3;
                let d = ((y + top) * PALM_SIZE + x + left) * 3;
                for c in 0..3 {
                    input[d + c] = rs[s + c] / 255.0;
                }
            }
        }
        let out = run(&self.palm, [1, PALM_SIZE, PALM_SIZE, 3], input)?;
        anyhow::ensure!(out.len() >= 2, "Hand-Modell: unerwartete Ausgabe");
        let (reg, sc) = (floats(&out[0])?, floats(&out[1])?);
        let (reg, sc) = (reg.as_slice(), sc.as_slice());
        anyhow::ensure!(
            sc.len() >= self.anchors.len() && reg.len() >= self.anchors.len() * 18,
            "Hand-Modell: unerwartete Ausgabe"
        );
        let scale = img.w.max(img.h) as f32;
        let (pl, pt) = (left as f32 / r, top as f32 / r);
        let mut v = Vec::new();
        for (i, a) in self.anchors.iter().enumerate() {
            let score = 1.0 / (1.0 + (-sc[i]).exp());
            if score < min_score {
                continue;
            }
            let g = &reg[i * 18..i * 18 + 4];
            let (cx, cy) = (
                g[0] / PALM_SIZE as f32 + a[0],
                g[1] / PALM_SIZE as f32 + a[1],
            );
            let (w, h) = (g[2] / PALM_SIZE as f32, g[3] / PALM_SIZE as f32);
            v.push(Det {
                x0: (cx - w / 2.0) * scale - pl,
                y0: (cy - h / 2.0) * scale - pt,
                x1: (cx + w / 2.0) * scale - pl,
                y1: (cy + h / 2.0) * scale - pt,
                score,
            });
        }
        Ok(nms(v, 0.3))
    }

    pub fn process(&mut self, img: &Rgb) -> Result<Findings> {
        let phones = self.detect_phones(img, 0.1_f32.min(self.rule.phone_score))?;
        // Hand nur suchen, wenn sie die Entscheidung ändern kann (spart Rechenzeit)
        let need_palm = self.rule.require_hand
            && phones
                .iter()
                .any(|p| p.score >= self.rule.phone_score && p.score < self.rule.phone_score_alone);
        let palms = if need_palm {
            self.detect_palms(img, 0.5)?
        } else {
            Vec::new()
        };
        let in_hand = decide(&phones, &palms, &self.rule);
        Ok(Findings {
            phones,
            palms,
            in_hand,
        })
    }
}

pub fn load_rgb(bytes: &[u8]) -> Result<Rgb> {
    let im = image::load_from_memory(bytes)?.to_rgb8();
    Ok(Rgb {
        w: im.width() as usize,
        h: im.height() as usize,
        data: im.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_and_grid_have_model_shapes() {
        assert_eq!(palm_anchors().len(), 2016);
        assert_eq!(palm_anchors()[0], [0.5 / 24.0, 0.5 / 24.0]);
        assert_eq!(yolo_grid().len(), 8400);
    }

    #[test]
    fn rule_needs_hand_unless_phone_is_obvious() {
        let r = Rule::default();
        let phone = |s| Det {
            x0: 100.0,
            y0: 100.0,
            x1: 140.0,
            y1: 180.0,
            score: s,
        };
        let hand_near = Det {
            x0: 140.0,
            y0: 150.0,
            x1: 180.0,
            y1: 190.0,
            score: 0.9,
        };
        let hand_far = Det {
            x0: 400.0,
            y0: 400.0,
            x1: 440.0,
            y1: 440.0,
            score: 0.9,
        };
        assert!(decide(&[phone(0.40)], &[hand_near], &r));
        assert!(!decide(&[phone(0.40)], &[hand_far], &r));
        assert!(!decide(&[phone(0.40)], &[], &r));
        assert!(decide(&[phone(0.60)], &[], &r)); // eindeutig
        assert!(!decide(&[phone(0.20)], &[hand_near], &r)); // zu unsicher
        let loose = Rule {
            require_hand: false,
            ..r
        };
        assert!(decide(&[phone(0.40)], &[], &loose));
    }

    #[test]
    fn nms_keeps_best_of_overlapping() {
        let a = Det {
            x0: 0.0,
            y0: 0.0,
            x1: 10.0,
            y1: 10.0,
            score: 0.9,
        };
        let b = Det {
            x0: 1.0,
            y0: 1.0,
            x1: 11.0,
            y1: 11.0,
            score: 0.8,
        };
        let c = Det {
            x0: 50.0,
            y0: 50.0,
            x1: 60.0,
            y1: 60.0,
            score: 0.7,
        };
        assert_eq!(nms(vec![b, c, a], 0.5), vec![a, c]);
    }

    #[test]
    fn resize_matches_opencv_convention() {
        // 2x1 -> 4x1: OpenCV liefert [a, a*.75+b*.25, a*.25+b*.75, b]
        let img = Rgb {
            w: 2,
            h: 1,
            data: vec![0, 0, 0, 200, 100, 40],
        };
        let out = resize_bilinear(&img, 4, 1);
        let r: Vec<f32> = out.chunks(3).map(|p| p[0]).collect();
        assert_eq!(r, vec![0.0, 50.0, 150.0, 200.0]);
    }

    #[test]
    fn models_load_and_blank_frame_is_clean() {
        let mut d = Detector::new(Rule::default()).unwrap();
        let img = Rgb {
            w: 640,
            h: 480,
            data: vec![30; 640 * 480 * 3],
        };
        let f = d.process(&img).unwrap();
        assert!(!f.in_hand && f.phones.iter().all(|p| p.score < 0.35));
        assert!(d.detect_palms(&img, 0.5).unwrap().is_empty());
    }
}

#[cfg(test)]
mod env_tests {
    #[test]
    fn detector_can_be_created_again_and_in_parallel() {
        // Jede Fokus-Session baut einen neuen Detector: das muss beliebig oft klappen.
        let hs: Vec<_> = (0..3)
            .map(|_| std::thread::spawn(|| super::Detector::new(super::Rule::default()).is_ok()))
            .collect();
        assert!(hs.into_iter().all(|h| h.join().unwrap()));
        assert!(super::Detector::new(super::Rule::default()).is_ok());
    }
}
