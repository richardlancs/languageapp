"""Step 3 experiment: fine-tune the top K transformer layers of model A with a per-phone
mispronunciation head on speechocean762 train (MPS, bounded time).

  cache: run the frozen model once and store hidden_states[24-K] (the input to the first
         trainable layer) per frame, fp16, under out/.
  train: fine-tune layers[24-K:] + final layer_norm + a head that mean-pools the span of
         each phone and adds a phone-id embedding and the GBDT input features. Validation
         is fold 0 of train.py's speaker folds, so the numbers compare with the GBDT's OOF
         predictions on the same phones.

Usage (from ml/mdd):
  python ft_top.py cache --k 4
  python ft_top.py train --k 4 --run out/run1 --minutes 60
"""
import argparse
import json
import time
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
from sklearn.metrics import average_precision_score, roc_auc_score
from transformers import AutoModelForCTC, AutoProcessor

import phones as P
from extract import MODEL, load_split
from mddmetrics import best_threshold, build_x

REPO = Path(__file__).resolve().parents[2]


def cache(k):
    dev = torch.device("mps")
    proc = AutoProcessor.from_pretrained(MODEL)
    model = AutoModelForCTC.from_pretrained(MODEL).eval().to(dev)
    li = 24 - k
    for split in ["train", "test"]:
        chunks, offs, utts, t0 = [], [0], [], time.time()
        for utt, _, path, _ in load_split(split):
            wav, _ = sf.read(path, dtype="float32")
            x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values.to(dev)
            with torch.inference_mode():
                h = model(x, output_hidden_states=True).hidden_states[li][0]
            chunks.append(h.half().cpu().numpy()); offs.append(offs[-1] + len(h)); utts.append(utt)
        np.save(f"out/cache_L{li}_{split}.npy", np.concatenate(chunks))
        np.savez(f"out/cache_L{li}_{split}_index.npz", offs=np.array(offs), utts=np.array(utts))
        print(split, len(utts), offs[-1], f"{time.time() - t0:.0f}s", flush=True)


class Head(torch.nn.Module):
    def __init__(self, layers, norm, n_feat):
        super().__init__()
        self.layers = torch.nn.ModuleList(layers)
        self.norm = norm
        self.emb = torch.nn.Embedding(39, 32)
        self.mlp = torch.nn.Sequential(torch.nn.Dropout(0.2), torch.nn.Linear(1024 + 32 + n_feat, 256),
                                       torch.nn.GELU(), torch.nn.Dropout(0.2), torch.nn.Linear(256, 1))

    def forward(self, h, starts, lens, exp, feat):
        for l in self.layers:
            h = l(h)
        h = self.norm(h)[0]  # (T, 1024)
        # mean over each phone's span via a (n_phones, T) averaging matrix
        T = h.shape[0]
        t = torch.arange(T, device=h.device)[None]
        m = ((t >= starts[:, None]) & (t < (starts + lens)[:, None])).float()
        pooled = (m @ h) / lens[:, None].clamp(min=1).float()
        return self.mlp(torch.cat([pooled, self.emb(exp), feat], 1))[:, 0]


