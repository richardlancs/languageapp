"""Phone tables and the model-input feature vector for the P1-ML-2 classifier.

Everything here must stay in step with `crates/mdd/src/lib.rs` (the Rust side builds the
same vector from `PhoneFeatures`). No torch, no lightgbm: this module is imported by both
the extractor and the trainer, which run in separate processes.

Derived features are computed in float32 so that Python and Rust round identically.
"""
import re
from pathlib import Path

import numpy as np
import yaml

# `Phoneme::ALL` order in crates/domain/src/phoneme.rs (alphabetical by symbol).
ALL = ["AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH",
       "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH",
       "UH", "UW", "V", "W", "Y", "Z", "ZH"]
IDX = {p: i for i, p in enumerate(ALL)}
NONE_ID = 39  # categorical code for "no previous / next phone"
VOWELS = {"AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW"}

# ARPAbet -> espeak token of facebook/wav2vec2-lv-60-espeak-cv-ft (same as ml/bakeoff/gop_eval.py).
TOKEN = {"AA": "ɑː", "AE": "æ", "AO": "ɔː", "AW": "aʊ", "AY": "aɪ", "EH": "ɛ", "EY": "eɪ", "IH": "ɪ",
         "IY": "iː", "OW": "oʊ", "OY": "ɔɪ", "UH": "ʊ", "UW": "uː",
         "B": "b", "CH": "tʃ", "D": "d", "DH": "ð", "F": "f", "G": "ɡ", "HH": "h", "JH": "dʒ", "K": "k",
         "L": "l", "M": "m", "N": "n", "NG": "ŋ", "P": "p", "R": "ɹ", "S": "s", "SH": "ʃ", "T": "t",
         "TH": "θ", "V": "v", "W": "w", "Y": "j", "Z": "z", "ZH": "ʒ"}
# Phones whose mean_log_posteriors entry is a per-frame logsumexp of two tokens.
MERGED = {"AH": ("ə", "ʌ"), "ER": ("ɚ", "ɜː")}


def split_phone(ph):
    """'AH0' -> ('AH', 0); 'IH' -> ('IH', None); 'T' -> ('T', None)."""
    base, stress = re.match(r"([A-Z]+)(\d?)", ph.upper()).groups()
    return base, (int(stress) if stress else None)


def token(ph):
    """Expected espeak token for an ARPAbet phone with optional stress digit (gop_eval.py::token).
    AH0 -> ə, other AH (AH1, AH2, bare AH) -> ʌ; ER0 -> ɚ, other ER -> ɜː."""
    base, stress = split_phone(ph)
    if base == "AH":
        return "ə" if stress == 0 else "ʌ"
    if base == "ER":
        return "ɚ" if stress == 0 else "ɜː"
    return TOKEN[base]


# ---------------------------------------------------------------- L1 priors

def l1_substitutions(profiles_dir):
    """{l1: {expected: set(substitutes)}} from content/l1_profiles/*.yaml.
    Uses `substitutions` (target -> replacements) and `vowel_mergers` (both directions).
    Key "*" is the union over all profiles, used when the learner's L1 is unknown."""
    out = {}
    for f in sorted(Path(profiles_dir).glob("*.yaml")):
        if f.name.startswith("_"):
            continue
        y = yaml.safe_load(f.read_text())
        m = {}
        for s in y.get("substitutions") or []:
            for r in s.get("replacements") or []:
                if s["target"] in IDX and r in IDX and r != s["target"]:
                    m.setdefault(s["target"], set()).add(r)
        for v in y.get("vowel_mergers") or []:
            a, b = v["pair"]
            if a in IDX and b in IDX:
                m.setdefault(a, set()).add(b)
                m.setdefault(b, set()).add(a)
        out[y["l1"]] = m
    union = {}
    for m in out.values():
        for k, v in m.items():
            union.setdefault(k, set()).update(v)
    out["*"] = union
    return out


# ---------------------------------------------------------------- model input

FEATURE_NAMES = (
    ["expected", "prev", "next", "gop"]
    + [f"lp_{p}" for p in ALL]
    + ["duration_ms", "frames", "index_in_word", "word_len", "stress",
       "lp_expected", "best_other", "lp_best_other", "margin", "rank_expected",
       "l1_prior", "l1_sub_margin", "word_initial", "word_final"]
)
CATEGORICAL = ["expected", "prev", "next", "best_other"]
NO_SUB_MARGIN = np.float32(-50.0)  # l1_sub_margin when the L1 lists no substitute for the phone


