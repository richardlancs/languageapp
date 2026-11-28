#!/usr/bin/env python3
"""Listener panel analysis for P3-ML-2 (protocol.md sections 5 to 8). Standard library only.

Inputs
  clips.csv      clip_id, speaker, l1, kind (read|free|control), half (cal|held), reference, model_raw
                 (model_raw = the model's linear output, `raw` from the so762_features example or the
                 freespeech pipeline; one row per clip)
  responses      the CSVs exported by rating-sheet.html (any number)

Usage
  python3 analyze.py report --clips clips.csv responses/*.csv [--out summary.json]
  python3 analyze.py fit --clips clips.csv --model ../../ml/intelligibility/model/intel-v0.1.0-so762.json \
          --version intel-v1.0.0-panel --model-out panel.json responses/*.csv
  python3 analyze.py --selftest
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import random
import re
import sys
from collections import defaultdict

CONTRACTIONS = {
    "don't": "do not", "doesn't": "does not", "didn't": "did not", "can't": "can not", "cannot": "can not",
    "won't": "will not", "isn't": "is not", "aren't": "are not", "wasn't": "was not", "weren't": "were not",
    "i'm": "i am", "it's": "it is", "that's": "that is", "there's": "there is", "i've": "i have",
    "you're": "you are", "we're": "we are", "they're": "they are", "i'll": "i will", "i'd": "i would",
    "let's": "let us", "he's": "he is", "she's": "she is", "what's": "what is",
}
NUMBERS = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
           "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty"]
FILLERS = {"um", "uh", "erm", "er", "hmm", "mm"}
UNKNOWN = "[x]"


def normalize(text: str) -> list[str]:
    """Lowercase, contractions, digits 0-20, punctuation, filled pauses (protocol 5.1, reduced)."""
    t = text.lower().replace("’", "'")
    t = t.replace(UNKNOWN, " xunk ")
    out: list[str] = []
    for w in re.findall(r"[a-z0-9']+", t):
        w = CONTRACTIONS.get(w, w)
        for p in w.split():
            p = p.strip("'")
            if p.isdigit() and int(p) <= 20:
                p = NUMBERS[int(p)]
            if p and p not in FILLERS:
                out.append(p)
    return out


def _edit(a: str, b: str) -> int:
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]


def word_match(ref: str, hyp: str) -> bool:
    """Equal, or a misspelling (edit distance 1) of a word of 5+ letters (protocol 5.2)."""
    if hyp == "xunk":
        return False
    if ref == hyp:
        return True
    a, b = sorted((ref, hyp), key=len)
    if b in (a + "s", a + "d"):  # a dropped or added inflection is an error, not a misspelling
        return False
    return len(ref) >= 5 and _edit(ref, hyp) <= 1


def word_intelligibility(reference: str, transcription: str) -> float | None:
    """Matched reference words / reference words, 0-100, by word-level Levenshtein alignment."""
    ref = [w for w in normalize(reference) if w != "?"]
    hyp = normalize(transcription)
    if not ref:
        return None
    n, m = len(ref), len(hyp)
    # dp[i][j] = (cost, -matches) for ref[:i] vs hyp[:j]
    dp = [[(0, 0)] * (m + 1) for _ in range(n + 1)]
    for i in range(1, n + 1):
        dp[i][0] = (i, 0)
    for j in range(1, m + 1):
        dp[0][j] = (j, 0)
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            ok = word_match(ref[i - 1], hyp[j - 1])
            c, mm = dp[i - 1][j - 1]
            diag = (c + (0 if ok else 1), mm - (1 if ok else 0))
            dp[i][j] = min(diag, (dp[i - 1][j][0] + 1, dp[i - 1][j][1]), (dp[i][j - 1][0] + 1, dp[i][j - 1][1]))
    return 100.0 * -dp[n][m][1] / n


def krippendorff_alpha_interval(units: dict[str, list[float]]) -> float | None:
    """Krippendorff's alpha, interval metric. `units` maps a unit to the values its coders gave."""
    pairable = {u: v for u, v in units.items() if len(v) >= 2}
    n = sum(len(v) for v in pairable.values())
    if n < 2:
        return None
    d_o = 0.0
    for v in pairable.values():
        mu = len(v)
        d_o += sum((a - b) ** 2 for i, a in enumerate(v) for j, b in enumerate(v) if i != j) / (mu - 1)
    d_o /= n
    allv = [x for v in pairable.values() for x in v]
    mean = sum(allv) / n
    d_e = sum((x - mean) ** 2 for x in allv) * 2 * n / (n * (n - 1))
    return None if d_e == 0 else 1.0 - d_o / d_e


