"""P2-ML-2: CTC fine-tune of model A (facebook/wav2vec2-lv-60-espeak-cv-ft) on speechocean762 train.

The espeak vocabulary (392 tokens) and the CTC head are kept, so the ONNX signature and the
vocab file do not change. Targets are the canonical phones mapped to espeak tokens exactly as
the scoring pipeline expects them (ml/mdd/phones.py::token: AH0 -> ə, other AH -> ʌ, ...), but
the human phone scores decide what the model is taught:

  --policy drop   phones with mean expert accuracy < 0.5 (the MDD "wrong" label) are removed
                  from the target, so the model is never taught that a mispronounced segment is
                  the canonical phone (CTC is free to put blank or a neighbour there);
  --policy unk    the same phones are replaced by <unk>;
  --policy canonical  no masking (the naive baseline that teaches errors as correct).

speechocean762 has no record of the phone actually produced, so "train on the annotated
phones" is not possible with this corpus.

The CNN feature encoder is frozen. Speakers are split once (seed 762) into halves A and B, so
the GBDT can be trained on out-of-fold features (`--fold A` trains on half A and is used to
extract features for half B; `--fold full` trains on all of train and is the model that ships).
A speaker-held-out slice of the training speakers is the validation set. Early stopping uses
the GOP average precision on that slice (forced alignment of the full canonical sequence, as in
the scoring service), with the validation CTC loss logged alongside.

Usage (from the repo root):
  PY=/Users/richardlan/languageapp-phase0-speech-ai/ml/.venv312/bin/python
  HF_HUB_OFFLINE=1 $PY ml/finetune/train_ctc.py --fold A --out ml/finetune/out/ft_A --minutes 50
"""
import argparse
import json
import math
import random
import sys
import time
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import torch.nn.functional as F
import torchaudio.functional as AF
from sklearn.metrics import average_precision_score, roc_auc_score
from transformers import AutoModelForCTC, AutoProcessor

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "mdd"))
import phones as P  # noqa: E402
from extract import load_split, spans_from_alignment  # noqa: E402

BASE = "facebook/wav2vec2-lv-60-espeak-cv-ft"
SEED = 762


def speaker_halves():
    spk = sorted({s for _, s, _, _ in load_split("train")})
    random.Random(SEED).shuffle(spk)
    h = len(spk) // 2
    return {"A": sorted(spk[:h + 1]), "B": sorted(spk[h + 1:])}


def split_for(fold, val_frac):
    halves = speaker_halves()
    train_spk = (halves["A"] + halves["B"]) if fold == "full" else halves[fold]
    rng = random.Random(SEED + 1)
    pool = sorted(train_spk)
    rng.shuffle(pool)
    n_val = max(2, round(len(pool) * val_frac))
    val = sorted(pool[:n_val])
    tr = sorted(pool[n_val:])
    heldout = [] if fold == "full" else halves["B" if fold == "A" else "A"]
    return {"fold": fold, "train_speakers": tr, "val_speakers": val, "oof_speakers": heldout}


def normalise(wav):
    return ((wav - wav.mean()) / np.sqrt(wav.var() + 1e-7)).astype(np.float32)


def load_items(speakers, vocab, policy):
    want = set(speakers)
    items = []
    for utt, spk, path, phones in load_split("train"):
        if spk not in want:
            continue
        wav, sr = sf.read(path, dtype="float32")
        assert sr == 16000
        canon = [vocab[P.token(ph)] for ph, *_ in phones]
        wrong = [acc < 0.5 for _, acc, *_ in phones]
        if policy == "drop":
            tgt = [t for t, w in zip(canon, wrong) if not w]
        elif policy == "unk":
            tgt = [vocab["<unk>"] if w else t for t, w in zip(canon, wrong)]
        else:
            tgt = list(canon)
        items.append({"utt": utt, "x": normalise(wav), "tgt": tgt, "canon": canon, "wrong": wrong})
    return items


