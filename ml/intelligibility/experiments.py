"""P3-ML-2 experiments (train-only model selection; test reported once, for the report table).

Compares, on the same Rust ScoringResult dumps:
  A. the shipped feature set (8 IntelligibilityFeatures inputs), sign-constrained ridge + hinges (fit.py);
  B. the same 8 inputs with a monotone gradient-boosted model (HistGradientBoosting);
  C. an extended feature set computed from the full ScoringResult (phone p_error / score quantiles,
     GOP stats, word-score quantiles, phone rate, prosody sub-scores), ridge and GBDT.
C is not shippable without new IntelligibilityFeatures fields (crates/domain is frozen); it measures what
the frozen feature set costs.
"""

from __future__ import annotations

import glob
import json
import os

import numpy as np
from scipy.stats import pearsonr
from sklearn.ensemble import HistGradientBoostingRegressor
from sklearn.isotonic import IsotonicRegression
from sklearn.linear_model import RidgeCV
from sklearn.model_selection import GroupKFold, cross_val_predict
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

import fit

HERE = os.path.dirname(os.path.abspath(__file__))


def extended(r):
    ph = [p for w in r["words"] for p in w["phones"]]
    pe = np.array([1 - p["score_0_100"] / 100 for p in ph]) if ph else np.zeros(1)
    gop = np.array([p["gop"] for p in ph]) if ph else np.zeros(1)
    ws = np.array([w["score_0_100"] for w in r["words"]], float) if r["words"] else np.zeros(1)
    pr_ = r.get("prosody") or {}
    span = (r["words"][-1]["end_ms"] - r["words"][0]["start_ms"]) / 1000 if r["words"] else 1.0
    span = max(span, 0.2)
    return [
        pe.mean(), np.quantile(pe, 0.9), pe.max(), (pe > 0.5).mean(),
        gop.mean(), np.quantile(gop, 0.1), gop.min(),
        ws.mean(), ws.min(), np.quantile(ws, 0.25),
        len(ph) / span, len(ws) / span, span,
        pr_.get("rhythm_0_100") if pr_.get("rhythm_0_100") is not None else 60,
        pr_.get("rhythm_npvi") if pr_.get("rhythm_npvi") is not None else 40,
        pr_.get("score_0_100") if pr_.get("score_0_100") is not None else 70,
        r["overall_0_100"], r["audio_quality"]["snr_db"],
    ]


def load_results(split):
    out = {}
    for f in glob.glob(os.path.join(HERE, "out", f"res_{split}_*.jsonl")):
        for line in open(f):
            v = json.loads(line)
            if v["result"] is not None:
                out[v["utt"]] = v["result"]
    return out


def calibrated_eval(oof, y_tr, pred_te, y_te, acc_te):
    iso = IsotonicRegression(out_of_bounds="clip").fit(oof, y_tr)
    p = iso.predict(pred_te)
    return {"oof_r": float(pearsonr(oof, y_tr)[0]), "test_r_total": float(pearsonr(p, y_te)[0]),
            "test_r_accuracy": float(pearsonr(p, acc_te)[0])}


def main():
    scores, spk, _ = fit.load_labels()
    feats = {s: fit.load_features(os.path.join(HERE, "out", f"feat_{s}.jsonl")) for s in ("train", "test")}
    model = json.load(open(os.path.join(HERE, "model", f"{fit.VERSION}.json")))
    imp = model["weights"]["imputation"]
    rng = np.array(model["weights"]["input_range"], dtype=np.float32)
    res = {s: load_results(s) for s in ("train", "test")}
    sets = {}
    for s in ("train", "test"):
        ids = [u for u, _ in feats[s]]
        X8 = np.stack([fit.inputs(f, imp, rng) for _, f in feats[s]]).astype(np.float64)
        XE = np.array([extended(res[s][u]) for u in ids], float)
        sets[s] = dict(ids=ids, X8=X8, XE=np.hstack([X8, XE]),
                       y=np.array([scores[u]["total"] * 10.0 for u in ids]),
                       acc=np.array([scores[u]["accuracy"] * 10.0 for u in ids]),
                       g=np.array([spk[u] for u in ids]))
    tr, te = sets["train"], sets["test"]
    cv = GroupKFold(n_splits=5)
    out = {}
    mono8 = [fit.SIGN[n] for n in fit.FEATURES]
    for name, key, mk in [
        ("B_gbdt_8_monotone", "X8", lambda: HistGradientBoostingRegressor(
            max_iter=300, learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=40,
            monotonic_cst=mono8, random_state=0)),
        ("C_ridge_extended", "XE", lambda: make_pipeline(StandardScaler(), RidgeCV(alphas=np.logspace(-2, 3, 12)))),
        ("C_gbdt_extended", "XE", lambda: HistGradientBoostingRegressor(
            max_iter=300, learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=40, random_state=0)),
    ]:
        oof = cross_val_predict(mk(), tr[key], tr["y"], groups=tr["g"], cv=cv)
        m = mk().fit(tr[key], tr["y"])
        out[name] = calibrated_eval(oof, tr["y"], m.predict(te[key]), te["y"], te["acc"])
    print(json.dumps(out, indent=1))
    json.dump(out, open(os.path.join(HERE, "out", "experiments.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
