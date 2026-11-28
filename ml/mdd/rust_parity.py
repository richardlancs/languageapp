"""Feature and p_error parity between the Rust scoring pipeline and the Python extraction.

Input: a JSONL dump from `scoring mdd-eval --dump rows.jsonl` (one row per expected phone).
For the same utterances this script recomputes every PhoneFeatures field in Python with
the extract.py pipeline on two backends:
  * onnx  - the same A.onnx the Rust service runs (onnxruntime, CPU). This is the parity
            check: the max abs diff of every feature and of p_error must be tiny.
  * torch - the PyTorch model used to extract the training features (reported only; the
            two backends differ by about 1e-3).
p_error is evaluated from the model JSON by an independent pure-Python tree walker.

Usage (from ml/mdd, in the Phase 0 venv; HF_HUB_OFFLINE=1):
  python rust_parity.py --rows out/rust50.jsonl [--model model/mdd-gbdt-v1.json] [--torch]
Exit status 1 if any onnx-backend tolerance is exceeded.
"""
import os
import argparse
import json
import sys
from pathlib import Path

import numpy as np
import onnxruntime as ort
import soundfile as sf
import torch
import torchaudio.functional as AF
from transformers import AutoModelForCTC, AutoProcessor

import phones as P
from extract import MODEL, load_split, phone_columns, spans_from_alignment
from segment import candidates, segment_features

ONNX = Path(os.environ.get("CLEARSPEAK_ML_DIR", "ml")) / "models" / "A.onnx"
REPO = Path(__file__).resolve().parents[2]
TOL = {"gop": 1e-3, "mlp": 1e-3, "p_error": 1e-3, "seg": 1e-3}
SEG_KEYS = ["deletion_delta", "sub_delta", "sub_best", "blank_mean", "window_expected_peak"]


def py_features(lp, phones, vocab, cols, blank):
    """PhoneFeatures for one utterance from a (T, V) float32 log_softmax tensor."""
    ids = [vocab[P.token(ph)] for ph, *_ in phones]
    ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=blank)
    spans = spans_from_alignment(ali[0].tolist(), len(ids), blank)
    best = lp.max(-1).values
    lp39 = torch.stack([torch.logsumexp(lp[:, c], -1) if len(c) > 1 else lp[:, c[0]] for c in cols], -1)
    bases = [P.split_phone(ph) for ph, *_ in phones]
    out = []
    for i, ((ph, acc, iw, wl), fr) in enumerate(zip(phones, spans)):
        base, stress = bases[i]
        out.append({
            "expected": base, "prev": bases[i - 1][0] if i else None,
            "next": bases[i + 1][0] if i + 1 < len(bases) else None,
            "gop": float((lp[fr, ids[i]] - best[fr]).mean()), "mlp": lp39[fr].mean(0).numpy(),
            "frames": len(fr), "duration_ms": 20 * len(fr), "start_frame": fr[0],
            "index_in_word": iw, "word_len": wl,
            "stress": stress if (stress is not None and base in P.VOWELS) else None, "_ph": ph,
        })
    return out


def add_segment(f, lp, vocab, cols, blank):
    """segment.py features for one utterance's rows (in place)."""
    toks = [vocab[P.token(r["_ph"])] for r in f]
    spans = [(r["start_frame"], r["start_frame"] + r["frames"]) for r in f]
    lp39 = torch.stack([torch.logsumexp(lp[:, c], -1) if len(c) > 1 else lp[:, c[0]] for c in cols], -1)
    subs = P.l1_substitutions(REPO / "content/l1_profiles")["zh"]
    rows = segment_features(lp, toks, spans, [P.IDX[r["expected"]] for r in f], subs,
                            candidates(vocab), blank, lp39)
    for r, sg in zip(f, rows):
        r["seg"] = {"deletion_delta": sg[0], "sub_delta": sg[1],
                    "sub_best": P.ALL[int(sg[2])] if int(sg[2]) != P.NONE_ID else None,
                    "blank_mean": sg[4], "window_expected_peak": sg[5]}


# ---------------------------------------------------------------- model JSON evaluator

