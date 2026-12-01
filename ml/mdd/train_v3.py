"""PA-ML-2: the strict two-head classifier (model file v3, interface 4).

Three-level label from the speechocean762 mean expert phone accuracy (0 to 2):
  native   acc >= 1.5
  accented 0.5 <= acc < 1.5   (the intended phoneme, audibly accented)
  wrong    acc < 0.5          (the v1/v2 label)
Two heads on the v2 input (76 columns, phones.FEATURE_NAMES_V2):
  accented = P(not native)  = P(acc < 1.5)
  wrong    = P(not the intended phoneme) = P(acc < 0.5)
Each head is either a binary LightGBM model or the shared ordinal model (one LightGBM
regression on acc); the one with the higher train OOF average precision wins per head.

Features come from the **served** acoustic model: `scoring mdd-eval --dump` (Rust, the
service code path) run with MODEL_PATH=A.int8.onnx on so762 train and test and on a
so762-shaped copy of LibriSpeech test-clean (librispeech_set.py).

Protocol, as v2: train-only tuning (5-fold GroupKFold by speaker, grid + early stopping),
isotonic calibration per head on OOF, a threshold table per strictness tuned on train OOF
plus the LibriSpeech *tune* speakers (half of them), final refit on all of train, test and
the LibriSpeech *report* speakers used once.

Usage (from ml/mdd; lightgbm needs an OpenMP runtime, see README):
  python train_v3.py --out out/v3 [--extra-rows synth.npz] [--quick]
"""
import argparse
import hashlib
import json
import time
from pathlib import Path

import lightgbm as lgb
import numpy as np
from sklearn.isotonic import IsotonicRegression
from sklearn.metrics import average_precision_score, roc_auc_score
from sklearn.model_selection import GroupKFold

import phones as P
from train import prune_tree, f32

REPO = Path(__file__).resolve().parents[2]
FORMAT = "clearspeak-mdd-gbdt-v3"
VERSION = "mdd-gbdt-p5a-v3"
INTERFACE = 4
NAMES, CAT = P.FEATURE_NAMES_V2, P.CATEGORICAL_V2
NATIVE_FROM, WRONG_BELOW = 1.5, 0.5
SEG_KEYS = ["deletion_delta", "sub_delta", "sub_best", "blank_mean", "window_expected_peak"]
STRICTNESS = ["intelligible", "clear", "near_native"]

# Targets per strictness. `clear` is the section-2 gate and guard set; `intelligible` asks for
# higher precision (fewer, surer flags), `near_native` trades precision for accent recall.
# Guards are hard; precision targets are met if any guard-feasible threshold allows it.
TARGETS = {
    "intelligible": {"wrong_prec": 0.75, "nn_prec": 0.80, "ff_wrong": 0.015, "ff_acc": 0.04, "mild_wrong": 0.025},
    "clear":        {"wrong_prec": 0.65, "nn_prec": 0.70, "ff_wrong": 0.03,  "ff_acc": 0.08, "mild_wrong": 0.05},
    "near_native":  {"wrong_prec": 0.65, "nn_prec": 0.60, "ff_wrong": 0.03,  "ff_acc": 0.08, "mild_wrong": 0.05},
}
# Gates and guards of section 2 that every strictness is reported against.
GATES = {"nn_recall": 0.75, "nn_prec": 0.70, "wrong_recall": 0.80, "wrong_prec": 0.65,
         "ff_wrong": 0.03, "ff_acc": 0.08, "mild_wrong": 0.05}
# "Recall-first" alternative: maximise recall at a lower precision floor, same guards.
TARGETS_RECALL = {k: {**v, "wrong_prec": 0.55, "nn_prec": 0.55} for k, v in TARGETS.items()}
TARGETS_RECALL["intelligible"].update(wrong_prec=0.65, nn_prec=0.65)
TARGETS_RECALL["near_native"].update(nn_prec=0.50)
# Unjudged when the three-level posterior is this close to uniform (see confidence()).
UNJUDGED_BELOW = 0.10
LR = 0.05  # --lr
ORD_WEIGHT = 1.0  # --ord-weight: sample weight of non-native rows in the ordinal model
MAX_ROUNDS = 1000  # cap per fold (keeps the model file under 3 MB)


# ---------------------------------------------------------------- data

