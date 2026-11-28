"""Run the Phase 1 feature tooling (ml/mdd/extract.py, ml/mdd/segment.py) with a fine-tuned model.

ml/mdd hard-codes model A and always walks the whole split. This wrapper changes only those two
things: the model path, and (for out-of-fold features) the set of speakers. The feature code
itself is the unchanged Phase 1 code.

  extract / segment   one model, one split, optional speaker filter
  merge               concatenate per-half npz files into one (feature and segment files alike)

Usage (from the repo root; outputs under ml/finetune/out):
  $PY ml/finetune/features.py extract --model ml/finetune/out/ft_A/best --split train \
      --speakers ml/finetune/out/ft_A/split.json:oof_speakers --out ml/finetune/out/gbdt/feat_train_B.npz
  $PY ml/finetune/features.py segment ...same flags...
  $PY ml/finetune/features.py merge --out feat_train.npz feat_train_A.npz feat_train_B.npz
"""
import argparse
import json
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
MDD = HERE.parent / "mdd"
sys.path.insert(0, str(MDD))


def speakers_from(spec):
    path, key = spec.rsplit(":", 1)
    return set(json.loads(Path(path).read_text())[key])


def run(kind, model, split, speakers, out, extra):
    import extract  # noqa: E402  (ml/mdd)
    import segment  # noqa: E402

    model = str(Path(model).resolve())
    extract.MODEL = model
    segment.MODEL = model
    orig = extract.load_split

    def filtered(sp):
        rows = orig(sp)
        return [r for r in rows if r[1] in speakers] if speakers else rows

    extract.load_split = filtered
    segment.load_split = filtered
    mod = extract if kind == "extract" else segment
    sys.argv = [f"{kind}.py", "--split", split, "--out", str(Path(out).resolve())] + extra
    mod.main()


def merge(out, parts):
    ds = [dict(np.load(p, allow_pickle=False)) for p in parts]
    keys = ds[0].keys()
    res = {}
    for k in keys:
        if k == "names":  # segment column names, identical in every part
            res[k] = ds[0][k]
        else:
            res[k] = np.concatenate([d[k] for d in ds])
    np.savez(out, **res)
    print(f"merged {len(parts)} files -> {out}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("kind", choices=["extract", "segment", "merge"])
    ap.add_argument("--model")
    ap.add_argument("--split", default="train")
    ap.add_argument("--speakers", help="FILE.json:KEY with a list of speaker ids")
    ap.add_argument("--out", required=True)
    ap.add_argument("parts", nargs="*")
    a, extra = ap.parse_known_args()
    if a.kind == "merge":
        merge(a.out, a.parts)
        return
    run(a.kind, a.model, a.split, speakers_from(a.speakers) if a.speakers else None, a.out, extra)


if __name__ == "__main__":
    main()
