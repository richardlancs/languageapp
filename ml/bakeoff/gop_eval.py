"""GOP-based mispronunciation detection on speechocean762: the way the product pipeline works
(forced-align the canonical phones with CTC, score each phone), rather than free phone decoding.

For each canonical phone: CTC Viterbi alignment (torchaudio.functional.forced_align) gives its
frames; GOP = mean over those frames of [log p(canonical) - max_q log p(q)] (0 = best, more
negative = worse). A phone is human-labelled wrong when its mean expert score is < 0.5.
The decision threshold is picked on a train-split sample and applied to the test split.

Usage: python gop_eval.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --data ../data --out ../runs/A_gop.json
"""
import argparse, json, random, re, time

import numpy as np
import soundfile as sf
import torch
import torchaudio.functional as AF
from transformers import AutoModelForCTC, AutoProcessor

# ARPAbet (with stress) -> espeak token used by the *-espeak-cv-ft vocab
V = {"AA": "ɑː", "AE": "æ", "AO": "ɔː", "AW": "aʊ", "AY": "aɪ", "EH": "ɛ", "EY": "eɪ", "IH": "ɪ",
     "IY": "iː", "OW": "oʊ", "OY": "ɔɪ", "UH": "ʊ", "UW": "uː"}
C = {"B": "b", "CH": "tʃ", "D": "d", "DH": "ð", "F": "f", "G": "ɡ", "HH": "h", "JH": "dʒ", "K": "k",
     "L": "l", "M": "m", "N": "n", "NG": "ŋ", "P": "p", "R": "ɹ", "S": "s", "SH": "ʃ", "T": "t",
     "TH": "θ", "V": "v", "W": "w", "Y": "j", "Z": "z", "ZH": "ʒ"}


def token(ph):
    base, stress = re.match(r"([A-Z]+)(\d?)", ph.upper()).groups()
    if base == "AH":
        return "ə" if stress == "0" else "ʌ"
    if base == "ER":
        return "ɚ" if stress == "0" else "ɜː"
    return V.get(base) or C[base]


def load(data, split):
    root = data / "speechocean762"
    scores = json.loads((root / "resource/scores.json").read_text())
    wavs = dict(l.split(None, 1) for l in (root / f"{split}/wav.scp").read_text().splitlines())
    rows = []
    for utt, rel in wavs.items():
        phones, wrong = [], []
        for w in scores[utt]["words"]:
            for ph, acc in zip(w["phones"], w["phones-accuracy"]):
                phones.append(ph)
                wrong.append(acc < 0.5)
        rows.append((utt, str(root / rel), phones, wrong))
    return rows


def gop_scores(model, proc, vocab, rows):
    out, lat = [], []
    for utt, wav_path, phones, wrong in rows:
        wav, _ = sf.read(wav_path, dtype="float32")
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values
        t0 = time.perf_counter()
        with torch.inference_mode():
            lp = torch.log_softmax(model(x).logits, -1)[0]
        ids = [vocab[token(p)] for p in phones]
        try:
            ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=proc.tokenizer.pad_token_id)
        except RuntimeError:
            continue  # audio shorter than the target sequence
        lat.append((time.perf_counter() - t0) * 1000 / (len(wav) / 16000) * 4)
        ali = ali[0].tolist()
        # frames per target index: walk the alignment, a new token run starts a new target
        k, prev, spans = -1, None, [[] for _ in ids]
        for t, a in enumerate(ali):
            if a != proc.tokenizer.pad_token_id and (a != prev or prev is None):
                k += 1
            if a != proc.tokenizer.pad_token_id and 0 <= k < len(ids):
                spans[k].append(t)
            prev = a if a != proc.tokenizer.pad_token_id else None
        best = lp.max(-1).values
        for i, fr in enumerate(spans):
            if fr:
                g = float((lp[fr, ids[i]] - best[fr]).mean())
                out.append((g, wrong[i]))
    return out, lat


def prf(pairs, thr):
    tp = sum(1 for g, w in pairs if w and g < thr)
    fp = sum(1 for g, w in pairs if not w and g < thr)
    fn = sum(1 for g, w in pairs if w and g >= thr)
    p, r = tp / max(tp + fp, 1), tp / max(tp + fn, 1)
    return {"precision": p, "recall": r, "f1": 2 * p * r / max(p + r, 1e-9), "threshold": thr}


def auc(pairs):
    pos = [-g for g, w in pairs if w]
    neg = [-g for g, w in pairs if not w]
    allv = np.array(pos + neg)
    ranks = allv.argsort().argsort() + 1
    return float((ranks[: len(pos)].sum() - len(pos) * (len(pos) + 1) / 2) / (len(pos) * len(neg)))


def main():
    from pathlib import Path
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--data", default="../data")
    ap.add_argument("--out", required=True)
    ap.add_argument("--train-n", type=int, default=500)
    ap.add_argument("--threads", type=int, default=4)
    a = ap.parse_args()
    torch.set_num_threads(a.threads)
    proc = AutoProcessor.from_pretrained(a.model)
    model = AutoModelForCTC.from_pretrained(a.model).eval()
    vocab = proc.tokenizer.get_vocab()
    data = Path(a.data)
    train = load(data, "train")
    random.Random(762).shuffle(train)
    tr, _ = gop_scores(model, proc, vocab, train[: a.train_n])
    grid = sorted({round(g, 2) for g, _ in tr})
    thr = max(grid, key=lambda t: prf(tr, t)["f1"])
    te, lat = gop_scores(model, proc, vocab, load(data, "test"))
    res = {"model": a.model, "method": "CTC forced alignment + GOP (mean log-posterior ratio)",
           "train_phones": len(tr), "test_phones": len(te), "test_wrong": sum(w for _, w in te),
           "threshold_from_train": thr, "test": prf(te, thr), "test_auc": auc(te),
           "latency_ms_4s_p50_incl_align": float(np.median(lat))}
    json.dump(res, open(a.out, "w"), indent=2)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
