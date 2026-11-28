"""Train, calibrate, evaluate and export the P1-ML-2 GBDT mispronunciation classifier.

Protocol (test is touched only for the final numbers):
  1. 5-fold speaker-grouped CV on speechocean762 *train* for a small hyperparameter grid,
     early stopping on each fold's held-out speakers.
  2. The best config by out-of-fold (OOF) average precision is kept. Its OOF probabilities
     fit an isotonic calibrator, and the decision threshold that maximises OOF F1 is chosen.
  3. A final model is refit on all of train with the mean best iteration count.
  4. Test numbers are computed once with that model, calibrator and threshold.
  5. The model is exported as one self-contained JSON (pruned LightGBM dump_model + feature
     list + isotonic table + threshold + L1 substitution maps), plus a small parity fixture.

Usage (from ml/mdd, lightgbm needs an OpenMP runtime, see README):
  python train.py --out out/run1
"""
import argparse
import json
import time
from pathlib import Path

import lightgbm as lgb
import numpy as np
from sklearn.isotonic import IsotonicRegression
from sklearn.metrics import average_precision_score, roc_auc_score
from sklearn.model_selection import GroupKFold

import phones as P
from mddmetrics import best_threshold, build_x, prf

REPO = Path(__file__).resolve().parents[2]
# Feature-set spec; --v2 switches to the segment + context features (phones.FEATURE_NAMES_V2).
SPEC = {"format": "clearspeak-mdd-gbdt-v1", "version": "mdd-gbdt-p1-v1",
        "names": P.FEATURE_NAMES, "cat": P.CATEGORICAL}
SPEC_V2 = {"format": "clearspeak-mdd-gbdt-v2", "version": "mdd-gbdt-p1-v2",
           "names": P.FEATURE_NAMES_V2, "cat": P.CATEGORICAL_V2}


def load(path):
    d = dict(np.load(path, allow_pickle=False))
    return d


def params(cfg):
    return {"objective": "binary", "learning_rate": 0.05, "num_leaves": cfg["num_leaves"],
            "min_child_samples": cfg["min_child_samples"], "feature_fraction": 0.8,
            "bagging_fraction": 0.8, "bagging_freq": 1, "lambda_l2": 1.0, "verbose": -1,
            "num_threads": 12, "seed": 762, "deterministic": True, "force_row_wise": True,
            "max_cat_to_onehot": 4, "cat_smooth": 10}


def cv(x, y, groups, cfg, folds):
    oof = np.zeros(len(y)); iters = []
    for tr, va in folds:
        dtr = lgb.Dataset(x[tr], y[tr], feature_name=SPEC["names"], categorical_feature=SPEC["cat"],
                          free_raw_data=False)
        dva = lgb.Dataset(x[va], y[va], reference=dtr)
        b = lgb.train(params(cfg), dtr, 3000, valid_sets=[dva],
                      callbacks=[lgb.early_stopping(100, verbose=False)])
        oof[va] = b.predict(x[va], num_iteration=b.best_iteration)
        iters.append(b.best_iteration)
    return oof, iters


def prune_tree(node):
    if "leaf_value" in node:
        return {"leaf_value": node["leaf_value"]}
    return {"split_feature": node["split_feature"], "threshold": node["threshold"],
            "decision_type": node["decision_type"], "default_left": node["default_left"],
            "missing_type": node["missing_type"],
            "left_child": prune_tree(node["left_child"]), "right_child": prune_tree(node["right_child"])}


def export(booster, iso, thr, l1maps, path, meta):
    dump = booster.dump_model()
    model = {
        "format": SPEC["format"], "version": SPEC["version"],
        "feature_names": SPEC["names"], "categorical": SPEC["cat"],
        "phones": P.ALL, "none_id": P.NONE_ID, "no_sub_margin": float(P.NO_SUB_MARGIN),
        "threshold": thr,
        "calibration": {"kind": "isotonic", "x": [float(v) for v in iso.X_thresholds_],
                        "y": [float(v) for v in iso.y_thresholds_]},
        "l1_substitutions": {k: {e: sorted(s) for e, s in sorted(m.items())} for k, m in sorted(l1maps.items())},
        "meta": meta,
        "lightgbm": {"objective": dump["objective"], "num_class": dump["num_class"],
                     "feature_names": dump["feature_names"],
                     "tree_info": [{"tree_structure": prune_tree(t["tree_structure"])} for t in dump["tree_info"]]},
    }
    assert model["lightgbm"]["feature_names"] == SPEC["names"]
    path.write_text(json.dumps(model, separators=(",", ":")))
    return path.stat().st_size


