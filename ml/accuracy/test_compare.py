"""Tests for compare.py on synthetic dumps. `pytest ml/accuracy/test_compare.py`, or without
pytest: `python ml/accuracy/test_compare.py`."""
import json
import math
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare  # noqa: E402


def make_set(n_speakers=12, clips_per=4, seed=0, wrong_share=0.2):
    """Manifest rows plus a dump whose verdicts equal the labels on 70% of phones."""
    rng = np.random.default_rng(seed)
    manifest, dump = [], []
    for s in range(n_speakers):
        for k in range(clips_per):
            cid = f"so762-{s:04d}{k:04d}"
            n = 6
            labels = []
            for _ in range(n):
                u = rng.random()
                labels.append("wrong" if u < wrong_share else ("accented" if u < 2 * wrong_share else "native"))
            words = [{"text": "w", "phones": ["AA"] * 3}, {"text": "x", "phones": ["AA"] * 3}]
            manifest.append({
                "id": cid, "source": "so762", "speaker": f"so762-{s:04d}", "rung": "moderate",
                "kind": "read", "expect": "matched", "words": words,
                "labels": [{"kind": "so762", "level": l} for l in labels],
            })
            pred = [l if rng.random() < 0.7 else rng.choice(["native", "accented", "wrong"]) for l in labels]
            dump.append(dump_row(manifest[-1], pred, overall=int(rng.integers(40, 100))))
    # Native speakers.
    for s in range(4):
        for k in range(3):
            cid = f"libri-{s}-{k}"
            words = [{"text": "w", "phones": ["AA"] * 4}]
            manifest.append({
                "id": cid, "source": "libri", "speaker": f"libri-{s}", "rung": "native", "kind": "read",
                "expect": "matched", "words": words, "labels": [{"kind": "native", "level": "native"}] * 4,
            })
            dump.append(dump_row(manifest[-1], ["native", "native", "native", "accented" if k == 0 else "native"],
                                 overall=95 if k else 70))
    return manifest, dump


def dump_row(m, pred, overall, status="matched"):
    i, words = 0, []
    for w in m["words"]:
        ps = []
        for _ in w["phones"]:
            ps.append({"expected": "AA", "level": pred[i], "confidence": 0.9,
                       "error": None if pred[i] != "wrong" else "substitution"})
            i += 1
        words.append({"text": w["text"], "phones": ps})
    return {"id": m["id"], "source": m["source"], "speaker": m["speaker"], "rung": m["rung"],
            "kind": m["kind"], "expect": m["expect"],
            "result": {"words": words, "overall_0_100": overall,
                       "utterance_check": {"status": status}}}


def metric(out, name):
    return next(r for r in out["metrics"] if r["metric"] == name)


def test_a_vs_a_is_zero_and_not_significant():
    man, dump = make_set()
    out = compare.compare(dump, dump, man, resamples=300, seed=1)
    for r in out["metrics"]:
        assert r["diff"] == 0, r
        lo, hi = r["ci95"]
        assert lo <= 0 <= hi and not r["significant"], r
    for v in out["mcnemar"].values():
        assert v["a_right_b_wrong"] == v["a_wrong_b_right"] == 0 and v["p_value"] == 1.0


def test_point_values_match_hand_counts():
    man, dump = make_set(seed=3)
    out = compare.compare(dump, dump, man, resamples=50)
    tp = fp = fn = 0
    for m, d in zip(man, dump):
        if m["source"] != "so762":
            continue
        preds = [p["level"] for w in d["result"]["words"] for p in w["phones"]]
        for lab, p in zip(m["labels"], preds):
            pos, fl = lab["level"] == "wrong", p == "wrong"
            tp += pos and fl
            fp += fl and not pos
            fn += pos and not fl
    assert math.isclose(metric(out, "so762 wrong recall")["a"], tp / (tp + fn))
    assert math.isclose(metric(out, "so762 wrong precision")["a"], tp / (tp + fp))
    # Native: one accented flag in 4 speakers x 3 clips x 4 phones; one clip in three below 80.
    assert math.isclose(metric(out, "native false flag, accented")["a"], 4 / 48)
    assert math.isclose(metric(out, "native clips < 80")["a"], 4 / 12)


