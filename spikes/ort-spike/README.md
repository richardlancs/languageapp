# ort-spike (P0-ML-2, throwaway)

Not compiled yet: the dev Mac has no Rust toolchain.

```bash
# 1. export a model (needs the ml/bakeoff Python env and a ~1.3 GB download)
python ml/export/export_onnx.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out ml/models/lv60.onnx --int8
# 2. run
cd spikes/ort-spike && cargo run --release -- ../../ml/models/lv60.onnx sample.wav "θ ɪ ŋ k"
cargo test
```

Done when: under 300 ms inference on the target GPU for 4 s audio (`--features cuda`), and alignment boundaries within 40 ms of MFA on 20 test files. Both are pending.
