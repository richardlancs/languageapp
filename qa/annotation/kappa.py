#!/usr/bin/env python3
"""Inter-annotator agreement for Clearspeak phone-level labels (stdlib only).

Input: one label file per annotator, in the TSV format defined in
qa/annotation/tooling.md ("Label file format"):

    utt_id  position  expected  label  realized

* position: canonical phone index ("0", "1", ...) or an insertion slot
  "i<k>" (an inserted phone before canonical position k; "i<N>" = after the
  last phone). At most one insertion row per slot.
* expected: one of the 39 ARPAbet phones, or "-" for insertion rows.
* label: C (correct), S (substitution), D (deletion), I (insertion),
  X (distortion), U (unjudgeable or misread word: excluded from agreement
  for all annotators, and counted).
* realized: the phone heard for S and I rows, else "-".

Lines starting with "#" and a header line starting with "utt_id" are ignored.

Pairing: rows are matched on (utt_id, position). Every canonical position
must be present in both files (otherwise the files cover different material
and the script stops). An insertion slot present in only one file counts as
"no insertion" (C) for the other annotator.

Modes (--mode):
  binary  correct vs error (C vs S/D/I/X). The headline MDD agreement.
  type    C / S / D / I / X.
  detail  like type, but S and I carry the realized phone (S:L, I:AH).

Usage:
  python3 qa/annotation/kappa.py A.tsv B.tsv [--mode binary|type|detail]
  python3 qa/annotation/kappa.py A.tsv B.tsv C.tsv --fleiss [--mode ...]
"""

from __future__ import annotations

import argparse
import sys
from collections import Counter

PHONES = frozenset(
    "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG "
    "OW OY P R S SH T TH UH UW V W Y Z ZH".split()
)
LABELS = frozenset("CSDIXU")
MODES = ("binary", "type", "detail")


class LabelFileError(ValueError):
    pass


def parse_label_lines(lines, source="<input>"):
    """Parse label TSV lines into {(utt_id, position): (label, realized)}."""
    rows = {}
    for lineno, raw in enumerate(lines, 1):
        line = raw.rstrip("\n").rstrip("\r")
        if not line.strip() or line.startswith("#") or line.startswith("utt_id"):
            continue
        parts = line.split("\t")
        if len(parts) != 5:
            raise LabelFileError(f"{source}:{lineno}: expected 5 tab-separated fields, got {len(parts)}")
        utt, pos, expected, label, realized = (p.strip() for p in parts)
        where = f"{source}:{lineno}"
        if label not in LABELS:
            raise LabelFileError(f"{where}: unknown label {label!r}")
        is_ins_slot = pos.startswith("i")
        idx = pos[1:] if is_ins_slot else pos
        if not idx.isdigit():
            raise LabelFileError(f"{where}: bad position {pos!r}")
        if is_ins_slot:
            if label != "I" or expected != "-":
                raise LabelFileError(f"{where}: insertion slot rows need expected '-' and label I")
        else:
            if label == "I":
                raise LabelFileError(f"{where}: label I is only valid on an insertion slot (i<k>)")
            if expected not in PHONES:
                raise LabelFileError(f"{where}: expected phone {expected!r} not in the 39-phone set")
        if label in ("S", "I"):
            if realized not in PHONES:
                raise LabelFileError(f"{where}: {label} needs a realized phone from the 39-phone set")
            if label == "S" and realized == expected:
                raise LabelFileError(f"{where}: substitution with realized == expected; use C or X")
        elif realized != "-":
            raise LabelFileError(f"{where}: realized must be '-' for label {label}")
        key = (utt, pos)
        if key in rows:
            raise LabelFileError(f"{where}: duplicate row for {key}")
        rows[key] = (label, realized)
    return rows


def read_label_file(path):
    with open(path, encoding="utf-8") as fh:
        return parse_label_lines(fh, source=path)


def category(label, realized, mode):
    if mode == "binary":
        return "correct" if label == "C" else "error"
    if mode == "type":
        return label
    if mode == "detail":
        return f"{label}:{realized}" if label in ("S", "I") else label
    raise ValueError(f"unknown mode {mode!r}")


def align(annotations, mode, excluded=None):
    """Turn N annotators' row dicts into a list of per-item category tuples.

    Items any annotator marked U are dropped; if `excluded` is a list, the
    dropped keys are appended to it.
    """
    canonical = [{k for k in a if not k[1].startswith("i")} for a in annotations]
    for i, keys in enumerate(canonical[1:], 1):
        if keys != canonical[0]:
            missing = sorted(canonical[0] ^ keys)[:5]
            raise LabelFileError(
                f"annotator 1 and annotator {i + 1} cover different canonical phones, e.g. {missing}"
            )
    all_keys = sorted(set().union(*(a.keys() for a in annotations)))
    items = []
    for key in all_keys:
        if any(a.get(key, ("C", "-"))[0] == "U" for a in annotations):
            if excluded is not None:
                excluded.append(key)
            continue
        items.append(tuple(category(*a.get(key, ("C", "-")), mode) for a in annotations))
    return items


