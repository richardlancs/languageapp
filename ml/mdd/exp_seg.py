"""Validation-only experiment: do the segment / variant features (segment.py) help?

Same 5 speaker folds and LightGBM params as train.py; reports out-of-fold AP and the
best-threshold F1 for feature subsets. Touches train only.

Usage (from ml/mdd, with the OpenMP runtime as for train.py): python exp_seg.py
"""
import json

import lightgbm as lgb
import numpy as np
from sklearn.metrics import average_precision_score
from sklearn.model_selection import GroupKFold

import phones as P
from mddmetrics import best_threshold, build_x
from train import REPO, params


def main():
    d = dict(np.load("out/feat_train.npz"))
    s = np.load("out/seg_train.npz")
    assert (s["utt"] == d["utt"]).all() and (s["pos"] == d["pos"]).all()
    seg_names = list(s["names"])
    subs = P.l1_substitutions(REPO / "content/l1_profiles")["zh"]
    x = np.concatenate([build_x(d, subs), s["seg"]], 1)
    names = P.FEATURE_NAMES + seg_names
    y = d["label"].astype(bool)
    folds = list(GroupKFold(5).split(x, y, d["spk"]))
    cfg = {"num_leaves": 63, "min_child_samples": 100}

    def run(cols):
        nm = [names[i] for i in cols]
        cat = [c for c in P.CATEGORICAL + ["sub_best"] if c in nm]
        oof = np.zeros(len(y)); its = []
        for tr, va in folds:
            dtr = lgb.Dataset(x[tr][:, cols], y[tr], feature_name=nm, categorical_feature=cat)
            dva = lgb.Dataset(x[va][:, cols], y[va], reference=dtr)
            b = lgb.train(params(cfg), dtr, 3000, valid_sets=[dva], callbacks=[lgb.early_stopping(100, verbose=False)])
            oof[va] = b.predict(x[va][:, cols], num_iteration=b.best_iteration); its.append(b.best_iteration)
        return {"ap": average_precision_score(y, oof), "f1": best_threshold(y, oof)[1], "iters": its}, oof

    base = list(range(len(P.FEATURE_NAMES)))
    res = {}
    res["v1 (57)"], _ = run(base)
    for k, nm in enumerate(seg_names):
        res[f"v1 + {nm}"], _ = run(base + [len(P.FEATURE_NAMES) + k])
    res["v1 + variant deltas"], _ = run(base + [len(P.FEATURE_NAMES) + seg_names.index(n)
                                                for n in ["del_delta", "sub_delta", "sub_best", "l1_delta"]])
    res["v1 + all segment"], oof = run(list(range(len(names))))
    np.save("out/run1/oof_seg.npy", oof)
    for k, v in res.items():
        print(f"{k:28s} AP {v['ap']:.4f}  F1 {v['f1']:.4f}")
    json.dump(res, open("out/run1/exp_seg.json", "w"), indent=1)


if __name__ == "__main__":
    main()
