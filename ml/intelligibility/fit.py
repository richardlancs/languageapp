"""P3-ML-2: fit, calibrate, evaluate and export the intelligibility model.

Inputs are produced by the Rust pipeline (see README.md):
  out/res_{train,test}_*.jsonl   ScoringResult per so762 utterance (so762_dump example)
  out/feat_{train,test}.jsonl    IntelligibilityFeatures per utterance (so762_features example)

Protocol (docs/phase3-plan.md, interface 5):
  * target: sentence `total` (0-10) x 10; `accuracy` x 10 is reported as a secondary target;
  * everything is fitted on the so762 train split only; 5 speaker folds (GroupKFold) choose the ridge
    penalty and give out-of-fold (OOF) raw scores; isotonic calibration is fitted on those OOF scores
    (a held-out part of train for every row); the final additive model is refit on all of train;
  * the official test split is used once, for the report numbers.

The additive model: 8 scaled inputs (crates/intelligibility `inputs`) + hinge terms at train quantiles,
solved as sign-constrained ridge (bounded least squares), so the score never drops when a pronunciation
feature improves.
"""

from __future__ import annotations

import argparse
import glob
import json
import math
import os
from collections import defaultdict

import numpy as np
from scipy.optimize import lsq_linear
from scipy.stats import pearsonr, spearmanr
from sklearn.isotonic import IsotonicRegression
from sklearn.model_selection import GroupKFold

HERE = os.path.dirname(os.path.abspath(__file__))
SO762 = os.path.join(os.environ.get("CLEARSPEAK_ML_DIR", "ml"), "data", "speechocean762")
FEATURES = ["phone_accuracy", "weighted_error_load", "word_accuracy", "stress_accuracy", "prosody",
            "speech_rate", "pause_ratio", "snr"]
# Sign constraint per input: +1 = non-decreasing, -1 = non-increasing, 0 = free.
SIGN = {"phone_accuracy": 1, "weighted_error_load": -1, "word_accuracy": 1, "stress_accuracy": 1,
        "prosody": 1, "speech_rate": 0, "pause_ratio": -1, "snr": 0}
HINGE_Q = (0.25, 0.5, 0.75)
ALPHAS = (0.01, 0.1, 1.0, 3.0, 10.0, 30.0, 100.0)
VERSION = "intel-v0.1.0-so762"


def f32(x):
    return np.float32(x)


def load_labels():
    scores = json.load(open(os.path.join(SO762, "resource/scores.json")))
    spk, age = {}, {}
    for split in ("train", "test"):
        for line in open(os.path.join(SO762, split, "utt2spk")):
            u, s = line.split()
            spk[u] = s
        for line in open(os.path.join(SO762, split, "spk2age")):
            s, a = line.split()
            age[s] = int(a)
    return scores, spk, age


def load_features(path):
    rows = []
    for line in open(path):
        v = json.loads(line)
        rows.append((v["utt"], v["features"]))
    return rows


def inputs(feat, imp, rng=None):
    """Mirror of `IntelligibilityModel::inputs` (float32)."""
    def opt(k, default):
        v = feat.get(k)
        if v is None:
            v = imp.get(k)
        return f32(default if v is None else v)

    x = np.array([
        f32(feat["phone_accuracy"]),
        f32(feat["weighted_error_load"]),
        f32(feat["word_accuracy"]),
        opt("stress_accuracy", feat["phone_accuracy"]),
        opt("prosody_0_100", 70.0) / f32(100.0),
        opt("speech_rate_wpm", 120.0) / f32(100.0),
        opt("pause_ratio", 0.2),
        f32(feat["snr_db"]) / f32(10.0),
    ], dtype=np.float32)
    if rng is not None:
        lo, hi = rng[:, 0], rng[:, 1]
        x = np.where(np.isfinite(x), np.clip(x, lo, hi), lo).astype(np.float32)
    return x


def design(X, hinges):
    cols = [X]
    for j, knot, sign in hinges:
        cols.append(np.maximum(0.0, sign * (X[:, j] - knot))[:, None])
    return np.hstack(cols).astype(np.float64)


