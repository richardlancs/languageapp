"""Export a HF CTC phoneme model to ONNX for the Rust spike (P0-ML-2) and the scoring service.

Usage: python export_onnx.py --model facebook/wav2vec2-lv-60-espeak-cv-ft --out models/lv60.onnx [--int8]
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
    print("wrote", a.out)


if __name__ == "__main__":
    main()
