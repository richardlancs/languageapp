"""Paired comparison of two accuracy-eval runs on the same manifest (A = baseline, B = candidate).

Inputs are the per-clip dumps `scoring accuracy-eval` writes with `ACCURACY_DUMP=<file>` (one
JSON line per scored clip: manifest fields + full `ScoringResult`) and the manifest(s) the run
used (for the phone labels). For every gate metric it reports A, B, B - A and a paired cluster
bootstrap 95% CI of B - A; a difference is flagged significant only when the CI excludes 0.

Metric definitions follow `crates/scoring/src/accuracy_eval.rs`:
  * Phone verdicts are the "shown" ones (after the UI filter: `unjudged` = no verdict); inserted
    phones are skipped; a clip whose phone count differs from its labels is left out of the phone
    metrics (`label_length_mismatch`), as in the scorecard.
  * so762 detection: non-native = label accented or wrong, flagged accented or wrong; wrong =
    label wrong, flagged wrong. Recall, precision, F1. `pool` adds the synthetic L1 substitutions
    when the manifest has them.
  * Native false flags: native sources (LibriSpeech, native TTS), share of labelled phones shown
    wrong / shown accented. Native clips < 80: share of native-source read clips with overall < 80
    (a no-score result counts, as in the scorecard).
  * Off-target caught: clips whose `expect` is not `matched`, share with an utterance check other
    than `matched`.
  * Median overall per accent band (`rung`: native, mild, moderate, strong), read clips.
  * No score: share of read clips whose utterance check is not `matched` (partial, off target,
    no speech, or a result the quality gate withheld): the learner sees a retry prompt, not a
    score. The scorecard counts these as overall 0 in "native clips < 80" and the band medians.
    `--scored-only` instead computes those score metrics on the clips scored (`matched`) on both
    sides, so a run that withholds more scores is not read as scoring lower.

Bootstrap: clusters are speakers (the manifest `speaker` field: `so762-<spk>`, `libri-<spk>`,
`voice-<name>` for synthetic clips, so a TTS voice is one cluster); each resample draws clusters
with replacement and recomputes every metric for A and B on the same draw. 2,000 resamples,
fixed seed. McNemar's exact test compares per-phone correctness on so762 phones scored on both
sides (non-native and wrong verdicts); it treats phones as independent, so read its p-value
next to the cluster CI, not instead of it.

Usage (Phase 0 venv; numpy + scipy):
    python ml/accuracy/compare.py --a A.dump.jsonl --b B.dump.jsonl \
        --manifest qa/accuracy/manifests [--names off,on] [--resamples 2000] [--seed 5762] \
        [--scored-only] [--md out.md] [--json out.json]
`--manifest` takes files or directories of *.jsonl, comma-separated.
"""
import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np
from scipy.stats import binomtest

BANDS = ("native", "mild", "moderate", "strong")

# Count columns kept per clip; ratio metrics are computed from summed counts.
COUNTS = [
    "nn_tp", "nn_fp", "nn_fn", "w_tp", "w_fp", "w_fn",
    "pnn_tp", "pnn_fp", "pnn_fn", "pw_tp", "pw_fp", "pw_fn",
    "nat_ph", "nat_w", "nat_a", "nat_clip", "nat_lt80", "neg", "caught", "read", "noscore",
]
# Columns of the score metrics that --scored-only restricts to clips scored on both sides.
SCORE_COLS = ("nat_clip", "nat_lt80")
IDX = {k: i for i, k in enumerate(COUNTS)}


def load_jsonl(spec):
    files = []
    for part in [p for p in spec.split(",") if p]:
        p = Path(part).expanduser()
        files.extend(sorted(p.glob("*.jsonl")) if p.is_dir() else [p])
    rows = []
    for f in files:
        rows.extend(json.loads(line) for line in f.read_text().splitlines() if line.strip())
    return rows


def status(result):
    return (result.get("utterance_check") or {}).get("status")


def shown(p):
    lv = p.get("level")
    if lv is None:  # pre-5A result: error type stands in for the level
        err = p.get("error")
        lv = "native" if err is None else ("accented" if err == "distortion" else "wrong")
    return None if lv == "unjudged" else lv