def bounds_for(hinges):
    lo, hi = [], []
    for name in FEATURES:
        s = SIGN[name]
        lo.append(0.0 if s > 0 else -np.inf)
        hi.append(0.0 if s < 0 else np.inf)
    for j, _, sign in hinges:
        s = SIGN[FEATURES[j]] * sign
        lo.append(0.0 if s > 0 else -np.inf)
        hi.append(0.0 if s < 0 else np.inf)
    return np.array(lo), np.array(hi)


def fit_ridge(A, y, alpha, lo, hi):
    """min ||[1 A] b - y||^2 + alpha ||b_A||^2 (standardised columns), b within bounds."""
    mu, sd = A.mean(0), A.std(0)
    sd[sd == 0] = 1.0
    Z = (A - mu) / sd
    M = np.vstack([np.hstack([np.ones((len(Z), 1)), Z]),
                   np.hstack([np.zeros((Z.shape[1], 1)), math.sqrt(alpha) * np.eye(Z.shape[1])])])
    t = np.concatenate([y, np.zeros(Z.shape[1])])
    res = lsq_linear(M, t, bounds=(np.concatenate([[-np.inf], lo]), np.concatenate([[np.inf], hi])),
                     lsmr_tol="auto", max_iter=5000)
    b = res.x[1:] / sd
    c = res.x[0] - float((res.x[1:] * mu / sd).sum())
    return c, b


def predict(c, b, A):
    return c + A @ b


def boot_ci(pred, y, groups, stat, n=2000, seed=11):
    rng = np.random.default_rng(seed)
    by = defaultdict(list)
    for i, g in enumerate(groups):
        by[g].append(i)
    keys = list(by)
    vals = []
    for _ in range(n):
        idx = np.concatenate([by[keys[k]] for k in rng.integers(0, len(keys), len(keys))])
        vals.append(stat(pred[idx], y[idx]))
    return [float(np.percentile(vals, 2.5)), float(np.percentile(vals, 97.5))]


def pr(a, b):
    return float(pearsonr(a, b)[0])


def sp(a, b):
    return float(spearmanr(a, b)[0])


