"""Write a speechocean762-shaped copy of LibriSpeech test-clean for `scoring mdd-eval`.

Every phone is native by assumption (accuracy 2.0), so the Rust pipeline's dump gives the
served model's features on native read speech. train.py uses them to estimate the native
false-flag rate of each head (section 2 guard: <= 3% wrong, <= 8% accented).

Pronunciations come from the scoring service's lexicon (cmudict, first entry). Utterances
with any out-of-vocabulary word are dropped. FLAC is converted to 16 kHz mono WAV.

Usage (from ml/mdd, Phase 0 venv, run with -I since it reads downloaded data):
  python -I librispeech_set.py --libri $CLEARSPEAK_ML_DIR/data/LibriSpeech/test-clean \
      --lexicon $CLEARSPEAK_ML_DIR/data/cmudict.dict --out out/libri --per-speaker 20
then
  scoring mdd-eval --data ml/mdd/out/libri --split test --dump ml/mdd/out/int8_libri.jsonl
"""
import argparse
import json
from pathlib import Path

import soundfile as sf


def lexicon(path):
    lex = {}
    for line in Path(path).read_text(encoding="utf-8", errors="replace").splitlines():
        parts = line.split()
        if len(parts) < 2 or "(" in parts[0] or parts[0] in lex:
            continue  # keep the first pronunciation only
        phones = [p for p in parts[1:] if not p.startswith("#")]
        lex[parts[0].lower()] = phones
    return lex


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--libri", required=True)
    ap.add_argument("--lexicon", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--per-speaker", type=int, default=20)
    ap.add_argument("--max-words", type=int, default=30, help="skip long utterances (keeps runtime down)")
    a = ap.parse_args()
    lex = lexicon(a.lexicon)
    root, out = Path(a.libri), Path(a.out)
    (out / "test").mkdir(parents=True, exist_ok=True)
    (out / "resource").mkdir(parents=True, exist_ok=True)
    scores, scp, spk_lines, oov = {}, [], [], 0
    for spk in sorted(p for p in root.iterdir() if p.is_dir()):
        kept = 0
        for chap in sorted(p for p in spk.iterdir() if p.is_dir()):
            for line in (chap / f"{spk.name}-{chap.name}.trans.txt").read_text().splitlines():
                if kept >= a.per_speaker:
                    break
                utt, text = line.split(" ", 1)
                words = text.split()
                if len(words) > a.max_words:
                    continue
                if any(w.lower() not in lex for w in words):
                    oov += 1
                    continue
                wav, sr = sf.read(chap / f"{utt}.flac", dtype="float32")
                assert sr == 16000 and wav.ndim == 1, (utt, sr, wav.shape)
                rel = f"WAVE/{spk.name}/{utt}.wav"
                (out / rel).parent.mkdir(parents=True, exist_ok=True)
                sf.write(out / rel, wav, 16000, subtype="PCM_16")
                scores[utt] = {"text": text, "words": [
                    {"text": w, "phones": lex[w.lower()], "phones-accuracy": [2.0] * len(lex[w.lower()])}
                    for w in words]}
                scp.append(f"{utt}\t{rel}")
                spk_lines.append(f"{utt} {spk.name}")
                kept += 1
    (out / "resource/scores.json").write_text(json.dumps(scores))
    (out / "test/wav.scp").write_text("\n".join(scp) + "\n")
    (out / "test/utt2spk").write_text("\n".join(spk_lines) + "\n")
    n_ph = sum(len(w["phones"]) for u in scores.values() for w in u["words"])
    print(f"{len(scp)} utterances, {n_ph} phones, {len(set(l.split()[1] for l in spk_lines))} speakers, "
          f"{oov} skipped for OOV")


if __name__ == "__main__":
    main()
