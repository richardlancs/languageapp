"""Clip lists for the `mdd-freedecode` dump, plus per-phone labels.

Writes `out/clips_<set>.jsonl` (input to ml/mdd/freedecode) and `out/labels_<set>.json`
({clip id: {"spk", "acc": [per phone mean accuracy 0-2], "half", "l1"}}) for:
  so762_train, so762_test   speechocean762 (accuracy = mean expert score)
  libri                     out/libri (librispeech_set.py): every phone native (2.0)
  synth_dev, synth_test     PA-EVAL-1 synthetic accents (qa/accuracy/manifests/synth.jsonl),
                            split by voice as frozen there. Exact labels mapped onto the
                            accuracy scale: native 2.0, accented 1.0, wrong 0.0.

Usage (from ml/mdd, Phase 0 venv, -I since it reads downloaded data):
  python -I clips.py --so762 $CLEARSPEAK_ML_DIR/data/speechocean762 --accuracy-dir ~/clearspeak-data/accuracy
"""
import argparse
import json
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
LEVEL_ACC = {"native": 2.0, "accented": 1.0, "wrong": 0.0}


def kv(path):
    return dict(l.split(None, 1) for l in Path(path).read_text().splitlines() if l.strip())


def write(name, clips, labels):
    out = Path(__file__).parent / "out"
    out.mkdir(exist_ok=True)
    (out / f"clips_{name}.jsonl").write_text("".join(json.dumps(c) + "\n" for c in clips))
    (out / f"labels_{name}.json").write_text(json.dumps(labels))
    print(f"{name}: {len(clips)} clips, {sum(len(l['acc']) for l in labels.values())} phones")


def so762_like(root, split, name):
    scores = json.loads((root / "resource/scores.json").read_text())
    wavs, spk = kv(root / split / "wav.scp"), kv(root / split / "utt2spk")
    clips, labels = [], {}
    for utt, rel in wavs.items():
        u = scores[utt]
        clips.append({"id": utt, "wav": str(root / rel.strip()),
                      "words": [{"text": w["text"], "phones": w["phones"]} for w in u["words"]]})
        labels[utt] = {"spk": spk[utt].strip(), "acc": [a for w in u["words"] for a in w["phones-accuracy"]],
                       "half": None, "l1": "zh" if name.startswith("so762") else None}
    write(name, clips, labels)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--so762", required=True)
    ap.add_argument("--accuracy-dir", required=True)
    ap.add_argument("--libri", default=str(Path(__file__).parent / "out/libri"))
    a = ap.parse_args()
    so = Path(a.so762)
    so762_like(so, "train", "so762_train")
    so762_like(so, "test", "so762_test")
    so762_like(Path(a.libri), "test", "libri")
    acc_dir = Path(a.accuracy_dir).expanduser()
    rows = [json.loads(l) for l in (REPO / "qa/accuracy/manifests/synth.jsonl").read_text().splitlines() if l]
    for half in ("dev", "test"):
        clips, labels = [], {}
        for r in rows:
            if r["half"] != half:
                continue
            assert r["wav"].startswith("data:")
            n = sum(len(w["phones"]) for w in r["words"])
            assert len(r["labels"]) == n, r["id"]
            clips.append({"id": r["id"], "wav": str(acc_dir / r["wav"][5:]), "words": r["words"]})
            labels[r["id"]] = {"spk": r["speaker"], "acc": [LEVEL_ACC[l["level"]] for l in r["labels"]],
                               "half": half, "l1": r["l1"], "kind": r["kind"], "rung": r["rung"],
                               "item": r["item"]}
        write(f"synth_{half}", clips, labels)


if __name__ == "__main__":
    main()
