"""ONNX Runtime CPU latency for an exported model, fp32 vs INT8, on a 4 s clip, plus a check
that ONNX logits match PyTorch. Export first with ml/export/export_onnx.py --int8.
Usage: python onnx_latency.py --onnx ../models/A.onnx --model facebook/wav2vec2-lv-60-espeak-cv-ft --out ../runs/A_onnx.json
"""
import argparse, json, os, statistics, time

import numpy as np
import onnxruntime as ort
import torch
from transformers import AutoModelForCTC


def bench(path, x, threads, n=20):
    so = ort.SessionOptions()
    so.intra_op_num_threads = threads
    s = ort.InferenceSession(path, so, providers=["CPUExecutionProvider"])
    s.run(None, {"input_values": x})  # warm-up
    t = []
    for _ in range(n):
        t0 = time.perf_counter()
        out = s.run(None, {"input_values": x})[0]
        t.append((time.perf_counter() - t0) * 1000)
    return out, {"p50_ms": statistics.median(t), "p95_ms": float(np.percentile(t, 95)),
                 "size_mb": os.path.getsize(path) / 1e6}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--onnx", required=True)
    ap.add_argument("--model", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--wav", help="real 16 kHz clip, padded or trimmed to 4 s (default: noise)")
    a = ap.parse_args()
    if a.wav:
        import soundfile as sf
        w, _ = sf.read(a.wav, dtype="float32")
        w = np.pad(w, (0, max(0, 64000 - len(w))))[:64000]
        x = ((w - w.mean()) / (w.std() + 1e-7))[None, :].astype(np.float32)
    else:
        x = np.random.default_rng(0).standard_normal((1, 16000 * 4)).astype(np.float32)
    out32, r32 = bench(a.onnx, x, a.threads)
    int8 = a.onnx.replace(".onnx", ".int8.onnx")
    out8, r8 = bench(int8, x, a.threads) if os.path.exists(int8) else (None, None)
    with torch.inference_mode():
        ref = AutoModelForCTC.from_pretrained(a.model).eval()(torch.from_numpy(x)).logits.numpy()
    res = {"onnx_fp32": r32, "onnx_int8": r8, "threads": a.threads,
           "max_abs_diff_vs_torch": float(np.abs(out32 - ref).max()),
           "argmax_agreement_fp32": float((out32.argmax(-1) == ref.argmax(-1)).mean()),
           "argmax_agreement_int8": float((out8.argmax(-1) == ref.argmax(-1)).mean()) if out8 is not None else None}
    json.dump(res, open(a.out, "w"), indent=2)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