def clip_stats(row, label_row):
    """Count vector, overall, band, and per-phone so762 correctness for one clip of one run."""
    c = np.zeros(len(COUNTS), dtype=np.int64)
    res = row["result"]
    src, kind, rung = row.get("source"), row.get("kind"), row.get("rung")
    native_src = src == "libri" or kind == "native_tts"
    pool = src == "so762" or kind == "l1_substitution"
    phones = []
    labels = label_row.get("labels") if label_row else None
    n_target = sum(len(w["phones"]) for w in label_row["words"]) if label_row else -1
    preds = [shown(p) for w in res["words"] for p in w["phones"] if p.get("error") != "insertion"]
    if labels is not None and len(labels) == len(preds) == n_target:
        for lab, pr in zip(labels, preds):
            L = lab["level"]
            fl_nn, fl_w = pr in ("accented", "wrong"), pr == "wrong"
            pos_nn, pos_w = L != "native", L == "wrong"
            if pool:
                for pre, fl, pos in (("pnn", fl_nn, pos_nn), ("pw", fl_w, pos_w)):
                    c[IDX[pre + "_tp"]] += fl and pos
                    c[IDX[pre + "_fp"]] += fl and not pos
                    c[IDX[pre + "_fn"]] += (not fl) and pos
            if src == "so762":
                for pre, fl, pos in (("nn", fl_nn, pos_nn), ("w", fl_w, pos_w)):
                    c[IDX[pre + "_tp"]] += fl and pos
                    c[IDX[pre + "_fp"]] += fl and not pos
                    c[IDX[pre + "_fn"]] += (not fl) and pos
                phones.append((fl_nn == pos_nn, fl_w == pos_w))
            if native_src:
                c[IDX["nat_ph"]] += 1
                c[IDX["nat_w"]] += pr == "wrong"
                c[IDX["nat_a"]] += pr == "accented"
    ov = res["overall_0_100"]
    read = rung != "negative"
    if read:
        c[IDX["read"]] += 1
        c[IDX["noscore"]] += status(res) != "matched"
    if read and native_src:
        c[IDX["nat_clip"]] += 1
        c[IDX["nat_lt80"]] += ov < 80
    if row.get("expect", "matched") != "matched":
        c[IDX["neg"]] += 1
        c[IDX["caught"]] += status(res) is not None and status(res) != "matched"
    return c, (ov if read else None), (rung if read else None), phones


def ratio(num, den):
    with np.errstate(divide="ignore", invalid="ignore"):
        return np.where(den > 0, num / np.where(den > 0, den, 1), np.nan)


def metrics_from_counts(S):
    """S: (..., len(COUNTS)) summed counts -> dict of metric arrays."""
    g = lambda k: S[..., IDX[k]].astype(float)
    out = {}
    for pre, name in (("nn", "so762 non-native"), ("w", "so762 wrong"),
                      ("pnn", "pool non-native"), ("pw", "pool wrong")):
        tp, fp, fn = g(pre + "_tp"), g(pre + "_fp"), g(pre + "_fn")
        r, p = ratio(tp, tp + fn), ratio(tp, tp + fp)
        out[f"{name} recall"] = r
        out[f"{name} precision"] = p
        out[f"{name} F1"] = ratio(2 * p * r, p + r)
    out["native false flag, wrong"] = ratio(g("nat_w"), g("nat_ph"))
    out["native false flag, accented"] = ratio(g("nat_a"), g("nat_ph"))
    out["native clips < 80"] = ratio(g("nat_lt80"), g("nat_clip"))
    out["off-target caught"] = ratio(g("caught"), g("neg"))
    out["no score (retry outcome)"] = ratio(g("noscore"), g("read"))
    return out


def weighted_medians(values, weights):
    """Median of each row's multiset: `values` (n,) repeated `weights` (R, n) times; NaN if empty.
    Same as np.median on the expanded data (mean of the two middle values when even)."""
    order = np.argsort(values, kind="stable")
    v, w = values[order], weights[:, order]
    cum = np.cumsum(w, axis=1)
    tot = cum[:, -1] if w.shape[1] else np.zeros(w.shape[0])
    out = np.full(w.shape[0], np.nan)
    ok = tot > 0
    if not ok.any():
        return out
    lo_k = (tot[ok] - 1) // 2
    hi_k = tot[ok] // 2
    lo = (cum[ok] > lo_k[:, None]).argmax(axis=1)
    hi = (cum[ok] > hi_k[:, None]).argmax(axis=1)
    out[ok] = (v[lo] + v[hi]) / 2.0
    return out


