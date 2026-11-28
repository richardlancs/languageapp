#!/usr/bin/env python3
"""Evaluate the P2-ML-1 stress verdicts from a Rust `scoring prosody-eval --dump` file.

    python ml/prosody/eval_stress.py --rows test.jsonl [--so762 <speechocean762 dir>]
    python ml/prosody/eval_stress.py --rows test.jsonl --labels qa/benchmark/stress/labels.jsonl \
        --items qa/benchmark/stress/items.jsonl

Without --labels the annotator proxy is speechocean762's word stress score (10 = correct placement,
5 = misplaced). The rows already carry the Rust verdicts (`detected`, `expected`), so this script checks
the Rust numbers independently and adds:
  * inter-annotator agreement on the same words (scores-detail.json has the 5 experts' scores): each
    expert against the majority of the other four, the ceiling for any system judged by this label;
  * accuracy by syllable count and at the UI confidence threshold (0.5).
With --labels (human stress-v0 labels, qa/benchmark/stress/labels.schema.json) it scores the verdicts
against the adjudicated majority syllable instead.
"""
import argparse
import collections
import json
import os


def load_rows(path):
    rows = [json.loads(line) for line in open(path)]
    words = []
    for r in rows:
        for w in r["words"]:
            words.append({**w, "utt": r["utt"]})
    return rows, words


def summary(words, wrong_of):
    n = len(words)
    wrong = [wrong_of(w) for w in words]
    flagged = [w["detected"] != w["expected"] for w in words]
    agree = sum(f == x for f, x in zip(flagged, wrong))
    tp = sum(f and x for f, x in zip(flagged, wrong))
    fp = sum(f and not x for f, x in zip(flagged, wrong))
    nw = sum(wrong)
    rec_w = tp / nw if nw else 0.0
    rec_c = (n - nw - fp) / (n - nw) if n - nw else 0.0
    return {
        "words": n,
        "misplaced": nw,
        "placement_accuracy": agree / n if n else 0.0,
        "base_rate": (n - nw) / n if n else 0.0,
        "balanced_accuracy": (rec_w + rec_c) / 2,
        "misplaced_recall": rec_w,
        "misplaced_precision": tp / (tp + fp) if tp + fp else 0.0,
    }


def annotator_agreement(so762, words):
    detail = json.load(open(os.path.join(so762, "resource/scores-detail.json")))
    agree = total = 0
    for w in words:
        per = detail[w["utt"]]["words"][w["word"]]["stress"]
        for i, s in enumerate(per):
            others = [v for j, v in enumerate(per) if j != i]
            maj_wrong = sum(v < 10 for v in others) * 2 > len(others)
            agree += (s < 10) == maj_wrong
            total += 1
    return agree / total if total else 0.0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True)
    ap.add_argument("--so762")
    ap.add_argument("--labels")
    ap.add_argument("--items")
    a = ap.parse_args()
    rows, words = load_rows(a.rows)
    out = {}
    if a.labels:
        items = {d["id"]: d for d in map(json.loads, open(a.items))}
        votes = collections.defaultdict(list)
        for d in map(json.loads, open(a.labels)):
            votes[d["item_id"]].append(d["stressed_syllable"])
        by_key = {(w["utt"], w["word"]): w for w in words}
        judged = []
        for iid, v in votes.items():
            it = items[iid]
            c = collections.Counter(v).most_common()
            if not c or c[0][0] is None or (len(c) > 1 and c[0][1] == c[1][1]):
                continue
            src = it["source"]
            w = by_key.get((src.get("utterance_id"), src.get("word_index")))
            if w is not None:
                judged.append({**w, "human": c[0][0]})
        out["human"] = summary(judged, lambda w: w["human"] != w["expected"])
        out["human"]["detected_equals_human"] = (
            sum(w["detected"] == w["human"] for w in judged) / len(judged) if judged else 0.0
        )
    else:
        labelled = [w for w in words if w["label"] in (10.0, 5.0)]
        wrong_of = lambda w: w["label"] == 5.0
        out["all"] = summary(labelled, wrong_of)
        out["two_syllables"] = summary([w for w in labelled if len(w["stress"]) == 2], wrong_of)
        out["three_plus"] = summary([w for w in labelled if len(w["stress"]) >= 3], wrong_of)
        shown = [w for w in labelled if w["confidence"] >= 0.5]
        out["shown_at_confidence_0.5"] = {**summary(shown, wrong_of), "coverage": len(shown) / max(len(labelled), 1)}
        correct = [w for w in labelled if not wrong_of(w)]
        out["acoustic_placement_accuracy"] = sum(w["acoustic"] == w["expected"] for w in correct) / max(len(correct), 1)
        if a.so762:
            out["annotator_vs_other_annotators"] = annotator_agreement(a.so762, labelled)
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
