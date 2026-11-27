"""Run one candidate phoneme recognizer over a benchmark manifest and write metrics.

Usage:
  python run_bakeoff.py --model facebook/wav2vec2-lv-60-espeak-cv-ft \
      --manifest data/speechocean762_test.jsonl --out runs/lv60_so762.json [--device cuda]

Manifest lines (JSONL): {"id", "wav", "canonical": [ARPAbet...], "actual": [ARPAbet...] | null, "l1"}
`actual` is the human-annotated phone sequence (L2-ARCTIC / speechocean762 / benchmark-v0).
"""
import argparse, json, statistics, time

import numpy as np
import soundfile as sf
import torch
from transformers import AutoModelForCTC, AutoProcessor

from metrics import mdd_prf, per
from phone_map import to_arpabet


def decode(model, processor, wav, device):
    inputs = processor(wav, sampling_rate=16000, return_tensors="pt").input_values.to(device)
    t0 = time.perf_counter()
    with torch.inference_mode():
        logits = model(inputs).logits
    if device == "cuda":
        torch.cuda.synchronize()
    ms = (time.perf_counter() - t0) * 1000
    ids = logits.argmax(-1)[0].tolist()
    labels = processor.tokenizer.convert_ids_to_tokens(ids)
    out, prev = [], None
    for lab in labels:  # CTC collapse
        if lab != prev and lab not in (processor.tokenizer.pad_token, "|", "<s>", "</s>"):
            out.append(lab)
        prev = lab
    arpa = [to_arpabet(x) for x in out]
    return [a for a in arpa if a], sum(a is None for a in arpa), ms, len(wav) / 16000


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--device", default="cuda" if torch.cuda.is_available() else "cpu")
    a = ap.parse_args()

    processor = AutoProcessor.from_pretrained(a.model)
    model = AutoModelForCTC.from_pretrained(a.model).to(a.device).eval()
    rows = [json.loads(l) for l in open(a.manifest)]
    per_pairs, mdd_items, lat, unmapped = [], [], [], 0
    by_l1 = {}
    for r in rows:
        wav, sr = sf.read(r["wav"], dtype="float32")
        assert sr == 16000, f"{r['wav']} is {sr} Hz; resample first"
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        hyp, miss, ms, dur = decode(model, processor, wav, a.device)
        unmapped += miss
        lat.append(ms / dur * 4.0)  # normalise to a 4 s clip, the latency-budget reference
        ref = r["actual"] or r["canonical"]
        per_pairs.append((ref, hyp))
        by_l1.setdefault(r.get("l1", "unk"), []).append((ref, hyp))
        if r["actual"]:
            mdd_items.append((r["canonical"], r["actual"], hyp))
    res = {
        "model": a.model, "device": a.device, "n": len(rows),
        "per": per(per_pairs), "per_by_l1": {k: per(v) for k, v in by_l1.items()},
        "mdd": mdd_prf(mdd_items) if mdd_items else None,
        "latency_ms_4s_p50": statistics.median(lat),
        "latency_ms_4s_p95": float(np.percentile(lat, 95)),
        "unmapped_labels": unmapped,
        "params_m": sum(p.numel() for p in model.parameters()) / 1e6,
    }
    json.dump(res, open(a.out, "w"), indent=2)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