def pearson(x: list[float], y: list[float]) -> float:
    mx, my = sum(x) / len(x), sum(y) / len(y)
    sxy = sum((a - mx) * (b - my) for a, b in zip(x, y))
    sxx = sum((a - mx) ** 2 for a in x)
    syy = sum((b - my) ** 2 for b in y)
    return sxy / math.sqrt(sxx * syy) if sxx > 0 and syy > 0 else float("nan")


def _ranks(v: list[float]) -> list[float]:
    order = sorted(range(len(v)), key=lambda i: v[i])
    r = [0.0] * len(v)
    i = 0
    while i < len(v):
        j = i
        while j + 1 < len(v) and v[order[j + 1]] == v[order[i]]:
            j += 1
        for k in range(i, j + 1):
            r[order[k]] = (i + j) / 2.0
        i = j + 1
    return r


def spearman(x: list[float], y: list[float]) -> float:
    return pearson(_ranks(x), _ranks(y))


def bootstrap_ci(rows: list[dict], key_x: str, key_y: str, n_boot: int = 2000, seed: int = 7) -> tuple[float, float]:
    """95% percentile CI of Pearson r, resampling speakers."""
    by_spk: dict[str, list[dict]] = defaultdict(list)
    for r in rows:
        by_spk[r["speaker"]].append(r)
    spk = list(by_spk)
    rng = random.Random(seed)
    rs = []
    for _ in range(n_boot):
        sample = [r for s in (rng.choice(spk) for _ in spk) for r in by_spk[s]]
        v = pearson([r[key_x] for r in sample], [r[key_y] for r in sample])
        if not math.isnan(v):
            rs.append(v)
    rs.sort()
    return rs[int(0.025 * len(rs))], rs[int(0.975 * len(rs)) - 1]


def isotonic(x: list[float], y: list[float]) -> list[tuple[float, float]]:
    """Pool-adjacent-violators fit; returns increasing knots (x, y) for linear interpolation."""
    pts = sorted(zip(x, y))
    blocks: list[list[float]] = []  # [sum_y, count, x_min, x_max]
    for xi, yi in pts:
        blocks.append([yi, 1.0, xi, xi])
        while len(blocks) > 1 and blocks[-2][0] / blocks[-2][1] >= blocks[-1][0] / blocks[-1][1]:
            s, c, _, xmax = blocks.pop()
            blocks[-1][0] += s
            blocks[-1][1] += c
            blocks[-1][3] = xmax
    knots: list[tuple[float, float]] = []
    for s, c, xmin, xmax in blocks:
        knots.append((xmin, s / c))
        if xmax > xmin:
            knots.append((xmax, s / c))
    return knots


def interp(knots: list[tuple[float, float]], v: float) -> float:
    if v <= knots[0][0]:
        return knots[0][1]
    for (x0, y0), (x1, y1) in zip(knots, knots[1:]):
        if v <= x1:
            return y0 if x1 == x0 else y0 + (v - x0) / (x1 - x0) * (y1 - y0)
    return knots[-1][1]


def load_clips(path: str) -> dict[str, dict]:
    with open(path, newline="", encoding="utf-8") as f:
        return {r["clip_id"]: r for r in csv.DictReader(f)}


def load_responses(paths: list[str]) -> list[dict]:
    out = []
    for p in paths:
        with open(p, newline="", encoding="utf-8") as f:
            out.extend(csv.DictReader(f))
    return out


