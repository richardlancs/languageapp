"""Build bake-off manifests (JSONL) from the downloaded corpora under ml/data/.

speechocean762 (test split): canonical phones from scores.json; a phone is labelled wrong when its
mean expert accuracy score is < 0.5 (0 = wrong or missing, 1 = heavy accent, 2 = correct).
LibriSpeech test-clean: native reference phones from CMUdict; utterances with OOV words are skipped.
Usage: python build_manifests.py --data ../data [--libri-n 300]
"""
import argparse, json, random, re
from pathlib import Path

STRESS = re.compile(r"\d$")


def so762(data: Path):
    root = data / "speechocean762"
    scores = json.loads((root / "resource/scores.json").read_text())
    wavs = dict(l.split(None, 1) for l in (root / "test/wav.scp").read_text().splitlines())
    spk = dict(l.split(None, 1) for l in (root / "test/utt2spk").read_text().splitlines())
    out = []
    for utt, rel in wavs.items():
        s = scores[utt]
        canon, wrong = [], []
        for w in s["words"]:
            for ph, acc in zip(w["phones"], w["phones-accuracy"]):
                canon.append(STRESS.sub("", ph.upper()))
                wrong.append(acc < 0.5)
        out.append({"id": utt, "wav": str(root / rel), "canonical": canon, "actual": None,
                    "wrong": wrong, "l1": "zh", "speaker": spk[utt], "set": "so762-test"})
    return out


def libri(data: Path, n: int):
    lex = {}
    for line in (data / "cmudict.dict").read_text().splitlines():
        parts = line.split("#")[0].split()
        if parts and "(" not in parts[0]:
            lex[parts[0].upper()] = [STRESS.sub("", p) for p in parts[1:]]
    rows = []
    for trans in sorted((data / "LibriSpeech/test-clean").rglob("*.trans.txt")):
        for line in trans.read_text().splitlines():
            utt, text = line.split(" ", 1)
            words = text.split()
            if all(w in lex for w in words):
                flac = trans.parent / f"{utt}.flac"
                rows.append({"id": utt, "wav": str(flac), "canonical": sum((lex[w] for w in words), []),
                             "actual": None, "wrong": None, "l1": "en", "speaker": utt.split("-")[0], "set": "libri-test-clean"})
    random.Random(762).shuffle(rows)
    return rows[:n]


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default="../data")
    ap.add_argument("--libri-n", type=int, default=300)
    a = ap.parse_args()
    d = Path(a.data)
    for name, rows in (("so762_test", so762(d)), ("libri_test_clean", libri(d, a.libri_n))):
        p = d / f"{name}.jsonl"
        p.write_text("".join(json.dumps(r) + "\n" for r in rows))
        print(name, len(rows), "->", p)