def load_dump(path, utt2spk=None, need_labels=True):
    """Rows of a phone dump (`scoring mdd-eval --dump` or `mdd-freedecode`; one per phone,
    utterance order) as arrays. `free` columns are NaN when the dump has none."""
    paths = path if isinstance(path, list) else [path]
    rows = [json.loads(l) for p in paths for l in Path(p).read_text().splitlines() if l.strip()]
    opt = lambda p: P.IDX[p] if p else P.NONE_ID
    nan = float("nan")
    fr = lambda r: ([r["free"]["word_lr"], float(r["free"]["match"]), r["free"]["post"], float(r["free"]["ins_adj"])]
                    if r.get("free") else [nan] * 4)
    d = {
        "utt": np.array([r["utt"] for r in rows]),
        "pos": np.array([r["pos"] for r in rows]),
        "expected": np.array([P.IDX[r["expected"]] for r in rows]),
        "prev": np.array([opt(r["prev"]) for r in rows]),
        "next": np.array([opt(r["next"]) for r in rows]),
        "gop": np.array([r["gop"] for r in rows], np.float32),
        "mlp": np.array([r["mlp"] for r in rows], np.float32),
        "duration_ms": np.array([r["duration_ms"] for r in rows]),
        "frames": np.array([r["frames"] for r in rows]),
        "index_in_word": np.array([r["index_in_word"] for r in rows]),
        "word_len": np.array([r["word_len"] for r in rows]),
        "stress": np.array([-1 if r["stress"] is None else r["stress"] for r in rows]),
        "seg": np.array([[(opt(r["seg"][k]) if k == "sub_best" else r["seg"][k]) for k in SEG_KEYS]
                         for r in rows], np.float32),
        "free": np.array([fr(r) for r in rows], np.float32),
    }
    if need_labels:
        d["acc"] = np.array([r["accuracy"] for r in rows], np.float32)
        d["p_v2"] = np.array([r["p_error"] for r in rows], np.float32)
    # utterances must be contiguous and phones in order (context features rely on it)
    assert all((d["utt"][i] != d["utt"][i - 1]) or d["pos"][i] == d["pos"][i - 1] + 1 for i in range(1, len(rows)))
    if utt2spk is not None:
        d["spk"] = np.array([utt2spk[u] for u in d["utt"]])
    return d


def build_x(d, l1maps, free=True):
    """The model input: v2 columns (each row with its own L1 substitution map, `*` when
    unknown) plus, with `free`, the PA-ML-3 columns (phones.FREE_NAMES)."""
    l1 = d.get("l1", np.full(len(d["gop"]), "zh"))
    x = np.zeros((len(l1), len(P.FEATURE_NAMES)), np.float32)
    for code in sorted(set(l1)):
        m = l1 == code
        x[m] = P.feature_matrix(d["expected"][m], d["prev"][m], d["next"][m], d["gop"][m], d["mlp"][m],
                                d["duration_ms"][m], d["frames"][m], d["index_in_word"][m], d["word_len"][m],
                                d["stress"][m], l1maps[code if code in l1maps else "*"])
    ctx = P.context_features(x, d["seg"], d["utt"], d["index_in_word"])
    cols = [x, d["seg"], ctx] + ([d["free"]] if free else [])
    return np.concatenate(cols, 1)


def levels(acc):
    """0 native, 1 accented, 2 wrong."""
    return np.where(acc < WRONG_BELOW, 2, np.where(acc < NATIVE_FROM, 1, 0))


def read_kv(path):
    return dict(l.split(None, 1) for l in Path(path).read_text().splitlines() if l.strip())


def speaker_accuracy(scores, utt2spk):
    """Mean utterance accuracy (0-10) per speaker, from so762 scores.json."""
    acc = {}
    for u, s in utt2spk.items():
        acc.setdefault(s.strip(), []).append(scores[u]["accuracy"])
    return {s: float(np.mean(v)) for s, v in acc.items()}


# ---------------------------------------------------------------- models

def params(cfg, objective):
    p = {"objective": objective, "learning_rate": LR, "num_leaves": cfg["num_leaves"],
         "min_child_samples": cfg["min_child_samples"], "feature_fraction": 0.8, "bagging_fraction": 0.8,
         "bagging_freq": 1, "lambda_l2": 1.0, "verbose": -1, "num_threads": 12, "seed": 762,
         "deterministic": True, "force_row_wise": True, "max_cat_to_onehot": 4, "cat_smooth": 10}
    if cfg.get("scale_pos_weight"):
        p["scale_pos_weight"] = cfg["scale_pos_weight"]
    return p


def to_score(raw, kind):
    """The value the isotonic calibrator sees: sigmoid for binary, -prediction for ordinal
    (low predicted accuracy means a likely error)."""
    return 1 / (1 + np.exp(-raw)) if kind == "binary" else -raw


