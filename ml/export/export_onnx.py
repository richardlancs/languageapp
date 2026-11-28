"""Export a HF CTC phoneme model to ONNX for the Rust spike (P0-ML-2) and the scoring service.

Usage: python export_onnx.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out models/lv60.onnx [--int8]
       [--ref-vocab models/A.onnx.vocab.json] [--check-wav clip.wav]
--model may be a local fine-tuned checkpoint directory (ml/finetune). --ref-vocab fails the export
unless the vocab file is identical to the reference one (interface 11: same vocabulary as model A).
--check-wav compares ONNX Runtime logits (fp32 and, with --int8, INT8) against PyTorch on one clip.
Writes <out> plus <out>.vocab.json (id -> label) that the Rust side uses to map frames to phones.
Input: "input_values" float32 [batch, samples] at 16 kHz. Output: "logits" [batch, frames, vocab], 20 ms per frame.
"""
import argparse, json

import torch
from transformers import AutoModelForCTC, AutoProcessor


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--int8", action="store_true", help="also write a dynamic INT8 copy for CPU")
    ap.add_argument("--ref-vocab", help="fail unless <out>.vocab.json equals this file's vocabulary")
    ap.add_argument("--check-wav", help="16 kHz wav to compare ONNX and PyTorch logits on")
    a = ap.parse_args()
    proc = AutoProcessor.from_pretrained(a.model)
    model = AutoModelForCTC.from_pretrained(a.model).eval()
    dummy = torch.zeros(1, 16000 * 4)
    torch.onnx.export(
        model, (dummy,), a.out, input_names=["input_values"], output_names=["logits"],
        dynamic_axes={"input_values": {0: "batch", 1: "samples"}, "logits": {0: "batch", 1: "frames"}},
        opset_version=17,
    )
    vocab = {i: t for t, i in proc.tokenizer.get_vocab().items()}
    json.dump({"blank_id": proc.tokenizer.pad_token_id, "labels": vocab}, open(a.out + ".vocab.json", "w"), ensure_ascii=False)
    if a.int8:
        from onnxruntime.quantization import QuantType, quantize_dynamic
        # Conv layers use weight-norm (non-initializer weights), so quantize MatMul only.
        quantize_dynamic(a.out, a.out.replace(".onnx", ".int8.onnx"), weight_type=QuantType.QInt8, op_types_to_quantize=["MatMul"])
    if a.ref_vocab:
        ref = json.load(open(a.ref_vocab))
        mine = json.load(open(a.out + ".vocab.json"))
        assert ref == mine, "vocabulary differs from the reference model"
        print("vocab identical to", a.ref_vocab)
    if a.check_wav:
        check(model, proc, a.out, a.check_wav, a.int8)
    print("wrote", a.out)


def check(model, proc, out, wav_path, int8):
    import numpy as np
    import onnxruntime as ort
    import soundfile as sf
    wav, _ = sf.read(wav_path, dtype="float32")
    x = proc(wav, sampling_rate=16000, return_tensors="np").input_values.astype(np.float32)
    with torch.inference_mode():
        ref = model(torch.from_numpy(x)).logits.numpy()
    paths = [out] + ([out.replace(".onnx", ".int8.onnx")] if int8 else [])
    for p in paths:
        y = ort.InferenceSession(p, providers=["CPUExecutionProvider"]).run(["logits"], {"input_values": x})[0]
        assert y.shape == ref.shape, (y.shape, ref.shape)
        print(f"{p}: logits {y.shape}, max abs diff {np.abs(y - ref).max():.2e}, "
              f"argmax agreement {(y.argmax(-1) == ref.argmax(-1)).mean():.4f}")


if __name__ == "__main__":
    main()