def mcnemar(pairs):
    """Exact McNemar on (a_correct, b_correct) pairs: b = A right & B wrong, c = A wrong & B right."""
    b = sum(1 for a, bb in pairs if a and not bb)
    c = sum(1 for a, bb in pairs if bb and not a)
    p = 1.0 if b + c == 0 else binomtest(min(b, c), b + c, 0.5).pvalue
    return {"phones": len(pairs), "a_right_b_wrong": b, "a_wrong_b_right": c, "p_value": min(1.0, p)}


def compare(dump_a, dump_b, manifest_rows, resamples=2000, seed=5762, scored_only=False):
    labels = {r["id"]: r for r in manifest_rows}
    A = {r["id"]: r for r in dump_a}
    B = {r["id"]: r for r in dump_b}
    ids = sorted(set(A) & set(B))
    only = {"only_a": sorted(set(A) - set(B)), "only_b": sorted(set(B) - set(A))}
    clusters = sorted({A[i].get("speaker") or i for i in ids})
    cidx = {c: k for k, c in enumerate(clusters)}
    clip_cluster = np.array([cidx[A[i].get("speaker") or i] for i in ids], dtype=np.int64)
    nC = len(clusters)
    side = {}
    pairs_nn, pairs_w = [], []
    # Clips scored (utterance check `matched`) on both sides, for --scored-only.
    both = np.array([status(A[i]["result"]) == "matched" and status(B[i]["result"]) == "matched"
                     for i in ids], dtype=bool)
    for name, D in (("a", A), ("b", B)):
        counts, ov, band, ph = [], [], [], {}
        for i in ids:
            c, o, r, phones = clip_stats(D[i], labels.get(i))
            counts.append(c)
            ov.append(np.nan if o is None else float(o))
            band.append(r)
            ph[i] = phones
        counts = np.array(counts).reshape(len(ids), len(COUNTS))
        ov = np.array(ov)
        if scored_only:
            for k in SCORE_COLS:
                counts[~both, IDX[k]] = 0
            ov = np.where(both, ov, np.nan)
        side[name] = (counts, ov, np.array(band, dtype=object), ph)
    for i in ids:
        pa, pb = side["a"][3][i], side["b"][3][i]
        if pa and len(pa) == len(pb):
            pairs_nn += [(x[0], y[0]) for x, y in zip(pa, pb)]
            pairs_w += [(x[1], y[1]) for x, y in zip(pa, pb)]

    rng = np.random.default_rng(seed)
    draws = rng.integers(0, nC, size=(resamples, nC))
    W = np.zeros((resamples, nC), dtype=np.int64)
    for r in range(resamples):
        W[r] = np.bincount(draws[r], minlength=nC)
    W_clip = W[:, clip_cluster]  # (R, n_clips) clip multiplicity per resample

    point, boot = {}, {}
    for name in ("a", "b"):
        counts, ov, band, _ = side[name]
        per_cluster = np.zeros((nC, len(COUNTS)), dtype=np.int64)
        np.add.at(per_cluster, clip_cluster, counts)
        point[name] = {k: float(v) for k, v in metrics_from_counts(per_cluster.sum(0)).items()}
        boot[name] = metrics_from_counts(W @ per_cluster)
        for b_ in BANDS:
            m = np.array([x == b_ for x in band]) & ~np.isnan(ov)
            key = f"median overall, {b_}"
            point[name][key] = float(np.median(ov[m])) if m.any() else float("nan")
            boot[name][key] = weighted_medians(ov[m], W_clip[:, m])

    has_synth_subs = any(A[i].get("kind") == "l1_substitution" for i in ids)
    rows = []
    for key in point["a"]:
        a, b = point["a"][key], point["b"][key]
        if math.isnan(a) and math.isnan(b):
            continue
        if key.startswith("pool ") and not has_synth_subs:
            continue  # the pool is so762 alone: same numbers as the so762 rows
        d = boot["b"][key] - boot["a"][key]
        d = d[~np.isnan(d)]
        lo, hi = (float(np.percentile(d, 2.5)), float(np.percentile(d, 97.5))) if d.size else (math.nan, math.nan)
        rows.append({
            "metric": key, "a": a, "b": b, "diff": b - a, "ci95": [lo, hi],
            "significant": bool(d.size and (lo > 0 or hi < 0)),
            "resamples_used": int(d.size),
        })
    n = lambda k, s: int(side[s][0][:, IDX[k]].sum())
    meta = {
        "clips": len(ids), "clusters": nC, "resamples": resamples, "seed": seed, **only,
        "scored_only": bool(scored_only), "scored_on_both_sides": int(both.sum()),
        "labelled_so762_phones": {"a": n("nn_tp", "a") + n("nn_fp", "a") + n("nn_fn", "a")},
        "native_phones": {"a": n("nat_ph", "a"), "b": n("nat_ph", "b")},
        "native_clips": n("nat_clip", "a"), "negatives": n("neg", "a"),
    }
    return {"meta": meta, "metrics": rows,
            "mcnemar": {"so762 non-native": mcnemar(pairs_nn), "so762 wrong": mcnemar(pairs_w)}}