def cv(x, y, folds, cfg, kind, w=None):
    oof = np.zeros(len(y)); iters = []
    obj = "binary" if kind == "binary" else "regression"
    for tr, va in folds:
        dtr = lgb.Dataset(x[tr], y[tr], weight=None if w is None else w[tr], feature_name=NAMES,
                          categorical_feature=CAT, free_raw_data=False)
        dva = lgb.Dataset(x[va], y[va], weight=None if w is None else w[va], reference=dtr)
        b = lgb.train(params(cfg, obj), dtr, MAX_ROUNDS, valid_sets=[dva],
                      callbacks=[lgb.early_stopping(100, verbose=False)])
        oof[va] = b.predict(x[va], num_iteration=b.best_iteration, raw_score=True)
        iters.append(b.best_iteration)
    return oof, iters


def fit_iso(score, y):
    return IsotonicRegression(out_of_bounds="clip", y_min=0.0, y_max=1.0).fit(score, y)


# ---------------------------------------------------------------- decisions

def three_level(pa, pw):
    """(P_native, P_accented, P_wrong) from the two calibrated heads (heads are trained
    separately, so P_wrong may exceed P_not_native; then accented gets 0)."""
    pn = 1 - np.maximum(pa, pw)
    pac = np.maximum(pa - pw, 0)
    return np.stack([pn, pac, pw], -1)


def confidence(pa, pw):
    """How far the three-level posterior is from fully ambiguous (uniform): 0 at
    (1/3, 1/3, 1/3), 1 when one level has probability 1. Not the distance to a threshold."""
    return np.clip((three_level(pa, pw).max(-1) - 1 / 3) / (2 / 3), 0, 1)


def decide(pa, pw, t_a, t_w, unjudged_below=UNJUDGED_BELOW, frames=None):
    """Levels 0 native, 1 accented, 2 wrong, 3 unjudged."""
    lev = np.where(pw >= t_w, 2, np.where(pa >= t_a, 1, 0))
    unj = confidence(pa, pw) < unjudged_below
    if frames is not None:
        lev = np.where(frames == 0, 2, lev)
        unj &= frames != 0
    return np.where(unj, 3, lev)


def metrics(lev, y3, mild=None):
    """Section-2 classifier metrics, counted after the Unjudged filter."""
    nn_true, w_true = y3 >= 1, y3 == 2
    nn_flag, w_flag = (lev == 1) | (lev == 2), lev == 2
    def pr(t, f):
        tp = int((t & f).sum())
        return tp / max(int(f.sum()), 1), tp / max(int(t.sum()), 1)
    nn_p, nn_r = pr(nn_true, nn_flag)
    w_p, w_r = pr(w_true, w_flag)
    m = {"nn_prec": nn_p, "nn_recall": nn_r, "wrong_prec": w_p, "wrong_recall": w_r,
         "unjudged": float((lev == 3).mean()),
         # not-native-or-accented-ok guard on all phones (accent called wrong)
         "accented_called_wrong": float(w_flag[y3 == 1].mean()) if (y3 == 1).any() else 0.0}
    if mild is not None:
        sel = mild & (y3 <= 1)
        m["mild_wrong"] = float(w_flag[sel].mean())
    return m


def native_ff(lev):
    """False flags on native speech: share of phones flagged wrong / accented."""
    return {"ff_wrong": float((lev == 2).mean()), "ff_acc": float((lev == 1).mean()),
            "ff_any": float(((lev == 1) | (lev == 2)).mean()), "unjudged": float((lev == 3).mean())}


def worst_native(natives, t):
    """Native false flags at thresholds `t`, worst over the native pools."""
    g = [native_ff(decide(pa, pw, t["accented"], t["wrong"], frames=fr)) for pa, pw, fr in natives]
    return {k: max(x[k] for x in g) for k in g[0]}


def tune(pa, pw, y3, mild, frames, natives, tg):
    """Pick (t_w, t_a): t_w first (wrong gate under the wrong-side guards), then t_a.
    `natives`: list of (pa, pw, frames) pools where every phone is native; each must pass."""
    cand = np.unique(np.r_[np.quantile(pw[pw > 0], np.linspace(0, 1, 401)), np.linspace(0.01, 0.99, 99)])
    best = None
    for t_w in cand:
        th = {"accented": 2.0, "wrong": t_w}  # accented head off
        m, g = metrics(decide(pa, pw, 2.0, t_w, frames=frames), y3, mild), worst_native(natives, th)
        if g["ff_wrong"] > tg["ff_wrong"] or m["mild_wrong"] > tg["mild_wrong"]:
            continue
        ok = m["wrong_prec"] >= tg["wrong_prec"]
        f1 = 2 * m["wrong_prec"] * m["wrong_recall"] / max(m["wrong_prec"] + m["wrong_recall"], 1e-9)
        key = (ok, m["wrong_recall"] if ok else f1)
        if best is None or key > best[0]:
            best = (key, float(t_w))
    t_w = best[1]
    cand = np.unique(np.r_[np.quantile(pa[pa > 0], np.linspace(0, 1, 401)), np.linspace(0.01, 0.99, 99)])
    best = None
    for t_a in cand:
        th = {"accented": t_a, "wrong": t_w}
        m, g = metrics(decide(pa, pw, t_a, t_w, frames=frames), y3, mild), worst_native(natives, th)
        if g["ff_acc"] > tg["ff_acc"]:
            continue
        ok = m["nn_prec"] >= tg["nn_prec"]
        f1 = 2 * m["nn_prec"] * m["nn_recall"] / max(m["nn_prec"] + m["nn_recall"], 1e-9)
        key = (ok, m["nn_recall"] if ok else f1)
        if best is None or key > best[0]:
            best = (key, float(t_a))
    return {"accented": best[1], "wrong": t_w, "unjudged_below": UNJUDGED_BELOW}