def metrics(pred, y, groups):
    return {
        "pearson": pr(pred, y), "pearson_ci95": boot_ci(pred, y, groups, pr),
        "spearman": sp(pred, y), "spearman_ci95": boot_ci(pred, y, groups, sp),
        "mae": float(np.abs(pred - y).mean()),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    ap.add_argument("--model-out", default=os.path.join(HERE, "model", f"{VERSION}.json"))
    ap.add_argument("--fixture-out",
                    default=os.path.join(HERE, "../../crates/intelligibility/tests/fixtures/parity.json"))
    ap.add_argument("--summary-out", default=os.path.join(HERE, "../../qa/benchmark/intelligibility/so762_test.json"))
    a = ap.parse_args()

    scores, spk, age = load_labels()
    data = {}
    for split in ("train", "test"):
        rows = load_features(os.path.join(a.out, f"feat_{split}.jsonl"))
        data[split] = rows
    tr_feat = [f for _, f in data["train"]]
    # Imputation = train medians of the optional features.
    imp = {}
    for k in ("stress_accuracy", "prosody_0_100", "speech_rate_wpm", "pause_ratio"):
        vals = [f[k] for f in tr_feat if f.get(k) is not None]
        imp[k] = float(np.float32(np.median(vals)))
    X0 = np.stack([inputs(f, imp) for f in tr_feat])
    rng = np.stack([np.percentile(X0, 0.5, axis=0), np.percentile(X0, 99.5, axis=0)], axis=1).astype(np.float32)
    Xtr = np.stack([inputs(f, imp, rng) for f in tr_feat])
    Xte = np.stack([inputs(f, imp, rng) for _, f in data["test"]])
    ids_tr = [u for u, _ in data["train"]]
    ids_te = [u for u, _ in data["test"]]
    y_tr = np.array([scores[u]["total"] * 10.0 for u in ids_tr])
    y_te = np.array([scores[u]["total"] * 10.0 for u in ids_te])
    acc_te = np.array([scores[u]["accuracy"] * 10.0 for u in ids_te])
    flu_te = np.array([scores[u]["fluency"] * 10.0 for u in ids_te])
    pro_te = np.array([scores[u]["prosodic"] * 10.0 for u in ids_te])
    g_tr = np.array([spk[u] for u in ids_tr])
    g_te = np.array([spk[u] for u in ids_te])

    hinges = []
    for j, name in enumerate(FEATURES):
        if name == "snr":
            continue
        for q in HINGE_Q:
            knot = float(np.float32(np.quantile(Xtr[:, j], q)))
            if knot > rng[j, 0] and knot < rng[j, 1] and not any(h[0] == j and abs(h[1] - knot) < 1e-6 for h in hinges):
                hinges.append((j, knot, 1.0))
    Atr, Ate = design(Xtr, hinges), design(Xte, hinges)
    lo, hi = bounds_for(hinges)

    folds = list(GroupKFold(n_splits=5).split(Atr, y_tr, g_tr))
    cv = {}
    for alpha in ALPHAS:
        oof = np.zeros(len(y_tr))
        for tr, va in folds:
            c, b = fit_ridge(Atr[tr], y_tr[tr], alpha, lo, hi)
            oof[va] = predict(c, b, Atr[va])
        cv[alpha] = (pr(oof, y_tr), oof)
    best = max(cv, key=lambda k: cv[k][0])
    oof = cv[best][1]
    iso = IsotonicRegression(out_of_bounds="clip", y_min=0.0, y_max=100.0).fit(oof, y_tr)
    oof_cal = iso.predict(oof)
    residual_sd = float(np.std(y_tr - oof_cal, ddof=1))
    c, b = fit_ridge(Atr, y_tr, best, lo, hi)

    b = np.where(np.abs(b) < 1e-6, 0.0, b)  # sign-bound weights that ended at the bound
    lin = {name: float(np.float32(b[j])) for j, name in enumerate(FEATURES)}
    model = {
        "version": VERSION,
        "calibration": "so762_proxy",
        "weights": {
            "intercept": float(np.float32(c)), **lin,
            "hinges": [{"feature": FEATURES[j], "knot": knot, "sign": sign, "weight": float(np.float32(b[len(FEATURES) + i]))}
                       for i, (j, knot, sign) in enumerate(hinges) if abs(b[len(FEATURES) + i]) > 1e-6],
            "imputation": imp,
            "input_range": [[float(lo_), float(hi_)] for lo_, hi_ in rng],
        },
        "calibration_knots": [[float(np.float32(x)), float(np.float32(y))]
                              for x, y in zip(iso.X_thresholds_, iso.y_thresholds_)],
        "residual_sd": float(np.float32(residual_sd)),
        "min_scored_ratio": 0.5,
    }
    os.makedirs(os.path.dirname(a.model_out), exist_ok=True)
    json.dump(model, open(a.model_out, "w"), indent=1)

    # Evaluate the exported model exactly as Rust does (float32 inputs, kept hinges, np.interp knots).
    def model_raw(X):
        w = model["weights"]
        raw = np.full(len(X), w["intercept"], dtype=np.float32)
        for j, name in enumerate(FEATURES):
            raw += np.float32(w[name]) * X[:, j]
        for h in w["hinges"]:
            j = FEATURES.index(h["feature"])
            raw += np.float32(h["weight"]) * np.maximum(np.float32(0), np.float32(h["sign"]) * (X[:, j] - np.float32(h["knot"])))
        return raw

    kx = np.array([k[0] for k in model["calibration_knots"]])
    ky = np.array([k[1] for k in model["calibration_knots"]])
    raw_te = model_raw(Xte)
    cal_te = np.clip(np.interp(raw_te, kx, ky), 0, 100)

    res = {
        "model": VERSION, "alpha": best, "cv_pearson_oof_raw": {str(k): v[0] for k, v in cv.items()},
        "train_oof_calibrated": {"pearson_total": pr(oof_cal, y_tr), "mae_total": float(np.abs(oof_cal - y_tr).mean())},
        "n_train": len(y_tr), "n_test": len(y_te), "residual_sd": residual_sd,
        "test": {
            "total": metrics(cal_te, y_te, g_te),
            "accuracy": metrics(cal_te, acc_te, g_te),
            "fluency": {"pearson": pr(cal_te, flu_te), "spearman": sp(cal_te, flu_te)},
            "prosodic": {"pearson": pr(cal_te, pro_te), "spearman": sp(cal_te, pro_te)},
        },
    }
    # Interval coverage of the 80% interval on test.
    half = 1.2816 * residual_sd
    res["test"]["interval80_coverage_total"] = float(np.mean(np.abs(y_te - cal_te) <= half))
    # Per-speaker-level bias: speakers binned by their mean human total (test), and by age.
    spk_mean = defaultdict(list)
    for i, g in enumerate(g_te):
        spk_mean[g].append(y_te[i])
    m = {g: np.mean(v) for g, v in spk_mean.items()}
    cuts = np.quantile(list(m.values()), [1 / 3, 2 / 3])
    level = np.array([0 if m[g] < cuts[0] else (1 if m[g] < cuts[1] else 2) for g in g_te])
    bias = {}
    for k, name in enumerate(["low", "mid", "high"]):
        sel = level == k
        bias[name] = {"speakers": int(len({g for g in g_te[sel]})), "utts": int(sel.sum()),
                      "human_mean": float(y_te[sel].mean()), "pred_mean": float(cal_te[sel].mean()),
                      "bias": float((cal_te[sel] - y_te[sel]).mean()), "pearson": pr(cal_te[sel], y_te[sel])}
    res["test"]["bias_by_speaker_level"] = bias
    ages = np.array([age.get(g, -1) for g in g_te])
    res["test"]["bias_by_age"] = {}
    for name, sel in (("child_le_12", ages <= 12), ("teen_adult_ge_13", ages >= 13)):
        if sel.sum():
            res["test"]["bias_by_age"][name] = {"utts": int(sel.sum()), "bias": float((cal_te[sel] - y_te[sel]).mean()),
                                                "pearson": pr(cal_te[sel], y_te[sel])}
    # Speaker-level correlation (mean over each test speaker's 20 utterances).
    sp_pred = defaultdict(list)
    for i, g in enumerate(g_te):
        sp_pred[g].append(cal_te[i])
    keys = sorted(sp_pred)
    res["test"]["speaker_level_pearson_total"] = pr(np.array([np.mean(sp_pred[k]) for k in keys]),
                                                     np.array([m[k] for k in keys]))
    # Baselines (single features, calibrated isotonically on train, applied on test).
    base = {}
    for j, name in enumerate(FEATURES):
        r = pr(Xte[:, j], y_te)
        base[name] = {"pearson_total": r, "pearson_accuracy": pr(Xte[:, j], acc_te)}
    res["baselines_single_input_test"] = base
    res["weights"] = model["weights"]

    os.makedirs(os.path.dirname(a.summary_out), exist_ok=True)
    json.dump(res, open(a.summary_out, "w"), indent=1)
    # Predictions for the Rust end-to-end check.
    with open(os.path.join(a.out, "py_pred_test.jsonl"), "w") as fo:
        for u, r_, c_ in zip(ids_te, raw_te, cal_te):
            fo.write(json.dumps({"utt": u, "raw": float(r_), "calibrated": float(c_)}) + "\n")
    # Parity fixture: 60 test rows spread over the score range, incl. missing optional features.
    order = np.argsort(cal_te)
    pick = sorted(set(order[np.linspace(0, len(order) - 1, 50).astype(int)].tolist()))
    missing = [i for i, (_, f) in enumerate(data["test"]) if f.get("stress_accuracy") is None or f.get("prosody_0_100") is None]
    pick += [i for i in missing[:10] if i not in pick]
    fixture = {"model": os.path.relpath(a.model_out, os.path.dirname(a.fixture_out)),
               "rows": [{"utt": ids_te[i], "features": data["test"][i][1], "raw": float(raw_te[i]),
                         "calibrated": float(cal_te[i])} for i in pick]}
    os.makedirs(os.path.dirname(a.fixture_out), exist_ok=True)
    json.dump(fixture, open(a.fixture_out, "w"), indent=1)
    print(json.dumps({k: res[k] for k in ("alpha", "train_oof_calibrated")}, indent=1))
    print(json.dumps(res["test"], indent=1))


if __name__ == "__main__":
    main()
