"""Candidate C: Allosaurus universal phone recognizer (GPL-3.0; evaluation only).
Same manifest format and metrics as run_bakeoff.py.
Usage: python run_allosaurus.py --manifest ../data/so762_test.jsonl --out ../runs/C_so762.json [--limit N]
"""
import argparse, json, statistics, tempfile, time

import numpy as np
import soundfile as sf
from allosaurus.app import read_recognizer

from metrics import mdd_binary, mdd_prf, per
from phone_map import NON_ENGLISH, to_arpabet_seq


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    rec = read_recognizer()
    rows = [json.loads(l) for l in open(a.manifest)]
    if a.limit:
        rows = rows[: a.limit]
    per_pairs, mdd_items, bin_items, lat, non_en = [], [], [], [], 0
    with tempfile.TemporaryDirectory() as tmp:
        for i, r in enumerate(rows):
            wav, sr = sf.read(r["wav"], dtype="float32")
            path = f"{tmp}/x.wav"
            sf.write(path, wav, sr)
            t0 = time.perf_counter()
            out = rec.recognize(path, lang_id="eng").split()
            ms = (time.perf_counter() - t0) * 1000
            lat.append(ms / (len(wav) / sr) * 4.0)
            hyp = [p for x in out for p in to_arpabet_seq(x)]
            non_en += hyp.count(NON_ENGLISH)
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
            if i % 100 == 0:
                print(f"{i}/{len(rows)}", flush=True)
    res = {"model": "allosaurus (eng inventory)", "manifest": a.manifest, "device": "cpu", "n": len(rows),
           "per": per(per_pairs), "n_per": len(per_pairs),
           "mdd": mdd_prf(mdd_items) if mdd_items else None,
           "mdd_binary": mdd_binary(bin_items) if bin_items else None,
           "latency_ms_4s_p50": statistics.median(lat), "latency_ms_4s_p95": float(np.percentile(lat, 95)),
           "non_english_labels": non_en}
    json.dump(res, open(a.out, "w"), indent=2)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