def batches(items, max_secs, rng):
    """Length-bucketed batches of at most max_secs of padded audio."""
    order = sorted(range(len(items)), key=lambda i: len(items[i]["x"]))
    out, cur = [], []
    for i in order:
        n = len(items[i]["x"])
        if cur and n * (len(cur) + 1) > max_secs * 16000:
            out.append(cur)
            cur = []
        cur.append(i)
    if cur:
        out.append(cur)
    rng.shuffle(out)
    return out


def ctc_loss(model, items, idx, dev, train=True):
    xs = [items[i]["x"] for i in idx]
    T = max(len(x) for x in xs)
    x = torch.zeros(len(xs), T)
    m = torch.zeros(len(xs), T, dtype=torch.long)
    for k, v in enumerate(xs):
        x[k, :len(v)] = torch.from_numpy(v)
        m[k, :len(v)] = 1
    out = model(x.to(dev), attention_mask=m.to(dev))
    lp = torch.log_softmax(out.logits.float(), -1).cpu()  # CTC loss is not implemented on MPS
    in_len = model._get_feat_extract_output_lengths(m.sum(-1)).cpu()
    tg = [torch.tensor(items[i]["tgt"], dtype=torch.long) for i in idx]
    tg_len = torch.tensor([len(t) for t in tg])
    loss = F.ctc_loss(lp.transpose(0, 1), torch.cat(tg), in_len, tg_len, blank=0,
                      reduction="none", zero_infinity=True)
    return (loss / tg_len.clamp(min=1)).mean()