def clip_scores(clips: dict[str, dict], responses: list[dict], min_valid: int = 4) -> tuple[list[dict], dict]:
    """Per-clip WI, ease and panel score; plus alpha for WI and ease (protocol 6)."""
    wi_units: dict[str, list[float]] = defaultdict(list)
    ease_units: dict[str, list[float]] = defaultdict(list)
    seen: set[tuple[str, str]] = set()
    for r in responses:
        cid = r["clip_id"]
        if cid not in clips or r.get("flag_audio") == "1":
            continue
        if (r["listener"], cid) in seen:  # intra-rater repeat: keep the first response only
            continue
        seen.add((r["listener"], cid))
        if r.get("ease"):
            ease_units[cid].append((float(r["ease"]) - 1.0) / 8.0 * 100.0)
        if r.get("flag_known") != "1":
            wi = word_intelligibility(clips[cid]["reference"], r.get("transcription", ""))
            if wi is not None:
                wi_units[cid].append(wi)
    rows = []
    for cid, c in clips.items():
        wi, ease = wi_units.get(cid, []), ease_units.get(cid, [])
        if len(ease) < min_valid or len(wi) < min_valid:
            continue
        mwi, mease = sum(wi) / len(wi), sum(ease) / len(ease)
        rows.append({
            "clip_id": cid, "speaker": c["speaker"], "l1": c["l1"], "kind": c["kind"], "half": c.get("half", ""),
            "model_raw": float(c["model_raw"]) if c.get("model_raw") not in (None, "") else None,
            "wi": mwi, "ease": mease, "panel": 0.5 * mwi + 0.5 * mease, "n": min(len(wi), len(ease)),
        })
    agree = {
        "alpha_wi": krippendorff_alpha_interval({k: v for k, v in wi_units.items() if k in clips}),
        "alpha_ease": krippendorff_alpha_interval({k: v for k, v in ease_units.items() if k in clips}),
    }
    return rows, agree


def report(rows: list[dict], agree: dict, knots: list[tuple[float, float]] | None = None) -> dict:
    learners = [r for r in rows if r["kind"] != "control" and r["model_raw"] is not None]
    held = [r for r in learners if r["half"] == "held"] or learners
    for r in held:
        r["model"] = interp(knots, r["model_raw"]) if knots else r["model_raw"]
    out: dict = {"clips": len(rows), **agree, "held_out_clips": len(held)}
    if len(held) >= 3:
        x = [r["model"] for r in held]
        for target in ("panel", "wi", "ease"):
            y = [r[target] for r in held]
            out[f"pearson_{target}"] = pearson(x, y)
            out[f"spearman_{target}"] = spearman(x, y)
        out["pearson_panel_ci95"] = bootstrap_ci(held, "model", "panel")
        out["mae_panel"] = sum(abs(r["model"] - r["panel"]) for r in held) / len(held)
        out["pass"] = (out["pearson_panel"] >= 0.7 and (agree["alpha_wi"] or 0) >= 0.67
                       and (agree["alpha_ease"] or 0) >= 0.67)
        per_l1: dict[str, float] = {}
        for l1 in sorted({r["l1"] for r in held}):
            sub = [r for r in held if r["l1"] == l1]
            if len(sub) >= 5:
                per_l1[l1] = pearson([r["model"] for r in sub], [r["panel"] for r in sub])
        out["pearson_panel_by_l1"] = per_l1
    return out


