"""Step 3 experiment: a small MLP head on model A's hidden states, pooled over each
phone's aligned frames, plus the GBDT input features. Same 5 speaker folds as train.py,
so its out-of-fold (OOF) numbers compare directly with the GBDT's.

Adopting this would need the scoring service to export a hidden layer from the ONNX
model and pool it per phone (a change to crates/scoring and to PhoneFeatures).

Usage (from ml/mdd): python hidden_head.py --run out/run1 --layer 18 [--test]
"""
import argparse
import json
import time
from pathlib import Path

import numpy as np
import torch
from sklearn.metrics import average_precision_score, roc_auc_score

import phones as P
from mddmetrics import best_threshold, build_x, prf

REPO = Path(__file__).resolve().parents[2]


def make_x(d, layer, subs, mu=None, sd=None):
    base = build_x(d, subs)
    # one-hot the categorical ids so the MLP can use them
    oh = [np.eye(40, dtype=np.float32)[base[:, P.FEATURE_NAMES.index(c)].astype(int)] for c in P.CATEGORICAL]
    num = np.delete(base, [P.FEATURE_NAMES.index(c) for c in P.CATEGORICAL], 1)
    h = d[f"hidden_{layer}"].astype(np.float32)
    x = np.concatenate([h, num], 1)
    if mu is None:
        mu, sd = x.mean(0), x.std(0) + 1e-5
    x = (x - mu) / sd
    return np.concatenate([x] + oh, 1).astype(np.float32), mu, sd


def fit(x, y, xv, yv, dev, epochs=30, seed=0):
    torch.manual_seed(seed)
    net = torch.nn.Sequential(torch.nn.Dropout(0.2), torch.nn.Linear(x.shape[1], 256), torch.nn.GELU(),
                              torch.nn.Dropout(0.3), torch.nn.Linear(256, 64), torch.nn.GELU(),
                              torch.nn.Linear(64, 1)).to(dev)
    opt = torch.optim.AdamW(net.parameters(), lr=1e-3, weight_decay=1e-2)
    X = torch.from_numpy(x).to(dev); Y = torch.from_numpy(y.astype(np.float32)).to(dev)
    XV = torch.from_numpy(xv).to(dev)
    best, best_p, bad, best_ep = -1, None, 0, epochs
    for ep in range(epochs):
        net.train()
        perm = torch.randperm(len(X), device=dev)
        for i in range(0, len(X), 512):
            b = perm[i:i + 512]
            loss = torch.nn.functional.binary_cross_entropy_with_logits(net(X[b])[:, 0], Y[b])
            opt.zero_grad(); loss.backward(); opt.step()
        net.eval()
        with torch.no_grad():
            pv = torch.sigmoid(net(XV)[:, 0]).cpu().numpy()
        if yv is None:
            best_p = pv
            continue
        ap = average_precision_score(yv, pv)
        if ap > best:
            best, best_p, bad, best_ep = ap, pv, 0, ep + 1
        else:
            bad += 1
            if bad >= 5:
                break
    return best_p, best_ep


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--run", required=True)
    ap.add_argument("--layer", type=int, default=18)
    ap.add_argument("--test", action="store_true", help="also report test numbers (only for the record)")
    a = ap.parse_args()
    dev = torch.device("mps" if torch.backends.mps.is_available() else "cpu")
    subs = P.l1_substitutions(REPO / "content/l1_profiles")["zh"]
    tr = dict(np.load("out/feat_train.npz")); te = dict(np.load("out/feat_test.npz"))
    y = tr["label"].astype(bool)
    fold = np.load(Path(a.run) / "folds.npy")
    oof = np.zeros(len(y)); t0 = time.time(); eps = []
    for k in range(5):
        trm, vam = fold != k, fold == k
        x, mu, sd = make_x({kk: v[trm] if v.shape[:1] == y.shape else v for kk, v in tr.items()}, a.layer, subs)
        xv, _, _ = make_x({kk: v[vam] if v.shape[:1] == y.shape else v for kk, v in tr.items()}, a.layer, subs, mu, sd)
        # early stopping on the held-out fold, as the GBDT does
        oof[vam], ep = fit(x, y[trm], xv, y[vam], dev)
        eps.append(ep)
        print(f"fold {k} done {time.time() - t0:.0f}s", flush=True)
    np.save(Path(a.run) / f"hidden_head_L{a.layer}_oof.npy", oof)
    gb = np.load(Path(a.run) / "oof.npy")
    res = {"layer": a.layer, "mlp_oof_ap": average_precision_score(y, oof), "mlp_oof_auc": roc_auc_score(y, oof),
           "mlp_oof_f1": best_threshold(y, oof)[1], "best_epochs": eps, "gbdt_oof_ap": average_precision_score(y, gb),
           "gbdt_oof_f1": best_threshold(y, gb)[1],
           "mean_with_gbdt_oof_ap": average_precision_score(y, (oof + gb) / 2),
           "mean_with_gbdt_oof_f1": best_threshold(y, (oof + gb) / 2)[1], "secs": time.time() - t0}
    if a.test:
        thr, _ = best_threshold(y, oof)
        x, mu, sd = make_x(tr, a.layer, subs)
        xt, _, _ = make_x(te, a.layer, subs, mu, sd)
        pt, _ = fit(x, y, xt, None, dev, epochs=int(round(np.mean(eps))))
        yt = te["label"].astype(bool)
        res["test"] = prf(yt, pt >= thr); res["test"]["auc"] = roc_auc_score(yt, pt)
    print(json.dumps(res, indent=2))
    (Path(a.run) / f"hidden_head_L{a.layer}.json").write_text(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