# ---------------------------------------------------------------- export

def compact_tree(node):
    """prune_tree without the fields prediction cannot use: `default_left` and `missing_type`
    on categorical splits and on numerical splits with missing_type None (Rust defaults them)."""
    if "leaf_value" in node:
        return node
    out = {k: node[k] for k in ("split_feature", "threshold", "decision_type")}
    if node["decision_type"] != "==" and node["missing_type"] != "None":
        out["default_left"], out["missing_type"] = node["default_left"], node["missing_type"]
    out["left_child"], out["right_child"] = compact_tree(node["left_child"]), compact_tree(node["right_child"])
    return out


def ensemble_json(booster):
    dump = booster.dump_model()
    assert dump["feature_names"] == NAMES
    return {"objective": dump["objective"], "num_class": dump["num_class"], "feature_names": dump["feature_names"],
            "tree_info": [{"tree_structure": compact_tree(prune_tree(t["tree_structure"]))} for t in dump["tree_info"]]}


def head_json(kind, ensemble, iso):
    """A head references one of the file's `ensembles` (the ordinal model is shared)."""
    return {"kind": kind, "link": "logistic" if kind == "binary" else "negate", "ensemble": ensemble,
            "calibration": {"kind": "isotonic", "x": [float(v) for v in iso.X_thresholds_],
                            "y": [float(v) for v in iso.y_thresholds_]}}


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


# ---------------------------------------------------------------- main

def load_set(prefix, sa=None, q=None):
    """A `mdd-freedecode` dump (`<prefix>.*.jsonl` shards) joined with `labels_<name>.json`
    (clips.py). Adds acc, spk, l1, kind, rung and `mild` (so762 top-quartile speaker or
    synthetic 10% rung) per phone."""
    pre = Path(prefix)
    shards = sorted(pre.parent.glob(pre.name + ".*.jsonl"))
    assert shards, f"no shards for {prefix}"
    name = pre.name[len("fd_"):]
    lab = json.loads((pre.parent / f"labels_{name}.json").read_text())
    d = load_dump(shards, need_labels=False)
    rows = [lab[u] for u in d["utt"]]
    d["acc"] = np.array([r["acc"][k] for r, k in zip(rows, d["pos"])], np.float32)
    d["spk"] = np.array([r["spk"] for r in rows])
    d["l1"] = np.array([r["l1"] or "" for r in rows])
    d["kind"] = np.array([r.get("kind", name) for r in rows])
    d["rung"] = np.array([r.get("rung", "") for r in rows])
    if sa is not None:
        d["mild"] = np.array([sa.get(s, -1) >= q for s in d["spk"]])
    else:
        d["mild"] = d["rung"] == "mild"
    return d


