"""Metrics and input-matrix helpers shared by train.py and hidden_head.py (no lightgbm, no torch)."""
import numpy as np

import phones as P


def build_x(d, subs):
    return P.feature_matrix(d["expected"], d["prev"], d["next"], d["gop"], d["mlp"], d["duration_ms"],
                            d["frames"], d["index_in_word"], d["word_len"], d["stress"], subs)


def prf(y, flag):
    tp = int((y & flag).sum()); fp = int((~y & flag).sum()); fn = int((y & ~flag).sum())
    tn = int((~y & ~flag).sum())
    p = tp / max(tp + fp, 1); r = tp / max(tp + fn, 1)
    return {"precision": p, "recall": r, "f1": 2 * p * r / max(p + r, 1e-12),
            "false_error_rate": fp / max(fp + tn, 1), "tp": tp, "fp": fp, "fn": fn, "tn": tn}


def best_threshold(y, p):
    """Threshold maximising F1 (flag when p >= t)."""
    order = np.argsort(-p)
    ys = y[order]; ps = p[order]
    tp = np.cumsum(ys); fp = np.cumsum(~ys)
    f1 = 2 * tp / (tp + fp + ys.sum())
    # only cut between distinct scores
    ok = np.r_[ps[1:] != ps[:-1], True]
    i = int(np.argmax(np.where(ok, f1, -1)))
    nxt = ps[i + 1] if i + 1 < len(ps) else 0.0
    return float((ps[i] + nxt) / 2), float(f1[i])