def fmt(x):
    if isinstance(x, float) and math.isnan(x):
        return "n/a"
    if isinstance(x, float):
        return f"{x:.3f}" if abs(x) < 1 else f"{x:g}"
    return str(x)


def fmt_diff(x):
    if math.isnan(x):
        return "n/a"
    if x == 0 or abs(x) >= 0.0005:
        return f"{x:+.3f}"
    return f"{x:+.1e}"  # tiny but not zero: do not print as "-0.000"


def to_markdown(out, names=("A", "B")):
    a, b = names
    m = out["meta"]
    scope = (f" Score metrics (native clips < 80, medians) on the {m['scored_on_both_sides']} clips "
             f"scored on both sides (--scored-only)." if m.get("scored_only") else
             " Score metrics count a no-score result as 0, as the scorecard does.")
    lines = [
        f"**{a} vs {b}**: {m['clips']} paired clips, {m['clusters']} speaker clusters, "
        f"{m['resamples']} cluster-bootstrap resamples (seed {m['seed']}). "
        f"* = 95% CI of {b} − {a} excludes 0.{scope}",
        "",
        f"| metric | {a} | {b} | {b} − {a} | 95% CI | |",
        "|---|---|---|---|---|---|",
    ]
    for r in out["metrics"]:
        lo, hi = r["ci95"]
        ci = "n/a" if math.isnan(lo) else f"[{fmt_diff(lo)}, {fmt_diff(hi)}]"
        lines.append(f"| {r['metric']} | {fmt(r['a'])} | {fmt(r['b'])} | {fmt_diff(r['diff'])} | {ci} | "
                     f"{'*' if r['significant'] else ''} |")
    lines.append("")
    for k, v in out["mcnemar"].items():
        lines.append(f"McNemar (exact), {k} verdict correctness on {v['phones']} so762 phones: "
                     f"{a} right/{b} wrong {v['a_right_b_wrong']}, {a} wrong/{b} right {v['a_wrong_b_right']}, "
                     f"p = {v['p_value']:.3g}")
    if m["only_a"] or m["only_b"]:
        lines.append(f"\nUnpaired clips left out: {len(m['only_a'])} only in {a}, {len(m['only_b'])} only in {b}.")
    return "\n".join(lines)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--a", required=True, help="baseline ACCURACY_DUMP jsonl")
    ap.add_argument("--b", required=True, help="candidate ACCURACY_DUMP jsonl")
    ap.add_argument("--manifest", required=True, help="manifest file(s) or dir(s), comma-separated")
    ap.add_argument("--names", default="A,B")
    ap.add_argument("--resamples", type=int, default=2000)
    ap.add_argument("--seed", type=int, default=5762)
    ap.add_argument("--scored-only", action="store_true",
                    help="score metrics on clips scored on both sides only (see the module docs)")
    ap.add_argument("--md")
    ap.add_argument("--json")
    a = ap.parse_args(argv)
    out = compare(load_jsonl(a.a), load_jsonl(a.b), load_jsonl(a.manifest), a.resamples, a.seed,
                  scored_only=a.scored_only)
    names = tuple(a.names.split(",", 1))
    md = to_markdown(out, names)
    out["names"] = list(names)
    if a.md:
        Path(a.md).write_text(md + "\n")
    if a.json:
        Path(a.json).write_text(json.dumps(out, indent=1, allow_nan=True) + "\n")
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
