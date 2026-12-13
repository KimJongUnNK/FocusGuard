//! Entwickler-Werkzeug: Erkennung auf einem Foto-Ordner laufen lassen, JSON auf stdout.
//! cargo run --release --example eval -- <ordner>
use focus_guard::detector::{load_rgb, Detector, Rule};

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).expect("Ordner angeben");
    let mut d = Detector::new(Rule::default())?;
    let mut files: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    files.sort();
    let mut out = serde_json::Map::new();
    let mut ms = 0.0;
    for f in &files {
        let img = load_rgb(&std::fs::read(f)?)?;
        let t = std::time::Instant::now();
        let phones = d.detect_phones(&img, 0.1)?;
        ms += t.elapsed().as_secs_f64() * 1000.0;
        let palms = d.detect_palms(&img, 0.5)?;
        let full = d.process(&img)?;
        let j = |v: &[focus_guard::detector::Det]| -> Vec<[f32; 5]> {
            v.iter()
                .map(|p| [p.x0, p.y0, p.x1, p.y1, p.score])
                .collect()
        };
        out.insert(
            format!("photos/{}", f.file_name().unwrap().to_string_lossy()),
            serde_json::json!({"phones": j(&phones), "palms": j(&palms), "in_hand": full.in_hand}),
        );
    }
    eprintln!("yolox ms/img: {:.1}", ms / files.len() as f64);
    println!("{}", serde_json::Value::Object(out));
    Ok(())
}
