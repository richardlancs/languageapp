# Bake-off harness (P0-ML-1)

Install and download only after approval. See the table at the end of `ml/reports/p0-bakeoff.md`.

```bash
cd ml && python3 -m venv .venv && . .venv/bin/activate && pip install -r bakeoff/requirements.txt
# Unit checks; these need no torch:
python bakeoff/phone_map.py && python bakeoff/metrics.py
# Build manifests (JSONL: id, wav, canonical, actual, l1) under ml/data/ from speechocean762 / L2-ARCTIC, then:
cd bakeoff
python run_bakeoff.py --model facebook/wav2vec2-lv-60-espeak-cv-ft  --manifest ../data/l2arctic_test.jsonl --out ../runs/A_l2arctic.json
python run_bakeoff.py --model facebook/wav2vec2-xlsr-53-espeak-cv-ft --manifest ../data/l2arctic_test.jsonl --out ../runs/B_l2arctic.json
```

The manifest builders for each corpus come next, once the corpora are downloaded and their file layout has been checked. Weights, data and runs are gitignored.
