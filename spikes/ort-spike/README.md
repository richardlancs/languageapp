# ort-spike (P0-ML-2, throwaway)

Compiled and run on 2026-11-27, Apple M5 Max CPU. It takes 135 ms for a 3.36 s clip; see `ml/reports/p0-bakeoff.md`.

```bash
# 1. export a model (needs the ml/bakeoff Python env and a ~1.3 GB download)
python ml/export/export_onnx.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out ml/models/lv60.onnx --int8
# 2. run
cd spikes/ort-spike && cargo run --release -- ../../ml/models/lv60.onnx sample.wav "θ ɪ ŋ k"
cargo test
```

Done when: under 300 ms inference on the target GPU for 4 s audio (`--features cuda`), and alignment boundaries within 40 ms of MFA on 20 test files. The latency target is met on CPU. The MFA boundary check is still pending.