def calibrate(iso, p):
    return iso.predict(p)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--train", default="out/feat_train.npz")
    ap.add_argument("--test", default="out/feat_test.npz")
    ap.add_argument("--model-out", default="model/mdd-gbdt-v1.json")
    ap.add_argument("--fixture-out", default=str(REPO / "crates/mdd/tests/fixtures/parity.json"))
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--v2", action="store_true", help="segment + context features (needs out/seg_*.npz)")
    a = ap.parse_args()
    if a.v2:
        SPEC.update(SPEC_V2)
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    l1maps = P.l1_substitutions(REPO / "content/l1_profiles")
    subs = l1maps["zh"]  # speechocean762 speakers are all Mandarin L1
    tr, te = load(a.train), load(a.test)
    xtr, ytr, gtr = build_any(tr, subs, a.v2, "train"), tr["label"].astype(bool), tr["spk"]
    xte, yte = build_any(te, subs, a.v2, "test"), te["label"].astype(bool)
    print(f"train {len(ytr)} phones ({ytr.mean():.3%} wrong), test {len(yte)} ({yte.mean():.3%} wrong)")
    folds = list(GroupKFold(5).split(xtr, ytr, gtr))
    np.save(out / "folds.npy", np.concatenate([np.full(len(va), k) for k, (_, va) in enumerate(folds)])[
        np.argsort(np.concatenate([va for _, va in folds]))])

    grid = [{"num_leaves": nl, "min_child_samples": mc} for nl in (15, 31, 63) for mc in (20, 100)]
    if a.quick:
        grid = grid[2:3]
    results = []
    for cfg in grid:
        t0 = time.time()
        oof, iters = cv(xtr, ytr, gtr, cfg, folds)
        thr, f1 = best_threshold(ytr, oof)
        r = {"cfg": cfg, "oof_ap": average_precision_score(ytr, oof), "oof_auc": roc_auc_score(ytr, oof),
             "oof_f1_at_best": f1, "iters": iters, "secs": time.time() - t0}
        print(json.dumps(r), flush=True)
        results.append((r, oof))
    best, oof = max(results, key=lambda t: t[0]["oof_ap"])
    cfg = best["cfg"]
    iso = IsotonicRegression(out_of_bounds="clip", y_min=0.0, y_max=1.0).fit(oof, ytr)
    oof_cal = calibrate(iso, oof)
    thr, oof_f1 = best_threshold(ytr, oof_cal)
    np.save(out / "oof.npy", oof)
    n_iter = int(round(np.mean(best["iters"]) * 1.1))
    dall = lgb.Dataset(xtr, ytr, feature_name=SPEC["names"], categorical_feature=SPEC["cat"])
    booster = lgb.train(params(cfg), dall, n_iter)
    booster.save_model(str(out / "model.lgb.txt"))

    # ---- final test numbers (touched once)
    raw_te = booster.predict(xte, raw_score=True)
    p_te = calibrate(iso, 1 / (1 + np.exp(-raw_te)))
    flag = p_te >= thr
    test = prf(yte, flag)
    test["auc"] = roc_auc_score(yte, p_te); test["ap"] = average_precision_score(yte, p_te)
    test["auc_uncalibrated"] = roc_auc_score(yte, raw_te)
    # baselines on the same test phones
    gop_te = te["gop"]
    base = prf(yte, gop_te < -7.13); base["auc"] = roc_auc_score(yte, -gop_te); base["threshold"] = -7.13
    gthr, _ = best_threshold(ytr, -tr["gop"].astype(np.float64))
    base_rt = prf(yte, -gop_te >= gthr); base_rt["threshold"] = -gthr
    # per phone
    per_phone = []
    for j, ph in enumerate(P.ALL):
        m = te["expected"] == j
        if not m.any():
            continue
        r = prf(yte[m], flag[m]); r.update(phone=ph, n=int(m.sum()), wrong=int(yte[m].sum()))
        r["auc"] = roc_auc_score(yte[m], p_te[m]) if 0 < yte[m].sum() < m.sum() else None
        r["gop_baseline_f1"] = prf(yte[m], gop_te[m] < -7.13)["f1"]
        per_phone.append(r)
    # reliability curve on test
    bins = np.linspace(0, 1, 11); calib = []
    for lo, hi in zip(bins[:-1], bins[1:]):
        m = (p_te >= lo) & (p_te < hi if hi < 1 else p_te <= hi)
        if m.any():
            calib.append({"bin": [float(lo), float(hi)], "n": int(m.sum()), "mean_p": float(p_te[m].mean()),
                          "frac_wrong": float(yte[m].mean())})
    # operating point with false-error rate <= 10% on OOF (spec in sections/speech-ai-models.md)
    imp = booster.feature_importance("gain")
    top = sorted(zip(SPEC["names"], imp.tolist()), key=lambda t: -t[1])[:15]
    meta = {"trained_on": "speechocean762 train (all 125 speakers)", "cfg": cfg, "num_trees": booster.num_trees(),
            "oof_f1": oof_f1, "threshold_from": "OOF F1 max on train (5-fold by speaker)",
            "label": "mean expert phone accuracy < 0.5", "acoustic_model": "facebook/wav2vec2-lv-60-espeak-cv-ft"}
    mp = Path(a.model_out); mp.parent.mkdir(parents=True, exist_ok=True)
    size = export(booster, iso, thr, l1maps, mp, meta)
    report = {"grid": [r for r, _ in results], "chosen": best, "threshold": thr, "oof_f1_calibrated": oof_f1,
              "n_iter": n_iter, "test": test, "gop_baseline_p0_threshold": base,
              "gop_baseline_retuned_on_train": base_rt, "per_phone": per_phone, "calibration_test": calib,
              "feature_importance_gain_top15": top, "model_bytes": size,
              "train_phones": int(len(ytr)), "test_phones": int(len(yte)),
              "train_wrong": int(ytr.sum()), "test_wrong": int(yte.sum()),
              "skipped_utts": {"train": tr["skipped"].tolist(), "test": te["skipped"].tolist()}}
    (out / "report.json").write_text(json.dumps(report, indent=2))
    np.savez(out / "test_pred.npz", raw=raw_te, p=p_te, y=yte)
    print(json.dumps({k: report[k] for k in ["threshold", "oof_f1_calibrated", "n_iter", "test",
                                               "gop_baseline_p0_threshold", "gop_baseline_retuned_on_train",
                                               "model_bytes"]}, indent=2))
    if a.v2:
        write_fixture_v2(te, xte, booster, iso, thr, Path(a.fixture_out), Path(a.model_out))
    else:
        write_fixture(te, booster, iso, thr, l1maps, Path(a.fixture_out))