@torch.no_grad()
def evaluate(model, items, dev):
    """GOP AP/AUC (label: accuracy < 0.5) and the CTC loss on the validation speakers."""
    model.eval()
    gops, ys, losses = [], [], []
    for i, it in enumerate(items):
        x = torch.from_numpy(it["x"])[None].to(dev)
        lp = torch.log_softmax(model(x).logits[0].float().cpu(), -1)
        ids = it["canon"]
        ali, _ = AF.forced_align(lp[None], torch.tensor([ids], dtype=torch.int32), blank=0)
        spans = spans_from_alignment(ali[0].tolist(), len(ids), 0)
        best = lp.max(-1).values
        for k, fr in enumerate(spans):
            gops.append(float((lp[fr, ids[k]] - best[fr]).mean()) if fr else -50.0)
            ys.append(it["wrong"][k])
        if it["tgt"]:
            losses.append(float(F.ctc_loss(lp[:, None], torch.tensor([it["tgt"]]), torch.tensor([lp.shape[0]]),
                                           torch.tensor([len(it["tgt"])]), blank=0, zero_infinity=True,
                                           reduction="sum")) / len(it["tgt"]))
    model.train()
    y = np.array(ys)
    s = -np.array(gops)
    return {"gop_ap": float(average_precision_score(y, s)), "gop_auc": float(roc_auc_score(y, s)),
            "ctc_loss": float(np.mean(losses)), "phones": int(len(y)), "wrong": int(y.sum())}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fold", required=True, choices=["A", "B", "full"])
    ap.add_argument("--out", required=True)
    ap.add_argument("--policy", default="drop", choices=["drop", "unk", "canonical"])
    ap.add_argument("--lr", type=float, default=2e-5)
    ap.add_argument("--warmup", type=int, default=100)
    ap.add_argument("--batch-secs", type=float, default=60.0)
    ap.add_argument("--freeze-layers", type=int, default=0, help="also freeze the bottom N transformer layers")
    ap.add_argument("--val-frac", type=float, default=0.2)
    ap.add_argument("--eval-every", type=int, default=50)
    ap.add_argument("--patience", type=int, default=4)
    ap.add_argument("--minutes", type=float, default=50.0, help="wall-clock training budget")
    ap.add_argument("--max-epochs", type=int, default=10)
    ap.add_argument("--max-steps", type=int, default=0)
    ap.add_argument("--eval-oof", action="store_true",
                    help="after training, score the best checkpoint on the other half's speakers (sweeps only)")
    a = ap.parse_args()
    torch.manual_seed(SEED)
    rng = random.Random(SEED)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    dev = torch.device("mps" if torch.backends.mps.is_available() else "cpu")

    split = split_for(a.fold, a.val_frac)
    (out / "split.json").write_text(json.dumps(split, indent=1))
    proc = AutoProcessor.from_pretrained(BASE)
    vocab = proc.tokenizer.get_vocab()
    model = AutoModelForCTC.from_pretrained(BASE, ctc_zero_infinity=True).to(dev)
    model.freeze_feature_encoder()
    for layer in model.wav2vec2.encoder.layers[:a.freeze_layers]:
        for p in layer.parameters():
            p.requires_grad = False
    model.train()
    tr = load_items(split["train_speakers"], vocab, a.policy)
    va = load_items(split["val_speakers"], vocab, a.policy)
    n_masked = sum(sum(it["wrong"]) for it in tr)
    print(f"fold {a.fold}: train {len(tr)} utts ({len(split['train_speakers'])} spk, {n_masked} wrong phones "
          f"handled by policy {a.policy}), val {len(va)} utts ({len(split['val_speakers'])} spk), device {dev}",
          flush=True)

    params = [p for p in model.parameters() if p.requires_grad]
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=0.0)
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda s: min(1.0, (s + 1) / a.warmup))
    log = {"args": vars(a), "evals": []}
    t_start = time.time()
    ev = evaluate(model, va, dev)
    ev.update(step=0, epoch=0, minutes=0.0)
    log["evals"].append(ev)
    print(json.dumps(ev), flush=True)
    best, bad, step, stop = ev["gop_ap"], 0, 0, None
    best_step = 0
    run_loss = []
    for epoch in range(1, a.max_epochs + 1):
        for b in batches(tr, a.batch_secs, rng):
            loss = ctc_loss(model, tr, b, dev)
            opt.zero_grad(set_to_none=True)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(params, 1.0)
            opt.step()
            sched.step()
            step += 1
            run_loss.append(loss.item())
            if step % a.eval_every == 0:
                ev = evaluate(model, va, dev)
                ev.update(step=step, epoch=epoch, minutes=(time.time() - t_start) / 60,
                          train_loss=float(np.mean(run_loss)))
                run_loss = []
                log["evals"].append(ev)
                print(json.dumps(ev), flush=True)
                if ev["gop_ap"] > best:
                    best, bad, best_step = ev["gop_ap"], 0, step
                    model.save_pretrained(out / "best")
                    proc.save_pretrained(out / "best")
                else:
                    bad += 1
                if bad >= a.patience:
                    stop = "early stop (val GOP AP)"
            if stop is None and (time.time() - t_start) / 60 > a.minutes:
                stop = "time budget"
            if stop is None and a.max_steps and step >= a.max_steps:
                stop = "max steps"
            if stop:
                break
        if stop:
            break
    if best_step == 0:
        print("no improvement over the base model; saving the base weights as best", flush=True)
        AutoModelForCTC.from_pretrained(BASE).save_pretrained(out / "best")
        proc.save_pretrained(out / "best")
    log.update(stop=stop or "max epochs", best_step=best_step, best_val_gop_ap=best, steps=step,
               train_minutes=(time.time() - t_start) / 60)
    if a.eval_oof and split["oof_speakers"]:
        del model, opt
        best_model = AutoModelForCTC.from_pretrained(out / "best").to(dev)
        log["oof"] = evaluate(best_model, load_items(split["oof_speakers"], vocab, a.policy), dev)
    (out / "train_log.json").write_text(json.dumps(log, indent=1))
    print(json.dumps({k: log.get(k) for k in ["stop", "best_step", "best_val_gop_ap", "steps", "train_minutes", "oof"]}))


if __name__ == "__main__":
    main()
