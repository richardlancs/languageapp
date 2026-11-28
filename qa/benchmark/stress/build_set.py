#!/usr/bin/env python3
"""Build the stress-v0 item list (qa/benchmark/stress/items.jsonl) for human annotation.

    python3 qa/benchmark/stress/build_set.py --so762 <speechocean762 dir> [--bank content/bank] \
        [--out qa/benchmark/stress/items.jsonl]

Deterministic (fixed seed, sorted inputs). Two strata, 300 words in all:

  so762-test   150 polysyllabic words from speechocean762 *test* utterances (real Mandarin-L1 learner
               audio, CC BY 4.0): every word the corpus experts scored as misplaced stress (stress = 5),
               then words scored correct (stress = 10) drawn at random until the stratum has 150, with
               the 2- vs 3+-syllable mix of the misplaced words. Annotators never see the corpus score.
  bank         150 polysyllabic words from content/bank/words.jsonl (no audio yet; recorded by consented
               beta learners, then annotated). Chosen at random, half 2-syllable, half 3+.

Never train or tune on these items: the so762 words come from the test split, and the bank words are
held out for P2-ML-1 promotion checks.
"""
import argparse
import json
import os
import random

SEED = 762


def syllables(phones):
    return sum(1 for p in phones if p[-1].isdigit())


def primary(phones):
    vowels = [p for p in phones if p[-1].isdigit()]
    for i, p in enumerate(vowels):
        if p.endswith("1"):
            return i
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--so762", required=True)
    ap.add_argument("--bank", default="content/bank")
    ap.add_argument("--out", default="qa/benchmark/stress/items.jsonl")
    ap.add_argument("--per-stratum", type=int, default=150)
    a = ap.parse_args()
    rng = random.Random(SEED)
    scores = json.load(open(os.path.join(a.so762, "resource/scores.json")))
    wavs = dict(line.split() for line in open(os.path.join(a.so762, "test/wav.scp")))
    test = sorted(wavs)
    wrong, right = [], []
    for utt in test:
        for i, w in enumerate(scores[utt]["words"]):
            n = syllables(w["phones"])
            if n < 2 or primary(w["phones"]) is None:
                continue
            row = (utt, i, w["text"], w["phones"], n)
            (wrong if w["stress"] == 5 else right).append(row)
    n_multi = sum(1 for r in wrong if r[4] >= 3)
    need = a.per_stratum - len(wrong)
    want3 = round(need * n_multi / max(len(wrong), 1))
    r3 = [r for r in right if r[4] >= 3]
    r2 = [r for r in right if r[4] == 2]
    picked = wrong + rng.sample(r3, min(want3, len(r3))) + rng.sample(r2, need - min(want3, len(r3)))
    picked.sort()
    items = []
    for k, (utt, i, text, phones, n) in enumerate(picked):
        items.append({
            "id": f"stress-v0-{k:04d}",
            "benchmark_version": "stress-v0",
            "stratum": "so762-test",
            "source": {"corpus": "speechocean762", "utterance_id": utt, "word_index": i, "licence": "CC-BY-4.0"},
            "l1": "mandarin",
            "word": text.lower(),
            "phones": phones,
            "syllable_count": n,
            "expected_syllable": primary(phones),
            "audio": {"status": "available", "path": wavs[utt]},
            "annotation": {"status": "pending"},
        })
    bank = []
    for line in open(os.path.join(a.bank, "words.jsonl")):
        d = json.loads(line)
        phones = d["phones"]["us"].split()
        n = syllables(phones)
        if n >= 2 and primary(phones) is not None:
            bank.append((d["content_id"], d["text"], phones, n))
    bank.sort()
    b2 = [b for b in bank if b[3] == 2]
    b3 = [b for b in bank if b[3] >= 3]
    half = a.per_stratum // 2
    chosen = rng.sample(b3, min(half, len(b3)))
    chosen += rng.sample(b2, min(a.per_stratum - len(chosen), len(b2)))
    chosen.sort()
    for cid, text, phones, n in chosen:
        items.append({
            "id": f"stress-v0-{len(items):04d}",
            "benchmark_version": "stress-v0",
            "stratum": "bank",
            "source": {"corpus": "clearspeak-bank", "content_id": cid},
            "l1": "any",
            "word": text,
            "phones": phones,
            "syllable_count": n,
            "expected_syllable": primary(phones),
            "audio": {"status": "to-record"},
            "annotation": {"status": "pending"},
        })
    with open(a.out, "w") as f:
        for it in items:
            f.write(json.dumps(it) + "\n")
    print(f"wrote {len(items)} items to {a.out}: {len(picked)} so762-test ({len(wrong)} expert-misplaced), {len(chosen)} bank")


if __name__ == "__main__":
    main()