def test_a_real_improvement_is_significant():
    man, a = make_set(seed=5)
    b = json.loads(json.dumps(a))
    for m, d in zip(man, b):  # B fixes every so762 phone
        if m["source"] == "so762":
            i = 0
            for w in d["result"]["words"]:
                for p in w["phones"]:
                    p["level"] = m["labels"][i]["level"]
                    i += 1
    out = compare.compare(a, b, man, resamples=500, seed=2)
    r = metric(out, "so762 wrong recall")
    assert r["b"] == 1.0 and r["diff"] > 0 and r["significant"] and r["ci95"][0] > 0
    mc = out["mcnemar"]["so762 wrong"]
    assert mc["a_right_b_wrong"] == 0 and mc["a_wrong_b_right"] > 0 and mc["p_value"] < 0.001
    # Native rows did not change.
    assert metric(out, "native clips < 80")["diff"] == 0


def test_bootstrap_is_seeded():
    man, a = make_set(seed=7)
    _, b = make_set(seed=8)
    o1 = compare.compare(a, b, man, resamples=200, seed=9)
    o2 = compare.compare(a, b, man, resamples=200, seed=9)
    assert o1["metrics"] == o2["metrics"]


def test_label_mismatch_and_off_target():
    man, dump = make_set(n_speakers=2, clips_per=1)
    d0 = json.loads(json.dumps(dump))
    d0[0]["result"]["words"][0]["phones"].pop()  # one phone short: left out of phone metrics
    neg = {"id": "neg-1", "source": "neg", "speaker": "synthetic-0", "rung": "negative", "kind": "gibberish",
           "expect": "off_target", "words": [{"text": "w", "phones": ["AA"]}], "labels": None}
    caught = dump_row(dict(neg, words=[{"text": "w", "phones": ["AA"]}]), ["native"], 0, status="off_target")
    out = compare.compare(d0 + [caught], dump + [dump_row(neg, ["native"], 80)], man + [neg], resamples=50)
    a_phones = out["meta"]["labelled_so762_phones"]["a"]
    assert a_phones < sum(len(m["labels"]) for m in man if m["source"] == "so762")
    r = metric(out, "off-target caught")
    assert r["a"] == 1.0 and r["b"] == 0.0


def test_scored_only_leaves_withheld_clips_out_of_score_metrics():
    man, a = make_set(seed=11)
    b = json.loads(json.dumps(a))
    # B withholds the second native clip of every native speaker (scored 95 by A).
    withheld = {d["id"] for d in b if d["source"] == "libri" and d["id"].endswith("-1")}
    for d in b:
        if d["id"] in withheld:
            d["result"] = {"words": [], "overall_0_100": 0, "utterance_check": {"status": "no_speech"}}
    full = compare.compare(a, b, man, resamples=200, seed=3)
    so = compare.compare(a, b, man, resamples=200, seed=3, scored_only=True)
    # Default (scorecard): withheld clips count as 0, so B has more native clips below 80.
    assert metric(full, "native clips < 80")["b"] > metric(full, "native clips < 80")["a"]
    # Scored-only: the same clips on both sides, and B scores them as A does.
    r = metric(so, "native clips < 80")
    assert r["a"] == r["b"] and r["diff"] == 0 and not r["significant"]
    assert so["meta"]["scored_on_both_sides"] == len(a) - len(withheld)
    # The no-score share is reported either way.
    ns = metric(full, "no score (retry outcome)")
    n_read = len(a)
    assert ns["a"] == 0 and math.isclose(ns["b"], len(withheld) / n_read)
    assert metric(so, "no score (retry outcome)")["b"] == ns["b"]
    # Phone metrics do not depend on the flag.
    assert metric(full, "so762 wrong recall") == metric(so, "so762 wrong recall")


def test_weighted_median_matches_numpy():
    rng = np.random.default_rng(0)
    v = rng.integers(0, 100, size=15).astype(float)
    w = rng.integers(0, 4, size=(40, 15))
    got = compare.weighted_medians(v, w)
    for r in range(40):
        exp = np.repeat(v, w[r])
        assert (math.isnan(got[r]) and exp.size == 0) or got[r] == np.median(exp)


if __name__ == "__main__":
    tests = [f for n, f in sorted(globals().items()) if n.startswith("test_") and callable(f)]
    for t in tests:
        t()
        print(f"ok  {t.__name__}")
    print(f"{len(tests)} passed")
