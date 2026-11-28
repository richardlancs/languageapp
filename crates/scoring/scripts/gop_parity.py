"""Python reference GOPs for the Rust parity test (crates/scoring/tests/parity.rs).

Runs the gop_eval.py pipeline (ml/bakeoff/gop_eval.py: HF processor + PyTorch model,
torchaudio CTC forced alignment, the same span walk and GOP formula) on the first N
utterances of speechocean762 test, in wav.scp order, against the corpus' canonical
phones, and writes {utt_id: [gop or null per phone]} as JSON. `null` marks a phone the
aligner gave no frames (gop_eval.py skips those).

With --compare RUST_JSON it instead compares a Rust dump of the same shape and exits
non-zero if the mean absolute GOP difference per phone is 0.05 or more.

Usage (from the repo root, in the Phase 0 venv; model weights come from the local
Hugging Face cache, nothing is downloaded):
    HF_HUB_OFFLINE=1 python crates/scoring/scripts/gop_parity.py \
        --so762 $CLEARSPEAK_ML_DIR/data/speechocean762 --n 20 --out /tmp/ref.json
    python crates/scoring/scripts/gop_parity.py --compare /tmp/rust.json --ref /tmp/ref.json
"""
import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def reference(so762: Path, n: int, model_id: str, threads: int):
    sys.path.insert(0, str(ROOT / "ml" / "bakeoff"))
    import soundfile as sf
    import torch
    import torchaudio.functional as AF
    from gop_eval import token  # the exact ARPAbet -> espeak mapping under test
    from transformers import AutoModelForCTC, AutoProcessor

    torch.set_num_threads(threads)
    proc = AutoProcessor.from_pretrained(model_id)
    model = AutoModelForCTC.from_pretrained(model_id).eval()
    vocab = proc.tokenizer.get_vocab()
    blank = proc.tokenizer.pad_token_id
    scores = json.loads((so762 / "resource/scores.json").read_text())
    lines = (so762 / "test/wav.scp").read_text().splitlines()[:n]
    out = {}
    for line in lines:
        utt, rel = line.split(None, 1)
        phones = [ph for w in scores[utt]["words"] for ph in w["phones"]]
        wav, _ = sf.read(str(so762 / rel.strip()), dtype="float32")
        x = proc(wav, sampling_rate=16000, return_tensors="pt").input_values
        with torch.inference_mode():
            lp = torch.log_softmax(model(x).logits, -1)[0]
        ids = [vocab[token(p)] for p in phones]
        ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=blank)
        ali = ali[0].tolist()
        # Span walk copied from gop_eval.py::gop_scores.
        k, prev, spans = -1, None, [[] for _ in ids]
        for t, a in enumerate(ali):
            if a != blank and (a != prev or prev is None):
                k += 1
            if a != blank and 0 <= k < len(ids):
                spans[k].append(t)
            prev = a if a != blank else None
        best = lp.max(-1).values
        out[utt] = [float((lp[fr, ids[i]] - best[fr]).mean()) if fr else None for i, fr in enumerate(spans)]
    return out


def compare(rust: dict, ref: dict, tol: float) -> int:
    diffs, worst = [], (0.0, None)
    for utt, r in ref.items():
        got = rust.get(utt)
        if got is None or len(got) != len(r):
            print(f"FAIL {utt}: phone count {None if got is None else len(got)} != {len(r)}")
            return 1
        for i, (a, b) in enumerate(zip(got, r)):
            if a is None or b is None:
                continue
            d = abs(a - b)
            diffs.append(d)
            if d > worst[0]:
                worst = (d, f"{utt}[{i}]")
    mean = sum(diffs) / max(len(diffs), 1)
    print(f"parity: {len(ref)} utterances, {len(diffs)} phones, mean |dGOP| {mean:.4f}, "
          f"max {worst[0]:.4f} at {worst[1]}, tolerance {tol}")
    return 0 if diffs and mean < tol else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--so762", type=Path)
    ap.add_argument("--n", type=int, default=20)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--model", default="facebook/wav2vec2-lv-60-espeak-cv-ft")
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--compare", type=Path, help="Rust GOP JSON to check against --ref")
    ap.add_argument("--ref", type=Path)
    ap.add_argument("--tol", type=float, default=0.05)
    a = ap.parse_args()
    if a.compare:
        sys.exit(compare(json.loads(a.compare.read_text()), json.loads(a.ref.read_text()), a.tol))
    res = reference(a.so762, a.n, a.model, a.threads)
    a.out.write_text(json.dumps(res))
    print(f"wrote {len(res)} utterances to {a.out}")


if __name__ == "__main__":
    main()
