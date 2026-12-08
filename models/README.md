# Modelle

Beide aus dem OpenCV Model Zoo, Lizenz Apache-2.0 (siehe `../ref/*_LICENSE`). Sie werden beim Bauen in die exe eingebettet.

| Datei | Zweck | Eingabe |
|---|---|---|
| `object_detection_yolox_2022nov.onnx` | YOLOX-S (COCO), Klasse 67 = "cell phone" | 1×3×640×640, **BGR**, 0..255, Letterbox oben links, Rand 114 |
| `palm_detection_mediapipe_2023feb.onnx` | MediaPipe Handflächen | 1×192×192×3, RGB/255, Letterbox mittig, Rand schwarz |

In die exe kommen die `*.f16.onnx`-Varianten (Gewichte als float16, erzeugt mit `cargo run --release --example pack_models -- <ein.onnx> <aus.onnx> f16`).
Halbe Größe, beim Laden zurück in float32, auf allen 120 Testfotos identische Entscheidungen.

Hinweis: Die OpenCV-Demo füttert YOLOX mit RGB. Das Modell erwartet BGR; mit RGB erkennt es Handys deutlich schlechter.

Quellen: https://huggingface.co/opencv/object_detection_yolox und https://huggingface.co/opencv/palm_detection_mediapipe