class Model:
    def __init__(self, path):
        m = json.loads(Path(path).read_text())
        self.v2 = m["format"].endswith("-v2")
        assert m["feature_names"] == (P.FEATURE_NAMES_V2 if self.v2 else P.FEATURE_NAMES)
        self.trees = [t["tree_structure"] for t in m["lightgbm"]["tree_info"]]
        self.cx, self.cy = np.array(m["calibration"]["x"]), np.array(m["calibration"]["y"])
        self.thr = m["threshold"]
        self.subs = {k: {e: set(v) for e, v in d.items()} for k, d in m["l1_substitutions"].items()}

    @staticmethod
    def _walk(node, x):
        while "leaf_value" not in node:
            v = float(x[node["split_feature"]])
            if node["decision_type"] == "==":
                cats = {int(c) for c in str(node["threshold"]).split("||")}
                left = (not np.isnan(v)) and v >= 0 and int(v) in cats
            else:
                mt = node["missing_type"]
                if np.isnan(v) and mt != "NaN":
                    v = 0.0
                if (mt == "Zero" and abs(v) <= 1e-35) or (mt == "NaN" and np.isnan(v)):
                    left = node["default_left"]
                else:
                    left = v <= node["threshold"]
            node = node["left_child"] if left else node["right_child"]
        return node["leaf_value"]

    def p_error(self, rows, l1="zh"):
        d = {
            "expected": np.array([P.IDX[r["expected"]] for r in rows]),
            "prev": np.array([P.IDX[r["prev"]] if r["prev"] else P.NONE_ID for r in rows]),
            "next": np.array([P.IDX[r["next"]] if r["next"] else P.NONE_ID for r in rows]),
            "gop": np.array([r["gop"] for r in rows], np.float32),
            "mlp": np.array([r["mlp"] for r in rows], np.float32),
            "duration_ms": np.array([r["duration_ms"] for r in rows]),
            "frames": np.array([r["frames"] for r in rows]),
            "index_in_word": np.array([r["index_in_word"] for r in rows]),
            "word_len": np.array([r["word_len"] for r in rows]),
            "stress": np.array([-1 if r["stress"] is None else r["stress"] for r in rows]),
        }
        x = P.feature_matrix(d["expected"], d["prev"], d["next"], d["gop"], d["mlp"], d["duration_ms"],
                             d["frames"], d["index_in_word"], d["word_len"], d["stress"],
                             self.subs.get(l1, self.subs["*"]))
        if self.v2:
            seg = np.array([[r["seg"][k] if k != "sub_best" else
                             (P.IDX[r["seg"]["sub_best"]] if r["seg"]["sub_best"] else P.NONE_ID)
                             for k in SEG_KEYS] for r in rows], np.float32)
            ctx = P.context_features(x, seg, np.array([r["utt"] for r in rows]), d["index_in_word"])
            x = np.concatenate([x, seg, ctx], 1)
        raw = np.array([sum(self._walk(t, xi) for t in self.trees) for xi in x])
        return np.interp(1 / (1 + np.exp(-raw)), self.cx, self.cy)