def cohen_kappa(pairs):
    """Cohen's kappa for a list of (cat_a, cat_b) pairs.

    Returns (kappa, observed_agreement, expected_agreement). kappa is None
    when expected agreement is 1 (both annotators used a single identical
    category throughout), where kappa is undefined.
    """
    n = len(pairs)
    if n == 0:
        raise ValueError("no items to compare")
    agree = sum(1 for a, b in pairs if a == b)
    p_o = agree / n
    ca = Counter(a for a, _ in pairs)
    cb = Counter(b for _, b in pairs)
    p_e = sum(ca[c] * cb[c] for c in set(ca) | set(cb)) / (n * n)
    if p_e == 1.0:
        return None, p_o, p_e
    return (p_o - p_e) / (1 - p_e), p_o, p_e


def fleiss_kappa(counts):
    """Fleiss' kappa from a subjects x categories count matrix.

    Every row must sum to the same number of raters (>= 2).
    """
    if not counts:
        raise ValueError("no subjects")
    n_raters = sum(counts[0])
    if n_raters < 2 or any(sum(r) != n_raters for r in counts):
        raise ValueError("every subject needs the same number (>= 2) of ratings")
    n_subj = len(counts)
    n_cat = len(counts[0])
    p_j = [sum(r[j] for r in counts) / (n_subj * n_raters) for j in range(n_cat)]
    p_i = [(sum(x * x for x in r) - n_raters) / (n_raters * (n_raters - 1)) for r in counts]
    p_bar = sum(p_i) / n_subj
    p_e = sum(p * p for p in p_j)
    if p_e == 1.0:
        return None
    return (p_bar - p_e) / (1 - p_e)


def items_to_counts(items):
    cats = sorted({c for item in items for c in item})
    index = {c: i for i, c in enumerate(cats)}
    counts = []
    for item in items:
        row = [0] * len(cats)
        for c in item:
            row[index[c]] += 1
        counts.append(row)
    return counts, cats


def confusion(pairs):
    cats = sorted({c for p in pairs for c in p})
    table = Counter(pairs)
    width = max(8, *(len(c) + 1 for c in cats))
    out = ["A \\ B".ljust(width) + "".join(c.rjust(width) for c in cats)]
    for a in cats:
        out.append(a.ljust(width) + "".join(str(table[(a, b)]).rjust(width) for b in cats))
    return "\n".join(out)


def interpret(k):
    # Landis & Koch (1977) bands, for orientation only.
    if k is None:
        return "undefined"
    for bound, name in ((0.0, "poor"), (0.2, "slight"), (0.4, "fair"), (0.6, "moderate"), (0.8, "substantial")):
        if k <= bound:
            return name
    return "almost perfect"


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="+", help="label TSV files, one per annotator")
    ap.add_argument("--mode", choices=MODES, default="binary")
    ap.add_argument("--fleiss", action="store_true", help="Fleiss' kappa over 2+ annotators")
    ap.add_argument("--confusion", action="store_true", help="print the confusion table (2 annotators)")
    args = ap.parse_args(argv)

    try:
        annotations = [read_label_file(p) for p in args.files]
        excluded = []
        items = align(annotations, args.mode, excluded)
    except (OSError, LabelFileError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    print(f"mode={args.mode} items={len(items)} excluded_U={len(excluded)} annotators={len(args.files)}")
    if not items:
        print("error: no comparable items", file=sys.stderr)
        return 2
    if args.fleiss:
        if len(args.files) < 2:
            print("error: --fleiss needs at least 2 files", file=sys.stderr)
            return 2
        counts, cats = items_to_counts(items)
        k = fleiss_kappa(counts)
        print(f"categories={','.join(cats)}")
        print(f"fleiss_kappa={'undefined' if k is None else f'{k:.4f}'} ({interpret(k)})")
        return 0
    if len(args.files) != 2:
        print("error: Cohen's kappa needs exactly 2 files (use --fleiss for more)", file=sys.stderr)
        return 2
    pairs = [(a, b) for a, b in items]
    k, p_o, p_e = cohen_kappa(pairs)
    print(f"observed_agreement={p_o:.4f} expected_agreement={p_e:.4f}")
    print(f"cohen_kappa={'undefined' if k is None else f'{k:.4f}'} ({interpret(k)})")
    if args.confusion:
        print(confusion(pairs))
    return 0


if __name__ == "__main__":
    sys.exit(main())
