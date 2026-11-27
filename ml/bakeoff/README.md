# Bake-off harness (P0-ML-1)

The results and the decision are in `ml/reports/p0-bakeoff.md`. Weights, data and run outputs are gitignored.

```bash
cd ml && uv venv --python 3.12 .venv312 && uv pip install --python .venv312/bin/python -r bakeoff/requirements.txt allosaurus
# data: speechocean762 (openslr.org/101), LibriSpeech test-clean (openslr.org/12), cmudict.dict -> ml/data/
cd bakeoff
../.venv312/bin/python phone_map.py && ../.venv312/bin/python metrics.py        # unit checks
../.venv312/bin/python build_manifests.py --data ../data                          # so762_test.jsonl, libri_test_clean.jsonl
../.venv312/bin/python run_bakeoff.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --manifest ../data/so762_test.jsonl --out ../runs/A_so762.json
../.venv312/bin/python run_allosaurus.py --manifest ../data/so762_test.jsonl --out ../runs/C_so762.json
../.venv312/bin/python gop_eval.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out ../runs/A_gop.json   # product-style detection
../.venv312/bin/python ../export/export_onnx.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out ../models/A.onnx --int8
../.venv312/bin/python onnx_latency.py --onnx ../models/A.onnx --model facebook/wav2vec2-lv-60-espeak-cv-ft --wav <a 16 kHz wav> --out ../runs/A_onnx.json
```

`ml/runs/queue.sh` and `queue2.sh` are the exact sequences that produced the report. They are not committed.