def compare(rust, ref, name):
    """Max abs diff per feature between two aligned lists of rows."""
    res = {}
    for key in ["gop", "duration_ms", "frames", "start_frame", "index_in_word", "word_len"]:
        res[key] = float(max(abs(float(a[key]) - float(b[key])) for a, b in zip(rust, ref)))
    if rust[0].get("seg"):
        for k in SEG_KEYS:
            if k == "sub_best":
                res["sub_best_mismatches"] = sum(a["seg"][k] != b["seg"][k] for a, b in zip(rust, ref))
            else:
                res[f"seg_{k}"] = float(np.nanmax([abs(a["seg"][k] - b["seg"][k]) for a, b in zip(rust, ref)]))
    res["mlp"] = float(max(np.abs(np.asarray(a["mlp"], np.float64) - np.asarray(b["mlp"], np.float64)).max()
                           for a, b in zip(rust, ref)))
    for key in ["expected", "prev", "next", "stress"]:
        res[f"{key}_mismatches"] = sum(a[key] != b[key] for a, b in zip(rust, ref))
    print(f"[{name}] " + ", ".join(f"{k} {v:.2e}" if isinstance(v, float) else f"{k} {v}" for k, v in res.items()))
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True)
    ap.add_argument("--model", default=str(Path(__file__).parent / "model/mdd-gbdt-v2.json"))
    ap.add_argument("--torch", action="store_true", help="also compare with the PyTorch backend")
    ap.add_argument("--l1", default="zh")
    ap.add_argument("--out")
    a = ap.parse_args()
    rows = [json.loads(l) for l in Path(a.rows).read_text().splitlines() if l.strip()]
    by_utt = {}
    for r in rows:
        by_utt.setdefault(r["utt"], []).append(r)
    split = {u: rec for u, *rec in ((u, s, p, ph) for u, s, p, ph in load_split("test"))}
    proc = AutoProcessor.from_pretrained(MODEL)
    vocab = proc.tokenizer.get_vocab(); blank = proc.tokenizer.pad_token_id
    cols = phone_columns(vocab)
    sess = ort.InferenceSession(str(ONNX), providers=["CPUExecutionProvider"])
    tmodel = AutoModelForCTC.from_pretrained(MODEL).eval() if a.torch else None
    ref_onnx, ref_torch, rust = [], [], []
    for utt, rr in by_utt.items():
        _, path, phones = split[utt]
        wav, _ = sf.read(path, dtype="float32")
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values
        lo = torch.log_softmax(torch.from_numpy(sess.run(None, {"input_values": x.numpy()})[0][0]).float(), -1)
        f = py_features(lo, phones, vocab, cols, blank)
        for r in f:
            r["utt"] = utt
        if rr[0].get("seg"):
            add_segment(f, lo, vocab, cols, blank)
        assert len(f) == len(rr), (utt, len(f), len(rr))
        ref_onnx += f; rust += sorted(rr, key=lambda r: r["pos"])
        if tmodel is not None:
            with torch.inference_mode():
                lt = torch.log_softmax(tmodel(x).logits[0].float(), -1)
            ft = py_features(lt, phones, vocab, cols, blank)
            for r in ft:
                r["utt"] = utt
            if rr[0].get("seg"):
                add_segment(ft, lt, vocab, cols, blank)
            ref_torch += ft
    m = Model(a.model)
    p_rust = np.array([r["p_error"] for r in rust])
    out = {"utterances": len(by_utt), "phones": len(rust)}
    out["onnx"] = compare(rust, ref_onnx, "rust vs python/onnx")
    out["onnx"]["p_error"] = float(np.abs(p_rust - m.p_error(ref_onnx, a.l1)).max())
    out["evaluator_p_error"] = float(np.abs(p_rust - m.p_error(rust, a.l1)).max())
    flags_r = p_rust >= m.thr
    flags_o = m.p_error(ref_onnx, a.l1) >= m.thr
    out["onnx"]["flag_mismatches"] = int((flags_r != flags_o).sum())
    print(f"[rust vs python/onnx] p_error {out['onnx']['p_error']:.2e}, flag mismatches {out['onnx']['flag_mismatches']}; "
          f"python evaluator on Rust features: p_error {out['evaluator_p_error']:.2e}")
    if ref_torch:
        out["torch"] = compare(rust, ref_torch, "rust vs python/torch (training backend)")
        pt = m.p_error(ref_torch, a.l1)
        out["torch"]["p_error"] = float(np.abs(p_rust - pt).max())
        out["torch"]["flag_mismatches"] = int(((pt >= m.thr) != flags_r).sum())
        print(f"[rust vs python/torch] p_error {out['torch']['p_error']:.2e}, flag mismatches {out['torch']['flag_mismatches']}")
    if a.out:
        Path(a.out).write_text(json.dumps(out, indent=2))
    o = out["onnx"]
    bad = [k for k in ["gop", "mlp", "p_error"] if o[k] > TOL[k]]
    bad += [k for k in o if k.startswith("seg_") and o[k] > TOL["seg"]]
    bad += [k for k in ["duration_ms", "frames", "start_frame", "index_in_word", "word_len"] if o[k] != 0]
    bad += [k for k in o if k.endswith("_mismatches") and o[k] != 0]
    if out["evaluator_p_error"] > 1e-6:
        bad.append("evaluator_p_error")
    if bad:
        print("FAIL:", bad)
        sys.exit(1)
    print("parity ok")


if __name__ == "__main__":
    main()