def build_any(d, subs, v2, split):
    x = build_x(d, subs)
    if not v2:
        return x
    s = np.load(f"out/seg_{split}.npz")
    assert (s["utt"] == d["utt"]).all() and (s["pos"] == d["pos"]).all(), "segment rows out of order"
    names = list(s["names"])
    seg = s["seg"][:, [names.index(n) for n in P.SEG_USED]].astype(np.float32)
    d["seg"] = seg
    ctx = P.context_features(x, seg, d["utt"], d["index_in_word"])
    return np.concatenate([x, seg, ctx], 1)


def write_fixture_v2(te, xte, booster, iso, thr, path, model_path, n_utts=24, seed=7):
    """Whole test utterances (context features need every phone) with Python predictions."""
    rng = np.random.default_rng(seed)
    y = te["label"].astype(bool)
    utts = np.unique(te["utt"])
    bad = np.unique(te["utt"][y])
    pick = sorted(set(rng.choice(bad, n_utts // 2, replace=False)) |
                  set(rng.choice(np.setdiff1d(utts, bad), n_utts - n_utts // 2, replace=False)))
    out = []
    for k, u in enumerate(pick):
        idx = np.flatnonzero(te["utt"] == u)
        l1 = ["zh", None, "ja"][k % 3]
        subs = P.l1_substitutions(REPO / "content/l1_profiles")[l1 if l1 else "*"]
        x = xte[idx].copy()
        x[:, :len(P.FEATURE_NAMES)] = build_x({key: te[key][idx] for key in [
            "expected", "prev", "next", "gop", "mlp", "duration_ms", "frames", "index_in_word", "word_len",
            "stress"]}, subs)
        x[:, len(P.FEATURE_NAMES) + len(P.SEG_USED):] = P.context_features(
            x[:, :len(P.FEATURE_NAMES)], te["seg"][idx], te["utt"][idx], te["index_in_word"][idx])
        raw = booster.predict(x, raw_score=True)
        p = calibrate(iso, 1 / (1 + np.exp(-raw)))
        rows = []
        for j, i in enumerate(idx):
            sg = te["seg"][i]
            rows.append({
                "expected": P.ALL[te["expected"][i]],
                "prev": P.ALL[te["prev"][i]] if te["prev"][i] != P.NONE_ID else None,
                "next": P.ALL[te["next"][i]] if te["next"][i] != P.NONE_ID else None,
                "gop": f32(te["gop"][i]), "mlp": [f32(v) for v in te["mlp"][i]],
                "duration_ms": int(te["duration_ms"][i]), "frames": int(te["frames"][i]),
                "index_in_word": int(te["index_in_word"][i]), "word_len": int(te["word_len"][i]),
                "stress": int(te["stress"][i]) if te["stress"][i] >= 0 else None,
                "deletion_delta": f32(sg[0]), "sub_delta": f32(sg[1]),
                "sub_best": P.ALL[int(sg[2])] if int(sg[2]) != P.NONE_ID else None,
                "blank_mean": f32(sg[3]), "window_expected_peak": f32(sg[4]),
                "raw": float(raw[j]), "p_error": float(p[j]), "label": bool(y[i]),
            })
        out.append({"utt": str(u), "l1": l1, "rows": rows})
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"model": f"ml/mdd/{model_path}", "threshold": thr, "utterances": out},
                               separators=(",", ":")))
    print(f"fixture: {len(out)} utterances, {sum(len(u['rows']) for u in out)} rows -> {path} "
          f"({path.stat().st_size} bytes)")


def f32(v):
    """A float32 as the shortest decimal that parses back to the same float32."""
    return float(str(np.float32(v)))


def write_fixture(te, booster, iso, thr, l1maps, path, n=300, seed=7):
    """A few hundred test rows with Python predictions, for the Rust parity test."""
    rng = np.random.default_rng(seed)
    y = te["label"].astype(bool)
    idx = np.r_[rng.choice(np.flatnonzero(y), n // 3, replace=False),
                rng.choice(np.flatnonzero(~y), n - n // 3, replace=False)]
    idx.sort()
    rows = []
    for k, i in enumerate(idx):
        l1 = ["zh", None, "ja", "ko"][k % 4] if k % 3 == 0 else "zh"
        subs = l1maps[l1 if l1 in l1maps else "*"]
        sel = {key: te[key][i:i + 1] for key in ["expected", "prev", "next", "gop", "mlp", "duration_ms", "frames",
                                                 "index_in_word", "word_len", "stress"]}
        x = build_x(sel, subs)
        raw = float(booster.predict(x, raw_score=True)[0])
        p = float(calibrate(iso, np.array([1 / (1 + np.exp(-raw))]))[0])
        rows.append({
            "expected": P.ALL[te["expected"][i]],
            "prev": P.ALL[te["prev"][i]] if te["prev"][i] != P.NONE_ID else None,
            "next": P.ALL[te["next"][i]] if te["next"][i] != P.NONE_ID else None,
            "gop": f32(te["gop"][i]), "mlp": [f32(v) for v in te["mlp"][i]],
            "duration_ms": int(te["duration_ms"][i]), "frames": int(te["frames"][i]),
            "index_in_word": int(te["index_in_word"][i]), "word_len": int(te["word_len"][i]),
            "stress": int(te["stress"][i]) if te["stress"][i] >= 0 else None,
            "l1": l1, "raw": raw, "p_error": p, "flagged": bool(p >= thr), "label": bool(y[i]),
        })
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"model": "ml/mdd/model/mdd-gbdt-v1.json", "threshold": thr, "rows": rows},
                               separators=(",", ":")))
    print(f"fixture: {len(rows)} rows -> {path} ({path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
