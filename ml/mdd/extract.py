"""Extract per-phone PhoneFeatures (and pooled hidden states) from speechocean762 with model A.

The features follow the `PhoneFeatures` doc comments in crates/mdd/src/lib.rs and the
Phase 0 code in ml/bakeoff/gop_eval.py exactly:
  * audio normalised to zero mean, unit variance (Wav2Vec2FeatureExtractor, do_normalize);
  * lp = log_softmax over the full vocabulary (392 tokens), computed in float32 on CPU;
  * CTC Viterbi forced alignment of the expected tokens (torchaudio forced_align, blank=0);
  * per-phone frame spans by the gop_eval.py walk (a new non-blank run starts a new target);
  * gop = mean over the span of lp[t, expected_token] - max_v lp[t, v];
  * mean_log_posteriors[j] = mean over the span of lp[t, token_j], where AH and ER take a
    per-frame logsumexp of their two tokens before the mean;
  * duration_ms = 20 * frames.
The acoustic model runs on CPU by default (--device mps is ~5e-4 off in log space); logits are moved to CPU before
log_softmax so the post-processing matches the ONNX/CPU path in the scoring service.

Usage (from ml/mdd):
  python extract.py --split train --out out/feat_train.npz [--hidden 12,18,24]
"""
import os
import argparse
import json
import time
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import torchaudio.functional as AF
from transformers import AutoModelForCTC, AutoProcessor

import phones as P

MODEL = "facebook/wav2vec2-lv-60-espeak-cv-ft"
DATA = Path(os.environ.get("CLEARSPEAK_ML_DIR", "ml")) / "data" / "speechocean762"
FRAME_MS = 20


def load_split(split):
    scores = json.loads((DATA / "resource/scores.json").read_text())
    wavs = dict(l.split(None, 1) for l in (DATA / f"{split}/wav.scp").read_text().splitlines())
    spk = dict(l.split() for l in (DATA / f"{split}/utt2spk").read_text().splitlines())
    rows = []
    for utt, rel in sorted(wavs.items()):
        phones = []  # (phone_with_stress, accuracy, index_in_word, word_len)
        for w in scores[utt]["words"]:
            n = len(w["phones"])
            for i, (ph, acc) in enumerate(zip(w["phones"], w["phones-accuracy"])):
                phones.append((ph, acc, i, n))
        rows.append((utt, spk[utt], str(DATA / rel.strip()), phones))
    return rows


def spans_from_alignment(ali, n_targets, blank):
    """gop_eval.py's walk: frames per target index."""
    k, prev, spans = -1, None, [[] for _ in range(n_targets)]
    for t, a in enumerate(ali):
        if a != blank and (a != prev or prev is None):
            k += 1
        if a != blank and 0 <= k < n_targets:
            spans[k].append(t)
        prev = a if a != blank else None
    return spans


def phone_columns(vocab):
    """For each of the 39 phones: the list of vocab ids whose logsumexp gives its column."""
    cols = []
    for p in P.ALL:
        toks = P.MERGED.get(p, (P.TOKEN.get(p),))
        cols.append([vocab[t] for t in toks])
    return cols


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--split", required=True, choices=["train", "test"])
    ap.add_argument("--out", required=True)
    ap.add_argument("--device", default="cpu")
    ap.add_argument("--hidden", default="", help="comma-separated hidden_states indices to mean-pool per phone")
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    dev = torch.device(a.device)
    proc = AutoProcessor.from_pretrained(MODEL)
    model = AutoModelForCTC.from_pretrained(MODEL).eval().to(dev)
    vocab = proc.tokenizer.get_vocab()
    blank = proc.tokenizer.pad_token_id
    cols = phone_columns(vocab)
    layers = [int(x) for x in a.hidden.split(",") if x]

    rows = load_split(a.split)
    if a.limit:
        rows = rows[: a.limit]
    rec = {k: [] for k in ["utt", "spk", "pos", "expected", "prev", "next", "stress", "gop", "mlp",
                           "frames", "start_frame", "index_in_word", "word_len", "acc"]}
    hid = {l: [] for l in layers}
    skipped, t0 = [], time.time()
    for n_done, (utt, spk, path, phones) in enumerate(rows):
        wav, sr = sf.read(path, dtype="float32")
        assert sr == 16000, (path, sr)
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values.to(dev)
        with torch.inference_mode():
            o = model(x, output_hidden_states=bool(layers))
        lp = torch.log_softmax(o.logits[0].float().cpu(), -1)  # (T, V) float32, CPU
        ids = [vocab[P.token(ph)] for ph, *_ in phones]
        try:
            ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=blank)
        except RuntimeError:
            skipped.append(utt)  # audio shorter than the target sequence
            continue
        spans = spans_from_alignment(ali[0].tolist(), len(ids), blank)
        best = lp.max(-1).values
        # (T, 39) per-frame phone log posteriors (AH/ER logsumexp of two tokens)
        lp39 = torch.stack([torch.logsumexp(lp[:, c], -1) if len(c) > 1 else lp[:, c[0]] for c in cols], -1)
        bases = [P.split_phone(ph) for ph, *_ in phones]
        for i, ((ph, acc, iw, wl), fr) in enumerate(zip(phones, spans)):
            base, stress = bases[i]
            rec["utt"].append(utt)
            rec["spk"].append(spk)
            rec["pos"].append(i)
            rec["expected"].append(P.IDX[base])
            rec["prev"].append(P.IDX[bases[i - 1][0]] if i > 0 else P.NONE_ID)
            rec["next"].append(P.IDX[bases[i + 1][0]] if i + 1 < len(bases) else P.NONE_ID)
            rec["stress"].append(stress if (stress is not None and base in P.VOWELS) else -1)
            rec["index_in_word"].append(iw)
            rec["word_len"].append(wl)
            rec["acc"].append(acc)
            rec["frames"].append(len(fr))
            rec["start_frame"].append(fr[0] if fr else -1)
            if fr:
                rec["gop"].append(float((lp[fr, ids[i]] - best[fr]).mean()))
                rec["mlp"].append(lp39[fr].mean(0).numpy())
            else:  # never happens with CTC forced alignment, kept for completeness
                rec["gop"].append(0.0)
                rec["mlp"].append(np.zeros(39, np.float32))
            for l in layers:
                h = o.hidden_states[l][0]
                hid[l].append(h[fr].mean(0).float().cpu().numpy().astype(np.float16) if fr
                              else np.zeros(h.shape[-1], np.float16))
        if n_done % 200 == 0:
            print(f"{a.split} {n_done}/{len(rows)} {time.time() - t0:.0f}s", flush=True)
    out = {k: np.asarray(v) for k, v in rec.items()}
    out["gop"] = out["gop"].astype(np.float32)
    out["mlp"] = np.stack(rec["mlp"]).astype(np.float32)
    out["duration_ms"] = (out["frames"] * FRAME_MS).astype(np.int64)
    out["label"] = out["acc"] < 0.5
    for l in layers:
        out[f"hidden_{l}"] = np.stack(hid[l])
    out["skipped"] = np.asarray(skipped)
    np.savez(a.out, **out)
    print(f"done {a.split}: {len(out['gop'])} phones, {out['label'].sum()} wrong, "
          f"{len(skipped)} skipped utts, {time.time() - t0:.0f}s")


if __name__ == "__main__":
    main()
