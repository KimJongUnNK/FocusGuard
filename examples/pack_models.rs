//! Modelle für die exe verkleinern. Große float32-Gewichte werden
//!   f16:  float16 (halbe Größe, auf 120 Testfotos identische Ergebnisse)  <- so eingebaut
//!   int8: int8 mit einer Skala pro Ausgabekanal (Viertel, aber 1/120 Grenzfälle kippen)
//!
//! Die int8-Datei ist kein gültiges ONNX mehr. Focus Guard (src/detector.rs, unpack) rechnet beide
//! Varianten beim Laden zurück in float32, gerechnet wird also genau wie vorher.
//!
//!   cargo run --release --example pack_models -- models/x.onnx models/x.f16.onnx f16
//!   cargo run --release --example pack_models -- models/x.onnx models/x.fg8.onnx int8

use prost::Message;
use tract_onnx::pb::tensor_proto::DataType;
use tract_onnx::pb::TensorProto;
use tract_onnx::prelude::{f16, Framework};

/// Kleine Tensoren (Bias, Konstanten) bleiben exakt.
const MIN_ELEMS: usize = 2048;

fn floats(t: &TensorProto) -> Vec<f32> {
    if t.float_data.is_empty() {
        t.raw_data
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    } else {
        t.float_data.clone()
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (src, dst) = match (args.first(), args.get(1)) {
        (Some(s), Some(d)) => (s, d),
        _ => anyhow::bail!("Aufruf: pack_models <eingabe.onnx> <ausgabe.onnx> [f16|int8]"),
    };
    let mode = args.get(2).map(String::as_str).unwrap_or("f16");
    anyhow::ensure!(matches!(mode, "f16" | "int8"), "Modus f16 oder int8");

    let mut proto = tract_onnx::onnx()
        .proto_model_for_read(&mut std::fs::File::open(src)?)
        .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    let g = proto
        .graph
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("Modell ohne Graph"))?;
    let (mut packed, mut saved) = (0usize, 0usize);
    let mut out = Vec::with_capacity(g.initializer.len());
    for mut t in std::mem::take(&mut g.initializer) {
        let elems: usize = t.dims.iter().product::<i64>().max(0) as usize;
        if t.data_type != DataType::Float as i32 || t.dims.len() < 2 || elems < MIN_ELEMS {
            out.push(t);
            continue;
        }
        let w = floats(&t);
        anyhow::ensure!(w.len() == elems, "{}: Datenlänge passt nicht", t.name);
        t.float_data.clear();
        packed += 1;
        if mode == "f16" {
            t.raw_data = w
                .iter()
                .flat_map(|v| f16::from_f32(*v).to_le_bytes())
                .collect();
            t.data_type = DataType::Float16 as i32;
            saved += elems * 2;
            out.push(t);
            continue;
        }
        // int8: symmetrisch, eine Skala pro Ausgabekanal (erste Dimension)
        let rows = t.dims[0] as usize;
        let per = elems / rows;
        let scales: Vec<f32> = w
            .chunks(per)
            .map(|r| {
                let s = r.iter().fold(0f32, |m, v| m.max(v.abs())) / 127.0;
                if s > 0.0 {
                    s
                } else {
                    1.0
                }
            })
            .collect();
        t.raw_data = w
            .iter()
            .enumerate()
            .map(|(i, v)| (v / scales[i / per]).round().clamp(-127.0, 127.0) as i8 as u8)
            .collect();
        t.data_type = DataType::Int8 as i32;
        let scale = TensorProto {
            name: format!("{}__fgscale", t.name),
            dims: vec![rows as i64],
            data_type: DataType::Float as i32,
            raw_data: scales.iter().flat_map(|s| s.to_le_bytes()).collect(),
            ..Default::default()
        };
        saved += elems * 3 - rows * 4;
        out.push(t);
        out.push(scale);
    }
    g.initializer = out;
    std::fs::write(dst, proto.encode_to_vec())?;
    println!(
        "{dst}: {packed} Tensoren gepackt, {:.1} MB gespart",
        saved as f64 / 1e6
    );
    Ok(())
}
