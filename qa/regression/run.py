#!/usr/bin/env python3
"""Scoring regression: a fixed set of speechocean762 test utterances scored by the Rust `scoring` binary.

    CLEARSPEAK_ML_DIR=/path/to/ml python3 qa/regression/run.py            # check against thresholds.yaml
    CLEARSPEAK_ML_DIR=... python3 qa/regression/run.py --update-expected   # re-record expected numbers
    python3 qa/regression/run.py --select                                  # (re)write the utterance list

Without CLEARSPEAK_ML_DIR the model part is SKIPPED with a message (exit 0); CI runs only the
model-free parts (see qa/regression/README.md). Audio never lives in git: utterances.jsonl holds
ids, prompts, expected phones, human phone labels (`wrong`) and the last recorded model numbers.

Checks (all limits in thresholds.yaml, nothing hard-coded):
  * phone-level error-detection F1 / precision / recall and AUC against the so762 labels
  * per-utterance drift: |overall_0_100 - expected| and mean per-word score drift
  * no utterance fails to score
Env: SCORING_BIN (default target/release/scoring), MODEL_PATH, LEXICON_PATH, MDD_MODEL_PATH, WORKERS.
"""
import argparse
import json
import os
import pathlib
import random
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

import yaml

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
UTTS = HERE / "utterances.jsonl"
THRESH = HERE / "thresholds.yaml"
N_ERR, N_OK, SEED = 30, 30, 762


def ml_dir():
    d = os.environ.get("CLEARSPEAK_ML_DIR")
    return pathlib.Path(d) if d else None


def select(ml):
    """Fixed, seeded sample: N_ERR utterances with >=1 human-flagged phone, N_OK with none."""
    rows = [json.loads(l) for l in (ml / "data/so762_test.jsonl").read_text().splitlines()]
    scores = json.loads((ml / "data/speechocean762/resource/scores.json").read_text())
    rng = random.Random(SEED)
    err = [r for r in rows if any(r["wrong"])]
    ok = [r for r in rows if not any(r["wrong"])]
    pick = sorted(rng.sample(err, N_ERR) + rng.sample(ok, N_OK), key=lambda r: r["id"])
    out = []
    for r in pick:
        u = scores[r["id"]]
        words = [{"text": w["text"], "phones": w["phones"]} for w in u["words"]]
        flat = [p for w in words for p in w["phones"]]
        assert len(flat) == len(r["wrong"]), r["id"]
        out.append({"id": r["id"], "wav": f"data/speechocean762/WAVE/SPEAKER{r['speaker']}/{r['id']}.WAV",
                    "l1": r["l1"], "text": u["text"], "words": words, "wrong": r["wrong"]})
    UTTS.write_text("".join(json.dumps(o, separators=(",", ":")) + "\n" for o in out))
    print(f"wrote {len(out)} utterances to {UTTS}")


def score_one(u, ml, binary):
    cmd = [str(binary), "score", "--wav", str(ml / u["wav"]), "--text", u["text"], "--l1", u["l1"]]
    for w in u["words"]:
        cmd += ["--expect", f"{w['text']}={' '.join(w['phones'])}"]
    p = subprocess.run(cmd, capture_output=True, text=True, env=os.environ)
    if p.returncode != 0:
        return {"error": p.stderr.strip()[-300:]}
    r = json.loads(p.stdout)
    return {"overall": r["overall_0_100"], "words": [w["score_0_100"] for w in r["words"]],
            "phones": [(ph["error"] is not None, -ph["gop"]) for w in r["words"] for ph in w["phones"]],
            "model_version": r["model_version"]}


