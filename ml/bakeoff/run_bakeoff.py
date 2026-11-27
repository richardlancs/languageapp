"""Run one candidate phoneme recognizer over a benchmark manifest and write metrics.

Usage:
  python run_bakeoff.py --model facebook/wav2vec2-lv-60-espeak-cv-ft \
      --manifest data/speechocean762_test.jsonl --out runs/lv60_so762.json [--device cuda]

Manifest lines (JSONL): {"id", "wav", "canonical": [ARPAbet...], "actual": [ARPAbet...] | null,
"wrong": [bool per canonical phone] | null, "l1"}. Build them with build_manifests.py.
`actual` = human-annotated phone sequence (L2-ARCTIC, benchmark-v0); `wrong` = per-phone
human correct/wrong flags (speechocean762). PER is computed against `actual` when present,
otherwise against `canonical` only on utterances with no phone marked wrong.
"""
import argparse, json, statistics, time

import numpy as np
import soundfile as sf
import torch
from transformers import AutoModelForCTC, AutoProcessor

from metrics import mdd_binary, mdd_prf, per
from phone_map import NON_ENGLISH, to_arpabet_seq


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
    arpa = [p for x in out for p in to_arpabet_seq(x)]
    return arpa, arpa.count(NON_ENGLISH), ms, len(wav) / 16000


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--device", default="cuda" if torch.cuda.is_available() else "cpu")
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--limit", type=int, default=0, help="only the first N rows (0 = all)")
    a = ap.parse_args()

    processor = AutoProcessor.from_pretrained(a.model)
    model = AutoModelForCTC.from_pretrained(a.model).to(a.device).eval()
    rows = [json.loads(l) for l in open(a.manifest)]
    if a.limit:
        rows = rows[: a.limit]
    per_pairs, mdd_items, bin_items, lat, unmapped = [], [], [], [], 0
    by_l1 = {}
    torch.set_num_threads(a.threads)
    for i, r in enumerate(rows):
        wav, sr = sf.read(r["wav"], dtype="float32")
        assert sr == 16000, f"{r['wav']} is {sr} Hz; resample first"
        if wav.ndim > 1:
            wav = wav.mean(axis=1)
        hyp, miss, ms, dur = decode(model, processor, wav, a.device)
        unmapped += miss
        lat.append(ms / dur * 4.0)  # normalise to a 4 s clip, the latency-budget reference
        if r.get("actual"):
            ref = r["actual"]
            mdd_items.append((r["canonical"], r["actual"], hyp))
        elif r.get("wrong") is not None:
            bin_items.append((r["canonical"], r["wrong"], hyp))
            ref = r["canonical"] if not any(r["wrong"]) else None
        else:
            ref = r["canonical"]
        if ref:
            per_pairs.append((ref, hyp))
            by_l1.setdefault(r.get("l1", "unk"), []).append((ref, hyp))
        if i % 100 == 0:
            print(f"{i}/{len(rows)}", flush=True)
    res = {
        "model": a.model, "manifest": a.manifest, "device": a.device, "threads": a.threads, "n": len(rows),
        "per": per(per_pairs), "per_by_l1": {k: per(v) for k, v in by_l1.items()},
        "n_per": len(per_pairs),
        "mdd": mdd_prf(mdd_items) if mdd_items else None,
        "mdd_binary": mdd_binary(bin_items) if bin_items else None,
        "latency_ms_4s_p50": statistics.median(lat),
        "latency_ms_4s_p95": float(np.percentile(lat, 95)),
        "non_english_labels": unmapped,
        "params_m": sum(p.numel() for p in model.parameters()) / 1e6,
    }
    json.dump(res, open(a.out, "w"), indent=2)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
