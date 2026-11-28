#!/usr/bin/env python3
"""Fit the P2-ML-1 prosody model on speechocean762 *train* rows dumped by the Rust scorer.

    scoring prosody-eval --split train --dump train.jsonl        # Rust: features per syllable
    python ml/prosody/fit_stress.py --train train.jsonl --out ml/prosody/model/prosody-v1.json

Lexical stress: a conditional-logit model over the syllables of each polysyllabic word.
    s_i = w . f_i                    (f_i = Rust feature vector, relative to the word mean)
    P(i) = softmax(s + b * [i == expected])
The annotator label (scores.json words[].stress: 10 = placed correctly, 5 = misplaced) says whether
the learner stressed the expected syllable, so the likelihood of a word is P(expected) if the label is
10 and 1 - P(expected) if it is 5. We maximise it with an L2 penalty on w (not on b). The weights are
chosen with 5-fold cross-validation over the penalty on train only; the test split is never read here.

Rhythm: mean vocalic interval per stress class (primary, secondary, unstressed full, reduced), not
before a pause, over train utterances with an expert prosody score >= 8; `pause_factor` is the ratio of
the before-pause mean to the not-before-pause mean (all classes pooled); `scale` puts the median nPVI
distance of those utterances at a rhythm score of 80.
"""
import argparse
import json
import math

import numpy as np
from scipy.optimize import minimize

FEATURES = [
    "log_nucleus_ms",
    "log_syllable_ms",
    "energy_mean_db/10",
    "energy_max_db/10",
    "f0_mean_st/3",
    "f0_max_st/3",
    "f0_range_st/3",
    "voiced_frac",
    "final_before_pause",
    "gop/5",
]


def load(path):
    return [json.loads(line) for line in open(path)]


def words_of(rows):
    out = []
    for r in rows:
        for w in r["words"]:
            if w["label"] not in (10.0, 5.0):
                continue
            out.append((np.array(w["features"], dtype=np.float64), w["expected"], w["label"] == 10.0, r["utt"]))
    return out


def nll(theta, words, lam):
    w, b = theta[:-1], theta[-1]
    total = 0.0
    gw = np.zeros_like(w)
    gb = 0.0
    for X, e, y, _ in words:
        z = X @ w
        z[e] += b
        z -= z.max()
        p = np.exp(z)
        p /= p.sum()
        pe = min(max(p[e], 1e-9), 1 - 1e-9)
        # d log P(e) / d z = onehot(e) - p
        dz = -p.copy()
        dz[e] += 1.0
        if y:
            total -= math.log(pe)
            g = -dz
        else:
            total -= math.log(1 - pe)
            # d log(1 - pe)/dz = -pe/(1-pe) * dz
            g = (pe / (1 - pe)) * dz
        gw += X.T @ g
        gb += g[e]
    total += lam * float(w @ w)
    gw += 2 * lam * w
    return total, np.concatenate([gw, [gb]])


def fit(words, lam, init=None):
    theta0 = np.zeros(len(FEATURES) + 1) if init is None else init
    res = minimize(nll, theta0, args=(words, lam), jac=True, method="L-BFGS-B")
    return res.x


def evaluate(theta, words):
    w, b = theta[:-1], theta[-1]
    agree = 0
    acoustic_ok = 0
    n_correct = 0
    ll = 0.0
    for X, e, y, _ in words:
        s = X @ w
        z = s.copy()
        z[e] += b
        p = np.exp(z - z.max())
        p /= p.sum()
        flagged = int(np.argmax(p)) != e
        agree += flagged == (not y)
        if y:
            n_correct += 1
            acoustic_ok += int(np.argmax(s)) == e
        pe = min(max(p[e], 1e-9), 1 - 1e-9)
        ll += math.log(pe) if y else math.log(1 - pe)
    return {
        "placement_accuracy": agree / len(words),
        "acoustic_placement_accuracy": acoustic_ok / max(n_correct, 1),
        "mean_log_lik": ll / len(words),
    }