def auc(pos, neg):
    """Mann-Whitney AUC with ties counted half."""
    if not pos or not neg:
        return float("nan")
    ranked = sorted([(s, 1) for s in pos] + [(s, 0) for s in neg])
    rank_sum, i = 0.0, 0
    while i < len(ranked):
        j = i
        while j < len(ranked) and ranked[j][0] == ranked[i][0]:
            j += 1
        avg = (i + j + 1) / 2
        rank_sum += avg * sum(l for _, l in ranked[i:j])
        i = j
    return (rank_sum - len(pos) * (len(pos) + 1) / 2) / (len(pos) * len(neg))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--update-expected", action="store_true")
    ap.add_argument("--select", action="store_true")
    a = ap.parse_args()
    ml = ml_dir()
    if a.select:
        if not ml:
            sys.exit("--select needs CLEARSPEAK_ML_DIR")
        return select(ml)
    if not ml:
        print("SKIP scoring regression (model part): CLEARSPEAK_ML_DIR is not set. The 1.3 GB model is never in "
              "git or CI; run locally with CLEARSPEAK_ML_DIR=/path/to/ml. Model-free parity tests run via "
              "`cargo test -p clearspeak-speech -p clearspeak-mdd`.")
        return
    binary = pathlib.Path(os.environ.get("SCORING_BIN", ROOT / "target/release/scoring"))
    if not binary.exists():
        sys.exit(f"{binary} missing: cargo build --release -p clearspeak-scoring")
    os.environ.setdefault("MODEL_PATH", str(ml / "models/A.onnx"))
    os.environ.setdefault("LEXICON_PATH", str(ml / "data/cmudict.dict"))
    th = yaml.safe_load(THRESH.read_text())
    utts = [json.loads(l) for l in UTTS.read_text().splitlines()]
    with ThreadPoolExecutor(int(os.environ.get("WORKERS", "3"))) as ex:
        res = list(ex.map(lambda u: score_one(u, ml, binary), utts))

    failures = []
    tp = fp = fn = 0
    pos, neg = [], []
    for u, r in zip(utts, res):
        if "error" in r:
            failures.append(f"{u['id']}: scoring failed: {r['error']}")
            continue
        if len(r["phones"]) != len(u["wrong"]):
            failures.append(f"{u['id']}: {len(r['phones'])} scored phones vs {len(u['wrong'])} labels")
            continue
        for (pred, s), truth in zip(r["phones"], u["wrong"]):
            tp += pred and truth
            fp += pred and not truth
            fn += (not pred) and truth
            (pos if truth else neg).append(s)
    prec = tp / (tp + fp) if tp + fp else 0.0
    rec = tp / (tp + fn) if tp + fn else 0.0
    f1 = 2 * prec * rec / (prec + rec) if prec + rec else 0.0
    roc = auc(pos, neg)
    print(f"model {res[0].get('model_version')}: {len(utts)} utterances, {len(pos)+len(neg)} phones ({len(pos)} human-flagged)")
    print(f"phone error detection: F1={f1:.3f} precision={prec:.3f} recall={rec:.3f} AUC={roc:.3f}")

    if a.update_expected:
        for u, r in zip(utts, res):
            if "error" not in r:
                u["expected"] = {"overall": r["overall"], "words": r["words"]}
        UTTS.write_text("".join(json.dumps(u, separators=(",", ":")) + "\n" for u in utts))
        print(f"recorded expected numbers for {len(utts)} utterances; metrics above are the new baseline")
        return

    if f1 < th["phone_f1_min"]:
        failures.append(f"F1 {f1:.3f} < phone_f1_min {th['phone_f1_min']}")
    if prec < th["phone_precision_min"]:
        failures.append(f"precision {prec:.3f} < phone_precision_min {th['phone_precision_min']}")
    if rec < th["phone_recall_min"]:
        failures.append(f"recall {rec:.3f} < phone_recall_min {th['phone_recall_min']}")
    if roc < th["phone_auc_min"]:
        failures.append(f"AUC {roc:.3f} < phone_auc_min {th['phone_auc_min']}")
    drifts = []
    for u, r in zip(utts, res):
        e = u.get("expected")
        if "error" in r or not e:
            continue
        d = abs(r["overall"] - e["overall"])
        wd = sum(abs(x - y) for x, y in zip(r["words"], e["words"])) / max(len(e["words"]), 1)
        drifts.append(d)
        if d > th["overall_drift_max"]:
            failures.append(f"{u['id']}: overall {r['overall']} vs expected {e['overall']} (drift {d} > {th['overall_drift_max']})")
        if wd > th["word_drift_mean_max"]:
            failures.append(f"{u['id']}: mean word-score drift {wd:.1f} > {th['word_drift_mean_max']}")
    if drifts:
        print(f"overall drift vs expected: mean {sum(drifts)/len(drifts):.2f}, max {max(drifts)}")
    else:
        failures.append("utterances.jsonl has no expected numbers; run with --update-expected")
    for f in failures:
        print("FAIL:", f)
    print("PASS" if not failures else f"FAILED ({len(failures)})")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