def selftest() -> None:
    assert normalize("I don't know, um, 3 cats!") == ["i", "do", "not", "know", "three", "cats"]
    assert word_intelligibility("we call it bear", "we call it bear") == 100.0
    assert word_intelligibility("we call it bear", "we [x] it beer") == 50.0
    assert word_intelligibility("the elephant is big", "the elephent is big") == 100.0
    assert word_intelligibility("he walked home", "he walk home") == 100.0 * 2 / 3
    assert word_intelligibility("she walks home", "she walk home") == 100.0 * 2 / 3
    # Perfect agreement -> alpha 1; independent noise -> alpha near 0.
    assert abs(krippendorff_alpha_interval({"a": [1, 1], "b": [5, 5], "c": [9, 9]}) - 1.0) < 1e-9
    rng = random.Random(1)
    noise = {str(i): [rng.random() for _ in range(5)] for i in range(200)}
    assert abs(krippendorff_alpha_interval(noise)) < 0.1
    knots = isotonic([1, 2, 3, 4, 5], [10, 30, 20, 40, 50])
    assert [round(interp(knots, v), 6) for v in (1, 2, 3, 5, 9)] == [10, 25, 25, 50, 50]
    # Synthetic panel: true intelligibility drives model output and listener responses.
    clips, responses = {}, []
    ref = "the quick brown fox jumps over the lazy dog today"
    for i in range(120):
        true = rng.uniform(20, 100)
        spk = f"s{i // 4}"
        clips[f"c{i}"] = {"clip_id": f"c{i}", "speaker": spk, "l1": ["zh", "ja", "ko"][i % 3], "kind": "read",
                          "half": "held" if (i // 4) % 2 else "cal", "reference": ref,
                          "model_raw": str(true + rng.gauss(0, 8))}
        for lst in range(6):
            words = [w if rng.random() < (true + rng.gauss(0, 5)) / 100 else "[x]" for w in ref.split()]
            ease = min(9, max(1, round(1 + 8 * (true + rng.gauss(0, 10)) / 100)))
            responses.append({"listener": f"L{lst}", "clip_id": f"c{i}", "transcription": " ".join(words),
                              "ease": str(ease), "flag_audio": "0", "flag_known": "0"})
    rows, agree = clip_scores(clips, responses)
    cal = [r for r in rows if r["half"] == "cal"]
    knots = isotonic([r["model_raw"] for r in cal], [r["panel"] for r in cal])
    rep = report(rows, agree, knots)
    assert rep["alpha_ease"] > 0.67 and rep["alpha_wi"] > 0.67, rep
    assert rep["pearson_panel"] > 0.7 and rep["pass"], rep
    print("selftest ok:", json.dumps({k: rep[k] for k in ("alpha_wi", "alpha_ease", "pearson_panel")}))


def main() -> None:
    if "--selftest" in sys.argv:
        selftest()
        return
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["report", "fit"])
    ap.add_argument("--clips", required=True)
    ap.add_argument("--model", help="current model JSON (fit)")
    ap.add_argument("--model-out", help="recalibrated model JSON (fit)")
    ap.add_argument("--version", default="intel-v1.0.0-panel")
    ap.add_argument("--out")
    ap.add_argument("responses", nargs="+")
    a = ap.parse_args()
    rows, agree = clip_scores(load_clips(a.clips), load_responses(a.responses))
    knots = None
    if a.cmd == "fit":
        cal = [r for r in rows if r["half"] == "cal" and r["kind"] != "control" and r["model_raw"] is not None]
        knots = isotonic([r["model_raw"] for r in cal], [r["panel"] for r in cal])
    rep = report(rows, agree, knots)
    if a.cmd == "fit" and a.model and a.model_out:
        model = json.load(open(a.model, encoding="utf-8"))
        held = [r for r in rows if r["half"] == "held" and "model" in r]
        resid = [r["panel"] - r["model"] for r in held]
        model.update({
            "version": a.version, "calibration": "listener_panel" if rep.get("pass") else model["calibration"],
            "calibration_knots": [[x, y] for x, y in knots],
            "residual_sd": math.sqrt(sum(e * e for e in resid) / max(1, len(resid) - 1)),
        })
        json.dump(model, open(a.model_out, "w", encoding="utf-8"), indent=1)
        rep["model_out"] = a.model_out
    text = json.dumps(rep, indent=2)
    if a.out:
        open(a.out, "w", encoding="utf-8").write(text)
    print(text)


if __name__ == "__main__":
    main()