def feature_matrix(expected, prev, nxt, gop, mlp, duration_ms, frames, index_in_word, word_len,
                   stress, subs):
    """Build the (n, len(FEATURE_NAMES)) float32 input matrix.

    expected/prev/nxt: int arrays (prev/nxt use NONE_ID for none); gop: (n,) float32;
    mlp: (n, 39) float32; stress: int array with -1 for none; subs: {expected: set(substitutes)}
    for one L1 (see l1_substitutions).

    Derived columns (all float32 arithmetic):
      lp_expected   = mlp[expected]
      best_other    = argmax over j != expected of mlp[j] (first index wins ties)
      lp_best_other = mlp[best_other]
      margin        = lp_expected - lp_best_other
      rank_expected = number of j with mlp[j] > lp_expected (0 = expected is the best phone)
      l1_prior      = 1 if best_other is a listed L1 substitute of expected, else 0
      l1_sub_margin = max over listed substitutes s of mlp[s] - lp_expected, or -50 if none listed
      word_initial  = index_in_word == 0;  word_final = index_in_word == word_len - 1
    """
    n = len(expected)
    mlp = np.asarray(mlp, dtype=np.float32)
    rows = np.arange(n)
    lp_exp = mlp[rows, expected]
    masked = mlp.copy()
    masked[rows, expected] = -np.inf
    best = masked.argmax(1)
    lp_best = mlp[rows, best]
    margin = (lp_exp - lp_best).astype(np.float32)
    rank = (mlp > lp_exp[:, None]).sum(1)
    l1_prior = np.zeros(n, np.float32)
    sub_margin = np.full(n, NO_SUB_MARGIN, np.float32)
    for i in range(n):
        s = subs.get(ALL[expected[i]])
        if s:
            l1_prior[i] = 1.0 if ALL[best[i]] in s else 0.0
            sub_margin[i] = max(mlp[i, IDX[p]] for p in s) - lp_exp[i]
    iw = np.asarray(index_in_word)
    wl = np.asarray(word_len)
    cols = [expected, prev, nxt, gop] + [mlp[:, j] for j in range(39)] + [
        duration_ms, frames, iw, wl, stress, lp_exp, best, lp_best, margin, rank, l1_prior,
        sub_margin, (iw == 0), (iw == wl - 1)]
    return np.stack([np.asarray(c).astype(np.float32) for c in cols], 1)


# ---------------------------------------------------------------- v2: segment + context

# Columns taken from ml/mdd/segment.py output (`l1_delta` is not used: it did not help).
SEG_USED = ["del_delta", "sub_delta", "sub_best", "seg_blank", "win_exp_peak"]
CTX_NAMES = ([f"{t}_{q}" for t in ("p1", "n1") for q in ("lpe", "mar", "subd", "deld")]
             + ["w_min_lpe", "w_mean_lpe", "w_min_mar", "w_max_subd", "u_mean_lpe", "u_mean_mar"])
FEATURE_NAMES_V2 = FEATURE_NAMES + SEG_USED + CTX_NAMES
CATEGORICAL_V2 = CATEGORICAL + ["sub_best"]
# PA-ML-3 free-decode columns (v3 only; Rust `clearspeak_mdd::FREE_FEATURE_NAMES`, `free_features`):
# word forced-vs-free LR per frame, free phone over the span == expected, its posterior,
# inserted phone right before/after.
FREE_NAMES = ["fd_word_lr", "fd_match", "fd_post", "fd_ins_adj"]


def context_features(x, seg, utt, index_in_word):
    """The 14 CTX_NAMES columns (float32) for rows in utterance order.

    x: the 57-column v1 matrix; seg: (n, 5) SEG_USED columns; utt: utterance id per row;
    index_in_word: a word starts where it is 0. Per phone q = (lpe, mar, subd, deld) =
    (lp_expected, margin, sub_delta, del_delta).
      p1_* / n1_*   q of the previous / next phone in the same utterance (0 if none)
      w_*           min / mean / max over the phones of the same word
      u_mean_*      mean over the utterance
    Means are sequential float64 sums divided by the count, then cast to float32.
    """
    n = len(x)
    q = np.stack([x[:, FEATURE_NAMES.index("lp_expected")], x[:, FEATURE_NAMES.index("margin")],
                  seg[:, SEG_USED.index("sub_delta")], seg[:, SEG_USED.index("del_delta")]], 1).astype(np.float32)
    out = np.zeros((n, len(CTX_NAMES)), np.float32)
    starts = [0] + [i for i in range(1, n) if utt[i] != utt[i - 1]] + [n]
    for a, b in zip(starts[:-1], starts[1:]):
        for i in range(a, b):
            if i > a:
                out[i, 0:4] = q[i - 1]
            if i + 1 < b:
                out[i, 4:8] = q[i + 1]
        ws = [i for i in range(a, b) if index_in_word[i] == 0 or i == a] + [b]
        for c, e in zip(ws[:-1], ws[1:]):
            out[c:e, 8] = q[c:e, 0].min()
            out[c:e, 9] = np.float32(_mean64(q[c:e, 0]))
            out[c:e, 10] = q[c:e, 1].min()
            out[c:e, 11] = q[c:e, 2].max()
        out[a:b, 12] = np.float32(_mean64(q[a:b, 0]))
        out[a:b, 13] = np.float32(_mean64(q[a:b, 1]))
    return out


def _mean64(v):
    s = 0.0
    for t in v:
        s += float(t)
    return s / len(v)
