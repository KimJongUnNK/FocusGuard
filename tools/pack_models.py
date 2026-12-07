"""Modelle für die exe verkleinern. Große float32-Gewichte werden
  f16:  float16 (halbe Größe, auf 120 Testfotos identische Ergebnisse)  <- so eingebaut
  int8: int8 mit einer Skala pro Ausgabekanal (Viertel, aber 1/120 Grenzfälle kippen)

Die int8-Datei ist kein gültiges ONNX mehr. Focus Guard (src/detector.rs, unpack) rechnet beide
Varianten beim Laden zurück in float32, gerechnet wird also genau wie vorher.

python tools/pack_models.py models/x.onnx models/x.f16.onnx f16   (so in der exe)
python tools/pack_models.py models/x.onnx models/x.fg8.onnx int8  (kleiner, aber messbar ungenauer)
"""
import sys
import numpy as np
import onnx
from onnx import numpy_helper, TensorProto

MIN_ELEMS = 2048  # kleine Tensoren (Bias, Konstanten) bleiben exakt

src, dst = sys.argv[1], sys.argv[2]
mode = sys.argv[3] if len(sys.argv) > 3 else "int8"  # int8 | f16
m = onnx.load(src)
inits = m.graph.initializer
new, packed, saved = [], 0, 0
for t in inits:
    if t.data_type != TensorProto.FLOAT or np.prod(t.dims) < MIN_ELEMS or len(t.dims) < 2:
        new.append(t)
        continue
    w = numpy_helper.to_array(t).astype(np.float32)
    if mode == "f16":
        new.append(numpy_helper.from_array(w.astype(np.float16), t.name))
        packed += 1
        saved += w.nbytes // 2
        continue
    flat = w.reshape(w.shape[0], -1)
    scale = np.abs(flat).max(axis=1) / 127.0
    scale[scale == 0] = 1.0
    q = np.clip(np.round(flat / scale[:, None]), -127, 127).astype(np.int8).reshape(w.shape)
    qt = numpy_helper.from_array(q, t.name)
    st = numpy_helper.from_array(scale.astype(np.float32), t.name + "__fgscale")
    new += [qt, st]
    packed += 1
    saved += w.nbytes - q.nbytes - scale.nbytes
del m.graph.initializer[:]
m.graph.initializer.extend(new)
onnx.save(m, dst)
print(f"{dst}: {packed} Tensoren gepackt, {saved / 1e6:.1f} MB gespart")
