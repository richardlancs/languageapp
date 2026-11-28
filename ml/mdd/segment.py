"""Step 3 (Rust-integration round): local variant re-alignment and segment features.

For expected phone i, the *window* is the frames from just after phone i-2's span
(0 if i < 2) up to the start of phone i+2's span (T if there is none). Inside it we
CTC-align the target sequence [prev, X, next] (prev/next only where they exist), with
torchaudio forced_align, for:
  * X = the expected token (canonical),
  * X = each other phone's token (all 41 tokens: AH and ER have two),
  * X removed (deletion).
The path score is the sum of the per-frame log-probs on the Viterbi path. Features:
  del_delta     score(deletion) - score(canonical)
  sub_delta     max over tokens of other phones of score(X) - score(canonical)
  sub_best      phone id of that best token (categorical)
  l1_delta      same max restricted to the L1 profile's substitutes (-100 if none listed)
  seg_blank     mean over the phone's own span of lp[blank]
  win_exp_peak  max over window frames of the expected phone's 39-column log posterior
A variant that cannot be aligned in the window (too few frames) scores -inf; deltas are
clipped to [-100, 100].

Usage (from ml/mdd): python segment.py --split train --out out/seg_train.npz
"""
import argparse
import time

import numpy as np
import soundfile as sf
import torch
import torchaudio.functional as AF
from transformers import AutoModelForCTC, AutoProcessor

import phones as P
from extract import MODEL, load_split, phone_columns, spans_from_alignment

CLIP = 100.0
SEG_NAMES = ["del_delta", "sub_delta", "sub_best", "l1_delta", "seg_blank", "win_exp_peak"]


def path_score(lp, targets, blank):
    if not targets:
        return float(lp[:, blank].sum())
    need = len(targets) + sum(a == b for a, b in zip(targets, targets[1:]))
    if lp.shape[0] < need:
        return -np.inf
    _, sc = AF.forced_align(lp[None], torch.tensor([targets], dtype=torch.int32), blank=blank)
    return float(sc[0].sum())


def candidates(vocab):
    """(token id, phone index) for every token of the 39 phones (41 tokens)."""
    out = []
    for j, p in enumerate(P.ALL):
        for t in (P.MERGED[p] if p in P.MERGED else (P.TOKEN[p],)):
            out.append((vocab[t], j))
    return out


def segment_features(lp, ids, spans, expected, subs, cands, blank, lp39):
    """Rows of SEG_NAMES for one utterance. `spans` are (start, end) frame ranges."""
    T, n = lp.shape[0], len(ids)
    rows = []
    for i in range(n):
        w0 = spans[i - 2][1] if i >= 2 else 0
        w1 = spans[i + 2][0] if i + 2 < n else T
        win = lp[w0:w1]
        pre = [ids[i - 1]] if i >= 1 else []
        post = [ids[i + 1]] if i + 1 < n else []
        canon = path_score(win, pre + [ids[i]] + post, blank)
        dl = path_score(win, pre + post, blank) - canon
        best, best_j, l1 = -np.inf, P.NONE_ID, -np.inf
        sset = {P.IDX[s] for s in subs.get(P.ALL[expected[i]], ())}
        for tok, j in cands:
            if j == expected[i]:
                continue
            d = path_score(win, pre + [tok] + post, blank) - canon
            if d > best:
                best, best_j = d, j
            if j in sset and d > l1:
                l1 = d
        if not sset:
            l1 = -CLIP
        s, e = spans[i]
        rows.append([np.clip(dl, -CLIP, CLIP), np.clip(best, -CLIP, CLIP), best_j, np.clip(l1, -CLIP, CLIP),
                     float(lp[s:e, blank].mean()), float(lp39[w0:w1, expected[i]].max())])
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--split", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    torch.set_num_threads(8)
    proc = AutoProcessor.from_pretrained(MODEL)
    model = AutoModelForCTC.from_pretrained(MODEL).eval()
    vocab = proc.tokenizer.get_vocab(); blank = proc.tokenizer.pad_token_id
    cols = phone_columns(vocab)
    cands = candidates(vocab)
    from pathlib import Path
    subs = P.l1_substitutions(Path(__file__).resolve().parents[2] / "content/l1_profiles")["zh"]
    rows_all, utts, pos = [], [], []
    rows = load_split(a.split)[: a.limit or None]
    t0 = time.time()
    for k, (utt, _, path, phones) in enumerate(rows):
        wav, _ = sf.read(path, dtype="float32")
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values
        with torch.inference_mode():
            lp = torch.log_softmax(model(x).logits[0].float(), -1)
        ids = [vocab[P.token(ph)] for ph, *_ in phones]
        ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=blank)
        fr = spans_from_alignment(ali[0].tolist(), len(ids), blank)
        spans = [(f[0], f[-1] + 1) for f in fr]
        lp39 = torch.stack([torch.logsumexp(lp[:, c], -1) if len(c) > 1 else lp[:, c[0]] for c in cols], -1)
        expected = [P.IDX[P.split_phone(ph)[0]] for ph, *_ in phones]
        rows_all += segment_features(lp, ids, spans, expected, subs, cands, blank, lp39)
        utts += [utt] * len(ids); pos += list(range(len(ids)))
        if k % 200 == 0:
            print(f"{a.split} {k}/{len(rows)} {time.time() - t0:.0f}s", flush=True)
    np.savez(a.out, seg=np.asarray(rows_all, np.float32), utt=np.asarray(utts), pos=np.asarray(pos),
             names=np.asarray(SEG_NAMES))
    print(f"done {a.split}: {len(rows_all)} phones {time.time() - t0:.0f}s")


if __name__ == "__main__":
    main()
