"""Check that model A's ONNX export (what the Rust scoring service runs) gives the same
PhoneFeatures as the PyTorch model used by extract.py, on a few test utterances.

Usage (from ml/mdd): python check_onnx.py --n 20
"""
import os
import argparse
from pathlib import Path

import numpy as np
import onnxruntime as ort
import soundfile as sf
import torch
import torchaudio.functional as AF
from transformers import AutoModelForCTC, AutoProcessor

import phones as P
from extract import MODEL, load_split, phone_columns, spans_from_alignment

ONNX = Path(os.environ.get("CLEARSPEAK_ML_DIR", "ml")) / "models" / "A.onnx"


def feats(lp, ids, cols, blank):
    ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=blank)
    spans = spans_from_alignment(ali[0].tolist(), len(ids), blank)
    best = lp.max(-1).values
    lp39 = torch.stack([torch.logsumexp(lp[:, c], -1) if len(c) > 1 else lp[:, c[0]] for c in cols], -1)
    g = np.array([float((lp[fr, ids[i]] - best[fr]).mean()) for i, fr in enumerate(spans)])
    m = np.stack([lp39[fr].mean(0).numpy() for fr in spans])
    return g, m, [len(fr) for fr in spans]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=20)
    a = ap.parse_args()
    proc = AutoProcessor.from_pretrained(MODEL)
    model = AutoModelForCTC.from_pretrained(MODEL).eval()
    vocab = proc.tokenizer.get_vocab(); blank = proc.tokenizer.pad_token_id
    cols = phone_columns(vocab)
    sess = ort.InferenceSession(str(ONNX), providers=["CPUExecutionProvider"])
    name = sess.get_inputs()[0].name
    dg = dm = 0.0; fr_diff = n_ph = 0
    for utt, _, path, phones in load_split("test")[: a.n]:
        wav, _ = sf.read(path, dtype="float32")
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values
        with torch.inference_mode():
            lt = torch.log_softmax(model(x).logits[0].float(), -1)
        lo = torch.log_softmax(torch.from_numpy(sess.run(None, {name: x.numpy()})[0][0]).float(), -1)
        ids = [vocab[P.token(ph)] for ph, *_ in phones]
        g1, m1, f1 = feats(lt, ids, cols, blank)
        g2, m2, f2 = feats(lo, ids, cols, blank)
        dg = max(dg, np.abs(g1 - g2).max()); dm = max(dm, np.abs(m1 - m2).max())
        fr_diff += sum(x != y for x, y in zip(f1, f2)); n_ph += len(ids)
    print(f"{a.n} utts, {n_ph} phones: max |gop diff| {dg:.2e}, max |mlp diff| {dm:.2e}, "
          f"phones with different frame counts: {fr_diff}")


if __name__ == "__main__":
    main()