def cv(words, lam, k=5, seed=0):
    # Split by utterance so one speaker's words do not straddle folds within an utterance.
    utts = sorted({u for *_, u in words})
    rng = np.random.default_rng(seed)
    rng.shuffle(utts)
    fold = {u: i % k for i, u in enumerate(utts)}
    scores = []
    for f in range(k):
        tr = [x for x in words if fold[x[3]] != f]
        va = [x for x in words if fold[x[3]] == f]
        theta = fit(tr, lam)
        scores.append(evaluate(theta, va))
    return {key: float(np.mean([s[key] for s in scores])) for key in scores[0]}


def npvi(groups):
    s, n = 0.0, 0
    for g in groups:
        for a, b in zip(g, g[1:]):
            m = (a + b) / 2
            s += abs(a - b) / m if m > 0 else 0.0
            n += 1
    return 100 * s / n if n else None


def fit_rhythm(rows):
    good = [r for r in rows if r["prosodic"] >= 8]
    by = {0: [], 1: [], 2: [], 3: []}
    final, nonfinal = [], []
    for r in good:
        for gi, (g, c) in enumerate(zip(r["intervals"], r["classes"])):
            for i, (d, k) in enumerate(zip(g, c)):
                last = i == len(g) - 1
                (final if last else nonfinal).append(d)
                if not last:
                    by[k].append(d)
    mean = {k: float(np.mean(v)) if v else 100.0 for k, v in by.items()}
    pause_factor = float(np.mean(final) / np.mean(nonfinal))
    durs = {"primary": mean[1], "secondary": mean[2] if by[2] else mean[1], "unstressed": mean[0], "reduced": mean[3]}

    def predict(r):
        cls = {1: durs["primary"], 2: durs["secondary"], 0: durs["unstressed"], 3: durs["reduced"]}
        return [[cls[k] * (pause_factor if i == len(c) - 1 else 1.0) for i, k in enumerate(c)] for c in r["classes"]]

    dists = []
    for r in good:
        l, ref = npvi(r["intervals"]), npvi(predict(r))
        if l is not None and ref is not None:
            dists.append(abs(l - ref))
    scale = float(np.median(dists) / -math.log(0.8))
    return {"nucleus_ms": durs, "pause_factor": pause_factor, "scale": scale}, predict


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--train", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--version", default="prosody-p2-v1")
    a = ap.parse_args()
    rows = load(a.train)
    words = words_of(rows)
    n_wrong = sum(1 for *_, y, _u in [(x[0], x[1], x[2], x[3]) for x in words] if not y)
    print(f"train: {len(rows)} utterances, {len(words)} polysyllabic words, {n_wrong} labelled misplaced")
    best = None
    for lam in [0.1, 1.0, 10.0, 100.0]:
        m = cv(words, lam)
        print(f"lambda={lam:<6} cv {m}")
        if best is None or m["mean_log_lik"] > best[1]["mean_log_lik"]:
            best = (lam, m)
    lam = best[0]
    theta = fit(words, lam)
    print(f"chosen lambda={lam}; train fit {evaluate(theta, words)}")
    print("weights:", dict(zip(FEATURES, np.round(theta[:-1], 3))), "prior_logit:", round(float(theta[-1]), 3))
    rhythm, _ = fit_rhythm(rows)
    print("rhythm:", rhythm)
    model = {
        "version": a.version,
        "stress": {
            "features": FEATURES,
            "weights": [round(float(v), 5) for v in theta[:-1]],
            "prior_logit": round(float(theta[-1]), 5),
        },
        "rhythm": {
            "nucleus_ms": {k: round(v, 2) for k, v in rhythm["nucleus_ms"].items()},
            "pause_factor": round(rhythm["pause_factor"], 4),
            "scale": round(rhythm["scale"], 3),
        },
        "intonation": {"r_floor": 0.0, "r_ceiling": 0.8, "min_frames": 20},
        "fit": {
            "data": "speechocean762 train (2500 utterances), features from the Rust scorer",
            "lambda": lam,
            "cv": best[1],
            "train_words": len(words),
            "train_misplaced": n_wrong,
        },
    }
    with open(a.out, "w") as f:
        json.dump(model, f, indent=2)
        f.write("\n")
    print("wrote", a.out)


if __name__ == "__main__":
    main()