def concat(a, b):
    return {k: np.concatenate([a[k], b[k]]) for k in a if k in b}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--dumps", default="out", help="dir with fd_<set>.*.jsonl and labels_<set>.json")
    ap.add_argument("--so762", default=None, help="speechocean762 dir (default $CLEARSPEAK_ML_DIR/data/speechocean762)")
    ap.add_argument("--acoustic-model", required=True, help="the served ONNX file the dumps were made with")
    ap.add_argument("--model-out", default="model/mdd-gbdt-v3.json")
    ap.add_argument("--fixture-out", default=str(REPO / "crates/mdd/tests/fixtures/parity_v3.json"))
    ap.add_argument("--extra-rows", action="append", default=[],
                    help="extra TRAIN set name, e.g. synth_dev (PA-EVAL-1 dev half; its voices are disjoint "
                         "from synth_test). Repeatable.")
    ap.add_argument("--report-sets", default="so762_test,synth_test")
    ap.add_argument("--no-free", action="store_true", help="drop the PA-ML-3 free-decode columns")
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--lr", type=float, default=0.1)
    ap.add_argument("--ord-weight", type=float, default=3.0)
    a = ap.parse_args()
    global LR, ORD_WEIGHT, NAMES
    LR, ORD_WEIGHT = a.lr, a.ord_weight
    NAMES = P.FEATURE_NAMES_V2 + ([] if a.no_free else P.FREE_NAMES)
    import os
    so = Path(a.so762 or Path(os.environ["CLEARSPEAK_ML_DIR"]) / "data/speechocean762")
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    D = Path(a.dumps)
    l1maps = P.l1_substitutions(REPO / "content/l1_profiles")
    scores = json.loads((so / "resource/scores.json").read_text())
    sa_tr = speaker_accuracy(scores, read_kv(so / "train/utt2spk"))
    sa_te = speaker_accuracy(scores, read_kv(so / "test/utt2spk"))
    q_tr, q_te = np.quantile(list(sa_tr.values()), 0.75), np.quantile(list(sa_te.values()), 0.75)
    tr = load_set(D / "fd_so762_train", sa_tr, q_tr)
    for e in a.extra_rows:
        ex = load_set(D / f"fd_{e}")
        assert not set(ex["spk"]) & set(tr["spk"]), "extra rows share speakers with train"
        tr = concat(tr, ex)
    rep_sets = {}
    for name in a.report_sets.split(","):
        rep_sets[name] = load_set(D / f"fd_{name}", sa_te, q_te) if name.startswith("so762") else load_set(D / f"fd_{name}")
        assert not set(rep_sets[name]["spk"]) & set(tr["spk"]), f"{name} shares speakers with train"
    nat = load_set(D / "fd_libri")
    use_free = not a.no_free
    xtr = build_x(tr, l1maps, use_free)
    xn = build_x(nat, l1maps, use_free)
    xrep = {k: build_x(v, l1maps, use_free) for k, v in rep_sets.items()}
    y3tr = levels(tr["acc"])
    gtr = tr["spk"]
    # LibriSpeech: half the speakers tune the thresholds, the other half report
    nspk = sorted(set(nat["spk"]))
    tune_spk = set(nspk[0::2])
    ntune = np.array([s in tune_spk for s in nat["spk"]])
    tts_tr = tr["kind"] == "native_tts"  # native TTS voices in the extra (dev) rows
    print(f"train {len(y3tr)} phones (native/accented/wrong {np.bincount(y3tr, minlength=3) / len(y3tr)}), "
          + ", ".join(f"{k} {len(v['acc'])}" for k, v in rep_sets.items())
          + f", libri {len(xn)} ({ntune.sum()} tune / {(~ntune).sum()} report), {len(NAMES)} columns", flush=True)
    folds = list(GroupKFold(5).split(xtr, y3tr, gtr))

    targets = {"accented": y3tr >= 1, "wrong": y3tr == 2}
    grid = [{"num_leaves": nl, "min_child_samples": mc} for nl in (15, 31, 63) for mc in (20, 100)]
    if a.quick:
        grid = grid[:1]
    results = {"binary": {h: [] for h in targets}, "ordinal": []}
    for cfg in grid:
        for h, y in targets.items():
            t0 = time.time()
            oof, iters = cv(xtr, y.astype(float), folds, cfg, "binary")
            s = to_score(oof, "binary")
            r = {"head": h, "cfg": cfg, "oof_ap": average_precision_score(y, s), "oof_auc": roc_auc_score(y, s),
                 "iters": iters, "secs": time.time() - t0}
            print(json.dumps(r), flush=True)
            results["binary"][h].append((r, oof))
        t0 = time.time()
        w_ord = np.where(y3tr >= 1, ORD_WEIGHT, 1.0) if ORD_WEIGHT != 1.0 else None
        oof, iters = cv(xtr, tr["acc"].astype(float), folds, cfg, "ordinal", w_ord)
        s = to_score(oof, "ordinal")
        r = {"head": "ordinal", "cfg": cfg, "iters": iters, "secs": time.time() - t0,
             **{f"oof_ap_{h}": average_precision_score(y, s) for h, y in targets.items()},
             **{f"oof_auc_{h}": roc_auc_score(y, s) for h, y in targets.items()}}
        print(json.dumps(r), flush=True)
        results["ordinal"].append((r, oof))

    chosen, oof_score = {}, {}
    best_ord = max(results["ordinal"], key=lambda t: t[0]["oof_ap_accented"] + t[0]["oof_ap_wrong"])
    for h in targets:
        bb = max(results["binary"][h], key=lambda t: t[0]["oof_ap"])
        if best_ord[0][f"oof_ap_{h}"] > bb[0]["oof_ap"]:
            chosen[h] = {"kind": "ordinal", "cfg": best_ord[0]["cfg"], "iters": best_ord[0]["iters"],
                         "oof_ap": best_ord[0][f"oof_ap_{h}"], "binary_oof_ap": bb[0]["oof_ap"]}
            oof_score[h] = to_score(best_ord[1], "ordinal")
        else:
            chosen[h] = {"kind": "binary", "cfg": bb[0]["cfg"], "iters": bb[0]["iters"], "oof_ap": bb[0]["oof_ap"],
                         "ordinal_oof_ap": best_ord[0][f"oof_ap_{h}"]}
            oof_score[h] = to_score(bb[1], "binary")
    print("chosen", json.dumps(chosen))
    iso = {h: fit_iso(oof_score[h], targets[h]) for h in targets}
    pa_oof, pw_oof = iso["accented"].predict(oof_score["accented"]), iso["wrong"].predict(oof_score["wrong"])
    # OOF AP per source, for the report
    oof_by_source = {}
    for src, m in (("so762", tr["kind"] == "so762_train"), ("synth", tr["kind"] != "so762_train")):
        if m.any() and (y3tr[m] >= 1).any():
            oof_by_source[src] = {"ap_accented": average_precision_score(y3tr[m] >= 1, pa_oof[m]),
                                  "ap_wrong": average_precision_score(y3tr[m] == 2, pw_oof[m])}
    print("oof by source", json.dumps(oof_by_source))

    # final refit on all of train (one booster per distinct model)
    boosters = {}
    for h in targets:
        c = chosen[h]
        key = (c["kind"], json.dumps(c["cfg"]), h if c["kind"] == "binary" else "ord")
        if key not in boosters:
            yv = targets[h].astype(float) if c["kind"] == "binary" else tr["acc"].astype(float)
            n_iter = int(round(np.mean(c["iters"]) * 1.1))
            wv = np.where(y3tr >= 1, ORD_WEIGHT, 1.0) if (c["kind"] == "ordinal" and ORD_WEIGHT != 1.0) else None
            d = lgb.Dataset(xtr, yv, weight=wv, feature_name=NAMES, categorical_feature=CAT)
            boosters[key] = lgb.train(params(c["cfg"], "binary" if c["kind"] == "binary" else "regression"), d, n_iter)
        c["booster_key"] = key
    def predict(h, x):
        c = chosen[h]
        return iso[h].predict(to_score(boosters[c["booster_key"]].predict(x, raw_score=True), c["kind"]))
    pa_n, pw_n = predict("accented", xn), predict("wrong", xn)

    # thresholds per strictness: train OOF (detection, mild guard, native TTS guard) and LibriSpeech tune
    natives_tune = [(pa_n[ntune], pw_n[ntune], nat["frames"][ntune])]
    if tts_tr.any():
        natives_tune.append((pa_oof[tts_tr], pw_oof[tts_tr], tr["frames"][tts_tr]))
    det = ~tts_tr  # detection pool: so762 + synthetic L1 substitutions
    tables = {}
    for mode, tg in (("gates_first", TARGETS), ("recall_first", TARGETS_RECALL)):
        table = {}
        for s in STRICTNESS:
            table[s] = tune(pa_oof[det], pw_oof[det], y3tr[det], tr["mild"][det], tr["frames"][det],
                            natives_tune, tg[s])
            lev = decide(pa_oof[det], pw_oof[det], table[s]["accented"], table[s]["wrong"], frames=tr["frames"][det])
            table[s]["oof"] = {**metrics(lev, y3tr[det], tr["mild"][det]),
                               **worst_native(natives_tune, table[s])}
            print(mode, s, json.dumps(table[s]), flush=True)
        tables[mode] = table

    # ---- report sets (so762 test, synthetic test, pooled) and LibriSpeech report speakers, used once
    pred = {k: (predict("accented", x), predict("wrong", x)) for k, x in xrep.items()}
    nat_rep = {"libri": (pa_n[~ntune], pw_n[~ntune], nat["frames"][~ntune])}
    for k, d in rep_sets.items():
        m = d["kind"] == "native_tts"
        if m.any():
            nat_rep[f"{k}_native_tts"] = (pred[k][0][m], pred[k][1][m], d["frames"][m])
    def evaluate(t):
        res = {}
        pools = {}
        for k, d in rep_sets.items():
            m = d["kind"] != "native_tts"
            pools[k] = (pred[k][0][m], pred[k][1][m], levels(d["acc"][m]), d["mild"][m], d["frames"][m], d["l1"][m])
        if len(pools) > 1:
            pools["pooled"] = tuple(np.concatenate([p[i] for p in pools.values()]) for i in range(6))
        for k, (pa, pw, y3, mild, fr, l1) in pools.items():
            lev = decide(pa, pw, t["accented"], t["wrong"], frames=fr)
            m = metrics(lev, y3, mild)
            m["confusion"] = [[int(((y3 == i) & (lev == j)).sum()) for j in range(4)] for i in range(3)]
            m["per_l1_nn_recall"] = {c: metrics(lev[l1 == c], y3[l1 == c])["nn_recall"]
                                     for c in sorted(set(l1)) if c and (y3[l1 == c] >= 1).any()}
            res[k] = m
        for k, (pa, pw, fr) in nat_rep.items():
            res[k] = native_ff(decide(pa, pw, t["accented"], t["wrong"], frames=fr))
        return res
    test = {mode: {s: evaluate(tables[mode][s]) for s in STRICTNESS} for mode in tables}
    for mode in test:
        for s in STRICTNESS:
            print("TEST", mode, s, json.dumps({k: {kk: round(vv, 4) for kk, vv in v.items() if isinstance(vv, float)}
                                               for k, v in test[mode][s].items()}), flush=True)
    te = rep_sets["so762_test"]
    pa_te, pw_te = pred["so762_test"]
    y3te = levels(te["acc"])
    t = tables["gates_first"]["clear"]
    lev = decide(pa_te, pw_te, t["accented"], t["wrong"], frames=te["frames"])
    per_phone = []
    for j, ph in enumerate(P.ALL):
        m = te["expected"] == j
        if not m.any():
            continue
        r = metrics(lev[m], y3te[m]); r.update(phone=ph, n=int(m.sum()), accented=int((y3te[m] == 1).sum()),
                                                wrong=int((y3te[m] == 2).sum()))
        r["auc_accented"] = roc_auc_score(y3te[m] >= 1, pa_te[m]) if 0 < (y3te[m] >= 1).sum() < m.sum() else None
        r["auc_wrong"] = roc_auc_score(y3te[m] == 2, pw_te[m]) if 0 < (y3te[m] == 2).sum() < m.sum() else None
        per_phone.append(r)
    ranking = {}
    for k, d in rep_sets.items():
        m = d["kind"] != "native_tts"
        y3 = levels(d["acc"][m]); pa, pw = pred[k][0][m], pred[k][1][m]
        ranking[k] = {"auc_accented": roc_auc_score(y3 >= 1, pa), "ap_accented": average_precision_score(y3 >= 1, pa),
                      "auc_wrong": roc_auc_score(y3 == 2, pw), "ap_wrong": average_precision_score(y3 == 2, pw)}
    calib = {}
    for h, p, y in (("accented", pa_te, y3te >= 1), ("wrong", pw_te, y3te == 2)):
        bins = np.linspace(0, 1, 11); rows = []
        for lo, hi in zip(bins[:-1], bins[1:]):
            m = (p >= lo) & ((p < hi) if hi < 1 else (p <= hi))
            if m.any():
                rows.append({"bin": [float(lo), float(hi)], "n": int(m.sum()), "mean_p": float(p[m].mean()),
                             "frac": float(y[m].mean())})
        calib[h] = rows
    booster0 = boosters[chosen["wrong"]["booster_key"]]
    gain = sorted(zip(NAMES, booster0.feature_importance("gain").tolist()), key=lambda t: -t[1])
    free_rank = {n: [i for i, (m, _) in enumerate(gain) if m == n][0] + 1 for n in P.FREE_NAMES if n in NAMES}

    # ---- export
    keys = sorted({chosen[h]["booster_key"] for h in targets})
    heads = {h: head_json(chosen[h]["kind"], keys.index(chosen[h]["booster_key"]), iso[h]) for h in targets}
    am = Path(a.acoustic_model)
    strip = lambda tb: {s: {k: tb[s][k] for k in ("accented", "wrong", "unjudged_below")} for s in STRICTNESS}
    model = {
        "format": FORMAT, "interface": INTERFACE, "version": VERSION,
        "feature_source": {"model": am.name, "sha256": sha256(am)},
        "feature_names": NAMES, "categorical": CAT, "phones": P.ALL, "none_id": P.NONE_ID,
        "no_sub_margin": float(P.NO_SUB_MARGIN),
        "levels": {"native_from": NATIVE_FROM, "wrong_below": WRONG_BELOW},
        "ensembles": [ensemble_json(boosters[k]) for k in keys],
        "heads": heads,
        "strictness": strip(tables["gates_first"]),
        "strictness_recall_first": strip(tables["recall_first"]),
        "default_strictness": "clear",
        "l1_substitutions": {k: {e: sorted(v) for e, v in sorted(m.items())} for k, m in sorted(l1maps.items())},
        "meta": {"trained_on": "speechocean762 train (125 speakers)" + "".join(f" + {e}" for e in a.extra_rows),
                 "label": "mean expert phone accuracy: >= 1.5 native, >= 0.5 accented, else wrong; synthetic: exact",
                 "heads": {h: {k: v for k, v in chosen[h].items() if k in ("kind", "cfg", "oof_ap")} for h in targets},
                 "learning_rate": LR, "ordinal_weight_non_native": ORD_WEIGHT,
                 "free_decode_columns": use_free,
                 "thresholds_from": "train OOF (5-fold by speaker/voice) + LibriSpeech test-clean tune speakers",
                 "strictness_recall_first": "alternative table (max recall at precision >= 0.55, every guard); "
                                            "not read by crates/mdd",
                 "confidence": "(max three-level posterior - 1/3) / (2/3); unjudged below `unjudged_below`"},
    }
    mp = Path(a.model_out); mp.parent.mkdir(parents=True, exist_ok=True)
    mp.write_text(json.dumps(model, separators=(",", ":")))
    report = {"grid": {"binary": {h: [r for r, _ in v] for h, v in results["binary"].items()},
                       "ordinal": [r for r, _ in results["ordinal"]]},
              "chosen": {h: {k: v for k, v in c.items() if k != "booster_key"} for h, c in chosen.items()},
              "oof_by_source": oof_by_source,
              "tables": tables, "test": test, "ranking_test": ranking,
              "per_phone_clear": per_phone, "calibration_test": calib, "model_bytes": mp.stat().st_size,
              "feature_gain_rank_free": free_rank, "feature_gain_top15": gain[:15],
              "counts": {"train": np.bincount(y3tr, minlength=3).tolist(),
                         **{k: np.bincount(levels(v["acc"]), minlength=3).tolist() for k, v in rep_sets.items()},
                         "native_tune": int(ntune.sum()), "native_report": int((~ntune).sum())},
              "feature_source": model["feature_source"]}
    (out / "report.json").write_text(json.dumps(report, indent=2, default=float))
    print(f"model {mp} ({mp.stat().st_size} bytes)")
    write_fixture(te, tables["gates_first"], chosen, boosters, iso, l1maps, use_free, Path(a.fixture_out), mp)


