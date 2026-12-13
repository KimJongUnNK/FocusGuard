//! Entwickler-Werkzeug: Fehlalarm-Lernen auf einem Foto-Ordner prüfen (State-Farm-Namen: c1..c4 = Handy).
use focus_guard::detector::{decide, load_rgb, Detector, Rgb, Rule};
use focus_guard::learn::{signature, Memory};

fn shifted(img: &Rgb, dx: usize, bright: f32) -> Rgb {
    let mut d = vec![0u8; img.data.len()];
    for y in 0..img.h {
        for x in 0..img.w {
            let sx = (x + dx).min(img.w - 1);
            for c in 0..3 {
                d[(y * img.w + x) * 3 + c] =
                    (img.data[(y * img.w + sx) * 3 + c] as f32 * bright).min(255.0) as u8;
            }
        }
    }
    Rgb {
        w: img.w,
        h: img.h,
        data: d,
    }
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).expect("Ordner");
    let rule = Rule::default();
    let mut det = Detector::new(rule)?;
    let mut files: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    files.sort();
    let phone_class = |n: &str| {
        ["_c1_", "_c2_", "_c3_", "_c4_"]
            .iter()
            .any(|c| n.contains(c))
    };
    let mut imgs = Vec::new();
    for f in &files {
        let n = f.file_name().unwrap().to_string_lossy().to_string();
        let img = load_rgb(&std::fs::read(f)?)?;
        let phones = det.detect_phones(&img, 0.1)?;
        let palms = det.detect_palms(&img, 0.5)?;
        imgs.push((n, img, phones, palms));
    }
    let hit = |mem: &Memory,
               img: &Rgb,
               phones: &[focus_guard::detector::Det],
               palms: &[focus_guard::detector::Det]| {
        let kept: Vec<_> = phones
            .iter()
            .copied()
            .filter(|p| p.score < rule.phone_score || !mem.known(&signature(img, p)))
            .collect();
        decide(&kept, palms, &rule)
    };
    let empty = Memory::default();
    let base_pos = imgs
        .iter()
        .filter(|i| phone_class(&i.0) && hit(&empty, &i.1, &i.2, &i.3))
        .count();
    let fps: Vec<_> = imgs
        .iter()
        .filter(|i| !phone_class(&i.0) && hit(&empty, &i.1, &i.2, &i.3))
        .collect();
    println!(
        "ohne Lernen: Handy erkannt {base_pos}/{}, Fehlalarme {}",
        imgs.iter().filter(|i| phone_class(&i.0)).count(),
        fps.len()
    );
    // Jeden Treffer eines Bildes als "Fehlalarm" lernen und schauen, was danach passiert
    // (schlimmster Fall: man lernt ein ECHTES Handy-Bild, wie viele andere Handys verschwinden dann?)
    let mut worst = 0;
    for (n, img, phones, palms) in &imgs {
        if !hit(&empty, img, phones, palms) {
            continue;
        }
        let mut mem = Memory::default();
        mem.items = phones
            .iter()
            .filter(|p| p.score >= rule.phone_score)
            .map(|p| signature(img, p))
            .collect();
        let same = hit(&mem, img, phones, palms);
        let moved = shifted(img, 6, 1.12);
        let mp = det.detect_phones(&moved, 0.1)?;
        let ma = det.detect_palms(&moved, 0.5)?;
        let next_frame = hit(&mem, &moved, &mp, &ma);
        let lost = imgs
            .iter()
            .filter(|i| {
                &i.0 != n
                    && phone_class(&i.0)
                    && hit(&empty, &i.1, &i.2, &i.3)
                    && !hit(&mem, &i.1, &i.2, &i.3)
            })
            .count();
        worst = worst.max(lost);
        println!("{n}: gleiches Bild {} | nächstes Bild (6px, heller) {} | andere Handy-Bilder verloren: {lost}",
            if same { "ALARM" } else { "still" }, if next_frame { "ALARM" } else { "still" });
    }
    println!("schlimmster Verlust anderer Handy-Treffer nach 1 gelerntem Bild: {worst}");
    Ok(())
}