def train(k, run, minutes, lr_top, epochs):
    dev = torch.device("mps")
    li = 24 - k
    subs = P.l1_substitutions(REPO / "content/l1_profiles")["zh"]
    d = dict(np.load("out/feat_train.npz"))
    y = d["label"].astype(np.float32)
    fold = np.load(Path(run) / "folds.npy")
    x = build_x(d, subs)
    num = np.delete(x, [P.FEATURE_NAMES.index(c) for c in P.CATEGORICAL], 1)
    mu, sd = num[fold != 0].mean(0), num[fold != 0].std(0) + 1e-5
    num = ((num - mu) / sd).astype(np.float32)
    H = np.load(f"out/cache_L{li}_train.npy", mmap_mode="r")
    idx = np.load(f"out/cache_L{li}_train_index.npz")
    off = {u: (a, b) for u, a, b in zip(idx["utts"], idx["offs"][:-1], idx["offs"][1:])}
    # group phone rows by utterance
    by_utt = {}
    for i, u in enumerate(d["utt"]):
        by_utt.setdefault(u, []).append(i)
    utts = sorted(by_utt)
    val_utts = [u for u in utts if fold[by_utt[u][0]] == 0]
    tr_utts = [u for u in utts if fold[by_utt[u][0]] != 0]

    base = AutoModelForCTC.from_pretrained(MODEL)
    enc = base.wav2vec2.encoder
    net = Head([enc.layers[i] for i in range(li, 24)], enc.layer_norm, num.shape[1]).to(dev)
    top = [p for n, p in net.named_parameters() if n.startswith(("layers", "norm"))]
    head = [p for n, p in net.named_parameters() if not n.startswith(("layers", "norm"))]
    opt = torch.optim.AdamW([{"params": top, "lr": lr_top}, {"params": head, "lr": 1e-3}], weight_decay=1e-2)

    def batch(u):
        a, b = off[u]
        rows = np.array(by_utt[u])
        h = torch.from_numpy(np.asarray(H[a:b], dtype=np.float32))[None].to(dev)
        st = torch.from_numpy(d["start_frame"][rows]).to(dev)
        ln = torch.from_numpy(d["frames"][rows]).to(dev)
        ex = torch.from_numpy(d["expected"][rows]).to(dev)
        ft = torch.from_numpy(num[rows]).to(dev)
        return rows, (h, st, ln, ex, ft)

    def evaluate():
        net.eval(); p = np.zeros(len(y))
        with torch.no_grad():
            for u in val_utts:
                rows, b = batch(u)
                p[rows] = torch.sigmoid(net(*b)).cpu().numpy()
        vm = fold == 0
        return p[vm], y[vm].astype(bool)

    t0, rng, log, best = time.time(), np.random.default_rng(0), [], None
    accum = 8
    for ep in range(epochs):
        net.train()
        order = rng.permutation(len(tr_utts))
        for s, j in enumerate(order):
            rows, b = batch(tr_utts[j])
            loss = torch.nn.functional.binary_cross_entropy_with_logits(
                net(*b), torch.from_numpy(y[rows]).to(dev), reduction="sum") / 100.0
            (loss / accum).backward()
            if (s + 1) % accum == 0:
                torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
                opt.step(); opt.zero_grad()
            if time.time() - t0 > minutes * 60:
                break
        pv, yv = evaluate()
        r = {"epoch": ep + 1, "val_ap": average_precision_score(yv, pv), "val_auc": roc_auc_score(yv, pv),
             "val_f1_best": best_threshold(yv, pv)[1], "mins": (time.time() - t0) / 60}
        print(json.dumps(r), flush=True); log.append(r)
        if best is None or r["val_ap"] > best["val_ap"]:
            best = r
        if time.time() - t0 > minutes * 60:
            break
    gb = np.load(Path(run) / "oof.npy")[fold == 0]
    yv = y[fold == 0].astype(bool)
    res = {"k": k, "lr_top": lr_top, "log": log, "best": best,
           "gbdt_fold0_ap": average_precision_score(yv, gb), "gbdt_fold0_auc": roc_auc_score(yv, gb),
           "gbdt_fold0_f1_best": best_threshold(yv, gb)[1]}
    print(json.dumps({k2: v for k2, v in res.items() if k2 != "log"}, indent=2))
    (Path(run) / f"ft_top_k{k}.json").write_text(json.dumps(res, indent=2))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["cache", "train"])
    ap.add_argument("--k", type=int, default=4)
    ap.add_argument("--run", default="out/run1")
    ap.add_argument("--minutes", type=float, default=60)
    ap.add_argument("--lr-top", type=float, default=2e-5)
    ap.add_argument("--epochs", type=int, default=8)
    a = ap.parse_args()
    if a.cmd == "cache":
        cache(a.k)
    else:
        train(a.k, a.run, a.minutes, a.lr_top, a.epochs)


if __name__ == "__main__":
    main()