def write_fixture(te, table, chosen, boosters, iso, l1maps, use_free, path, model_path, n_utts=24, seed=7):
    """Whole test utterances with Python predictions of both heads (Rust parity test)."""
    rng = np.random.default_rng(seed)
    y3 = levels(te["acc"])
    utts = np.unique(te["utt"])
    bad = np.unique(te["utt"][y3 >= 1])
    pick = sorted(set(rng.choice(bad, n_utts // 2, replace=False)) |
                  set(rng.choice(np.setdiff1d(utts, bad), n_utts - n_utts // 2, replace=False)))
    out = []
    for k, u in enumerate(pick):
        idx = np.flatnonzero(te["utt"] == u)
        l1 = ["zh", None, "ja"][k % 3]
        sel = {key: te[key][idx] for key in te}
        sel["l1"] = np.full(len(idx), l1 or "*")
        x = build_x(sel, l1maps, use_free)
        heads = {}
        for h in ("accented", "wrong"):
            c = chosen[h]
            raw = boosters[c["booster_key"]].predict(x, raw_score=True)
            heads[h] = (raw, iso[h].predict(to_score(raw, c["kind"])))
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
                "free": ({"word_lr": f32(te["free"][i][0]), "match": bool(te["free"][i][1]),
                          "post": f32(te["free"][i][2]), "ins_adj": bool(te["free"][i][3])} if use_free else None),
                "raw_accented": float(heads["accented"][0][j]), "p_accented": float(heads["accented"][1][j]),
                "raw_wrong": float(heads["wrong"][0][j]), "p_wrong": float(heads["wrong"][1][j]),
                "levels": {s: LEVEL_NAMES[int(decide(np.array([heads["accented"][1][j]]), np.array([heads["wrong"][1][j]]),
                                                     table[s]["accented"], table[s]["wrong"],
                                                     frames=np.array([te["frames"][i]]))[0])]
                           for s in STRICTNESS},
                "confidence": float(confidence(heads["accented"][1][j], heads["wrong"][1][j])),
                "label": LEVEL_NAMES[int(y3[i])],
            })
        out.append({"utt": str(u), "l1": l1, "rows": rows})
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"model": f"ml/mdd/{model_path.as_posix()}", "utterances": out}, separators=(",", ":")))
    print(f"fixture: {len(out)} utterances, {sum(len(u['rows']) for u in out)} rows -> {path} "
          f"({path.stat().st_size} bytes)")


LEVEL_NAMES = ["native", "accented", "wrong", "unjudged"]

if __name__ == "__main__":
    main()
