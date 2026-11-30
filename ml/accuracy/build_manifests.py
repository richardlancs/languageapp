#!/usr/bin/env python
"""Build the PA-EVAL-1 accent-ladder manifests (and the synthetic audio) -- see qa/accuracy/README.md.

    ml/.venv312/bin/python ml/accuracy/build_manifests.py [--only so762,libri,synth,neg] [--freeze]

Audio goes to $CLEARSPEAK_ACCURACY_DIR (default ~/clearspeak-data/accuracy), never to git. The
manifests (jsonl, one clip per line, sha256 of every wav) go to qa/accuracy/manifests/.
`--freeze` writes qa/accuracy/manifests/FROZEN.sha256; a Rust test fails if a manifest changes after.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import random
import re
import sys
from pathlib import Path

import numpy as np
import yaml

sys.path.insert(0, str(Path(__file__).parent))
import synth  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "qa/accuracy/manifests"
DATA = Path(os.environ.get("CLEARSPEAK_ACCURACY_DIR", Path.home() / "clearspeak-data/accuracy"))
ML_DATA = Path(os.environ.get("CLEARSPEAK_PHASE0_DATA", Path.home() / "languageapp-phase0-speech-ai/ml/data"))
SO762 = ML_DATA / "speechocean762"
LIBRI = ML_DATA / "LibriSpeech/test-clean"

# American voices only: the ARPAbet -> Kokoro mapping is the US one.
DEV_VOICES = ["af_heart", "am_adam", "af_nicole"]
TEST_VOICES = ["af_bella", "am_michael", "af_sarah"]
VOICES = DEV_VOICES + TEST_VOICES
L1S = ["hi", "ja", "ko", "vi", "yue", "zh"]
RATES = [0.10, 0.30, 0.60]
N_ITEMS_PER_L1 = 12
N_NATIVE_ITEMS = 60
N_NEG_ITEMS = 16
SO762_PER_SPEAKER = 8
LIBRI_N = 200
LIBRI_MAX_S = 10.0


def sha_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def hkey(*parts) -> int:
    return int(hashlib.sha256("|".join(map(str, parts)).encode()).hexdigest()[:12], 16)


def base(p: str) -> str:
    return p.rstrip("012")


def is_v(p: str) -> bool:
    return base(p) in synth.VOWELS


def write_jsonl(name: str, rows: list[dict]) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    with open(OUT / name, "w") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    print(f"{name}: {len(rows)} clips", flush=True)


# ---------------------------------------------------------------- bank items
def bank_items() -> list[dict]:
    items = []
    for line in open(REPO / "content/bank/sentences.jsonl"):
        r = json.loads(line)
        n = len(r["words"])
        if 5 <= n <= 10 and all(w.get("us") for w in r["words"]):
            items.append({
                "item": r["content_id"], "text": r["text"],
                "words": [{"text": w["word"], "phones": w["us"].split()} for w in r["words"]],
            })
    items.sort(key=lambda i: hkey("item", i["item"]))
    return items


def item_half(item_id: str) -> str:
    return "dev" if hkey("half", item_id) % 2 == 0 else "test"


# ------------------------------------------------------------ L1 error rules
def load_profile(l1: str) -> dict:
    d = yaml.safe_load(open(REPO / f"content/l1_profiles/{l1}.yaml"))
    valid = synth.VOWELS | set(synth.CONSONANTS)
    subs = [(s["target"], [r for r in s["replacements"] if r in valid], s.get("context", "any"))
            for s in d.get("substitutions", []) if s["target"] in valid]
    dels = [(s["target"], s.get("context", "any")) for s in d.get("deletions", []) if s["target"] in valid]
    ins = [(s["type"], [p for p in s["inserted"] if p in valid], s.get("context", "any"))
           for s in d.get("insertions", []) if s.get("inserted")]
    return {"subs": [s for s in subs if s[1]], "dels": dels, "ins": [i for i in ins if i[1]]}


def ctx_ok(ctx: str, w: list[str], i: int) -> bool:
    p = w[i]
    nxt = w[i + 1] if i + 1 < len(w) else None
    prv = w[i - 1] if i > 0 else None
    if ctx == "any":
        return True
    if ctx == "onset":
        return nxt is not None and is_v(nxt) and not is_v(p)
    if ctx == "coda":
        return not is_v(p) and (nxt is None or not is_v(nxt)) and prv is not None
    if ctx == "word_initial":
        return i == 0
    if ctx == "word_final":
        return nxt is None
    if ctx == "cluster":
        return not is_v(p) and ((nxt is not None and not is_v(nxt)) or (prv is not None and not is_v(prv)))
    if ctx.startswith("before_"):
        return nxt is not None and base(nxt) == ctx[7:]
    return False  # unstressed etc.: not modelled


def eligible_edits(prof: dict, words: list[list[str]]) -> list[dict]:
    """One candidate edit per phone at most (first matching rule wins), in utterance order."""
    out = []
    flat = 0
    for wi, w in enumerate(words):
        for i, p in enumerate(w):
            b = base(p)
            edit = None
            for tgt, reps, ctx in prof["subs"]:
                if tgt == b and ctx_ok(ctx, w, i):
                    edit = {"kind": "sub", "choices": reps}
                    break
            if edit is None:
                for tgt, ctx in prof["dels"]:
                    if tgt == b and ctx_ok(ctx, w, i):
                        edit = {"kind": "del"}
                        break
            if edit is None:
                for typ, vs, ctx in prof["ins"]:
                    if ctx == "word_final" and i == len(w) - 1 and not is_v(p):
                        edit = {"kind": "ins_after", "choices": vs}
                    elif ctx in ("cluster", "onset_cluster") and i == 0 and len(w) > 1 and not is_v(p) and not is_v(w[1]):
                        edit = {"kind": "ins_after", "choices": vs}
                    elif ctx == "before_s_cluster" and i == 0 and b == "S" and len(w) > 1 and not is_v(w[1]):
                        edit = {"kind": "ins_before", "choices": vs}
                    if edit:
                        break
            if edit:
                out.append({"word": wi, "pos": i, "flat": flat, **edit})
            flat += 1
    return out


def apply_edits(words: list[list[str]], edits: list[dict], rng: random.Random) -> tuple[list[list[str]], list[dict]]:
    """Returns (spoken words, per target phone label)."""
    labels = [{"level": "native", "kind": "native"} for _ in sum(words, [])]
    by = {(e["word"], e["pos"]): e for e in edits}
    spoken = []
    for wi, w in enumerate(words):
        sw: list[str] = []
        flat0 = sum(len(x) for x in words[:wi])
        for i, p in enumerate(w):
            e = by.get((wi, i))
            lab = labels[flat0 + i]
            if e is None:
                sw.append(p)
            elif e["kind"] == "sub":
                new = rng.choice(e["choices"])
                sw.append(new + (p[len(base(p)):] if new in synth.VOWELS else ""))
                lab.update(level="wrong", kind=f"sub:{new}")
            elif e["kind"] == "del":
                lab.update(level="wrong", kind="del")
            elif e["kind"] == "ins_after":
                v = rng.choice(e["choices"])
                sw += [p, v + "0"]
                lab.update(level="accented", kind=f"ins_after:{v}")
            else:  # ins_before
                v = rng.choice(e["choices"])
                sw += [v + "0", p]
                lab.update(level="accented", kind=f"ins_before:{v}")
        spoken.append(sw)
    return spoken, labels


# ------------------------------------------------------------------- common
class Clip:
    """Synthesis helper: writes a wav under DATA and returns the manifest fields."""

    def __init__(self, dry: bool = False):
        self.dry = dry  # first pass: only collect synthesis jobs
        self.jobs: list[tuple[str, str, str]] = []

    def make(self, rel: str, words: list[list[str]], voice: str) -> dict:
        path = DATA / rel
        if not path.exists():
            if self.dry:
                self.jobs.append((rel, synth.words_to_kokoro(words), voice))
                return {"wav": f"data:{rel}", "sha256": "", "dur_s": 0}
            raise RuntimeError(f"missing {path}")
        return self.fields(rel, path)

    def raw(self, rel: str, a16: np.ndarray) -> dict:
        path = DATA / rel
        if not path.exists():
            synth.write_wav16(path, a16)
        return self.fields(rel, path)

    @staticmethod
    def fields(rel: str, path: Path) -> dict:
        import soundfile as sf

        return {"wav": f"data:{rel}", "sha256": sha_file(path), "dur_s": round(sf.info(str(path)).duration, 3)}


# ------------------------------------------------------------------- so762
def build_so762() -> list[dict]:
    scores = json.load(open(SO762 / "resource/scores.json"))
    utt2spk = dict(l.split() for l in open(SO762 / "test/utt2spk"))
    wav_of = dict(l.split() for l in open(SO762 / "test/wav.scp"))
    by_spk: dict[str, list[str]] = {}
    for u in wav_of:
        by_spk.setdefault(utt2spk[u], []).append(u)
    spk_acc = {s: float(np.mean([scores[u]["accuracy"] for u in us])) for s, us in by_spk.items()}
    order = sorted(spk_acc, key=lambda s: (spk_acc[s], s))
    n = len(order)
    q = {s: min(3, i * 4 // n) for i, s in enumerate(order)}  # 0 = lowest accuracy quartile
    strength = {0: "strong", 1: "moderate", 2: "moderate", 3: "mild"}
    # stratified halves: alternate within each quartile
    half = {}
    for qq in range(4):
        for k, s in enumerate(s for s in order if q[s] == qq):
            half[s] = "dev" if k % 2 == 0 else "test"
    rows = []
    for s in sorted(by_spk):
        us = sorted(by_spk[s], key=lambda u: hkey("so762", u))[:SO762_PER_SPEAKER]
        for u in sorted(us):
            sc = scores[u]
            words = [{"text": w["text"].lower(), "phones": w["phones"]} for w in sc["words"]]
            labels = []
            for w in sc["words"]:
                for a in w["phones-accuracy"]:
                    lvl = "native" if a >= 1.5 else "accented" if a >= 0.5 else "wrong"
                    labels.append({"level": lvl, "kind": "so762", "acc": round(float(a), 2)})
            wav = SO762 / wav_of[u]
            rows.append({
                "id": f"so762-{u}", "source": "so762", "half": half[s], "speaker": f"so762-{s}", "voice": None,
                "l1": "zh", "rung": strength[q[s]], "speaker_quartile": q[s], "speaker_accuracy": round(spk_acc[s], 3),
                "rate": None, "kind": "read", "expect": "matched", "text": sc["text"].lower(),
                "words": words, "labels": labels, "wav": f"so762:{wav_of[u]}", "sha256": sha_file(wav),
                "dur_s": None,
            })
    return rows


# ------------------------------------------------------------------- libri
CMUDICT = Path(os.environ.get("LEXICON_PATH", str(ML_DATA / "cmudict.dict")))


def split_words(text: str, phones: list[str]) -> list[dict] | None:
    """Split a clip's phones into its words with CMUdict (any pronunciation
    whose concatenation equals `phones`); None when no split matches."""
    lex: dict[str, list[list[str]]] = {}
    for line in open(CMUDICT):
        p = line.split()
        if p:
            w = re.sub(r"\(\d+\)$", "", p[0]).lower()
            lex.setdefault(w, []).append([re.sub(r"\d", "", x) for x in p[1:]])
    ws = text.split()

    def go(i: int, pos: int):
        if i == len(ws):
            return [] if pos == len(phones) else None
        for pr in lex.get(ws[i], []):
            if phones[pos:pos + len(pr)] == pr:
                rest = go(i + 1, pos + len(pr))
                if rest is not None:
                    return [{"text": ws[i], "phones": pr}] + rest
        return None

    return go(0, 0)


def build_libri(c: Clip) -> list[dict]:
    import soundfile as sf
    from scipy.signal import resample_poly  # noqa: F401  (already 16 kHz)

    rows_in = [json.loads(l) for l in open(ML_DATA / "libri_test_clean.jsonl")]
    cand = []
    for r in rows_in:
        p = (ML_DATA / "x" / r["wav"]).resolve() if not Path(r["wav"]).is_absolute() else Path(r["wav"])
        spk, ch, _ = r["id"].split("-")
        p = LIBRI / spk / ch / f"{r['id']}.flac"
        if p.exists() and sf.info(str(p)).duration <= LIBRI_MAX_S and 8 <= len(r["canonical"]) <= 140:
            cand.append((r, p))
    cand.sort(key=lambda t: hkey("libri", t[0]["id"]))
    cand = cand[:LIBRI_N]
    spks = sorted({r["speaker"] for r, _ in cand})
    half = {s: ("dev" if i % 2 == 0 else "test") for i, s in enumerate(spks)}
    rows = []
    for r, p in sorted(cand, key=lambda t: t[0]["id"]):
        a, sr = sf.read(str(p), dtype="float32")
        assert sr == 16000
        trans = (p.parent / f"{r['speaker']}-{p.parent.name}.trans.txt")
        text = ""
        if trans.exists():
            for l in open(trans):
                if l.startswith(r["id"] + " "):
                    text = l.split(" ", 1)[1].strip().lower()
        f = c.raw(f"libri/{r['id']}.wav", a)
        rows.append({
            "id": f"libri-{r['id']}", "source": "libri", "half": half[r["speaker"]], "speaker": f"libri-{r['speaker']}",
            "voice": None, "l1": "en", "rung": "native", "rate": None, "kind": "read", "expect": "matched",
            "text": text,
            # One entry per word (Phase 5A fix): a single "utterance" word made one
            # weak phone drag the whole clip's word score, which broke the
            # native-below-80 guard. Falls back to one word when no split matches.
            "words": split_words(text, r["canonical"]) or [{"text": "utterance", "phones": r["canonical"]}],
            "labels": [{"level": "native", "kind": "native"} for _ in r["canonical"]], **f,
        })
    return rows


# ------------------------------------------------------------------- synth
def build_synth(c: Clip, items: list[dict]) -> list[dict]:
    rows = []
    # native TTS (rate 0)
    for it in items[:N_NATIVE_ITEMS]:
        words = [w["phones"] for w in it["words"]]
        for v in VOICES:
            f = c.make(f"synth/native/{it['item']}_{v}.wav", words, v)
            rows.append({
                "id": f"synth-native-{it['item']}-{v}", "source": "synth", "half": "dev" if v in DEV_VOICES else "test",
                "speaker": f"voice-{v}", "voice": v, "l1": None, "rung": "native", "rate": 0.0, "kind": "native_tts",
                "item": it["item"], "item_half": item_half(it["item"]), "expect": "matched", "text": it["text"],
                "words": it["words"], "labels": [{"level": "native", "kind": "native"} for _ in sum(words, [])], **f,
            })
    # L1-typical substitutions
    for l1 in L1S:
        prof = load_profile(l1)
        chosen = []
        for it in items:
            words = [w["phones"] for w in it["words"]]
            if len(eligible_edits(prof, words)) >= 4:
                chosen.append(it)
            if len(chosen) == N_ITEMS_PER_L1:
                break
        for rate in RATES:
            for it in chosen:
                words = [w["phones"] for w in it["words"]]
                el = eligible_edits(prof, words)
                rng = random.Random(hkey("synth", l1, it["item"], rate))
                k = max(1, round(rate * len(el)))
                pick = sorted(rng.sample(range(len(el)), k))
                spoken, labels = apply_edits(words, [el[i] for i in pick], rng)
                for v in VOICES:
                    f = c.make(f"synth/{l1}/r{int(rate*100):02d}/{it['item']}_{v}.wav", spoken, v)
                    rows.append({
                        "id": f"synth-{l1}-r{int(rate*100):02d}-{it['item']}-{v}", "source": "synth",
                        "half": "dev" if v in DEV_VOICES else "test", "speaker": f"voice-{v}", "voice": v, "l1": l1,
                        "rung": "mild" if rate < 0.3 else "strong", "rate": rate, "kind": "l1_substitution",
                        "item": it["item"], "item_half": item_half(it["item"]), "expect": "matched", "text": it["text"],
                        "words": it["words"], "labels": labels,
                        "spoken": [" ".join(w) for w in spoken], **f,
                    })
        print(f"  synth {l1}: {len(chosen)} items", flush=True)
    return rows


# ---------------------------------------------------------------- negatives
def gibberish_words(rng: random.Random, n_words: int) -> list[list[str]]:
    cons = sorted(synth.CONSONANTS)
    vows = sorted(synth.VOWELS - {"ER"})
    out = []
    for _ in range(n_words):
        w = []
        for _ in range(rng.choice([1, 2, 2])):
            w += [rng.choice(cons), rng.choice(vows) + ("1" if not w else "0")]
            if rng.random() < 0.4:
                w.append(rng.choice(cons))
        out.append(w)
    return out


def pink_noise(rng: np.random.Generator, n: int, dbfs: float) -> np.ndarray:
    white = rng.standard_normal(n)
    f = np.fft.rfft(white)
    f /= np.sqrt(np.maximum(np.arange(len(f)), 1))
    x = np.fft.irfft(f, n)
    x = x / (np.sqrt(np.mean(x ** 2)) + 1e-9) * 10 ** (dbfs / 20)
    return x.astype(np.float32)


def build_negatives(c: Clip, items: list[dict]) -> list[dict]:
    rows = []
    tgt = items[N_NATIVE_ITEMS:N_NATIVE_ITEMS + N_NEG_ITEMS]
    for ti, it in enumerate(tgt):
        words = [w["phones"] for w in it["words"]]
        n = len(words)
        for vi, v in enumerate(VOICES):
            rng = random.Random(hkey("neg", it["item"], v))
            other_pool = [o for o in items if o["item"] != it["item"] and abs(len(o["words"]) - n) <= 2]
            other = rng.choice(other_pool)
            shuf = list(range(n))
            for _ in range(50):
                rng.shuffle(shuf)
                if shuf != list(range(n)):
                    break
            variants = {
                "wrong_sentence": ([w["phones"] for w in other["words"]], "off_target", other["text"]),
                "shuffled_words": ([words[i] for i in shuf], "off_target", " ".join(it["words"][i]["text"] for i in shuf)),
                "first_half": (words[: n // 2], "partial", " ".join(w["text"] for w in it["words"][: n // 2])),
                "gibberish": (gibberish_words(rng, n), "off_target", "(random phones)"),
            }
            for kind, (spoken, expect, said) in variants.items():
                f = c.make(f"neg/{kind}/{it['item']}_{v}.wav", spoken, v)
                rows.append({
                    "id": f"neg-{kind}-{it['item']}-{v}", "source": "neg", "half": "dev" if v in DEV_VOICES else "test",
                    "speaker": f"voice-{v}", "voice": v, "l1": None, "rung": "negative", "rate": None, "kind": kind,
                    "item": it["item"], "item_half": item_half(it["item"]), "expect": expect, "text": it["text"],
                    "said": said, "words": it["words"], "labels": None, **f,
                })
    # non-speech: voice slot is a variant number
    for kind in ["silence", "room_noise", "tones"]:
        for k in range(48):
            it = tgt[k % len(tgt)]
            rng = np.random.default_rng(hkey("nonspeech", kind, k) % (2 ** 32))
            dur = 2.0 + (k % 5) * 0.5
            n = int(16000 * dur)
            if kind == "silence":
                a = (rng.standard_normal(n) * 1e-5).astype(np.float32)
            elif kind == "room_noise":
                a = pink_noise(rng, n, -45 + (k % 4) * 6)
            else:
                t = np.arange(n) / 16000
                f0 = 110 * 2 ** (rng.integers(0, 12) / 12)
                a = sum(np.sin(2 * np.pi * f0 * m * t) / m for m in (1, 2, 3, 4)) * 0.05
                a = (a * (0.6 + 0.4 * np.sin(2 * np.pi * 2 * t))).astype(np.float32)
            f = c.raw(f"neg/{kind}/{k:02d}.wav", a)
            rows.append({
                "id": f"neg-{kind}-{k:02d}", "source": "neg", "half": "dev" if k % 2 == 0 else "test",
                "speaker": f"synthetic-{k}", "voice": None, "l1": None, "rung": "negative", "rate": None, "kind": kind,
                "item": it["item"], "item_half": item_half(it["item"]), "expect": "no_speech", "text": it["text"],
                "said": "", "words": it["words"], "labels": None, **f,
            })
    return rows


_TTS = None


def _init(threads: int) -> None:
    global _TTS
    _TTS = synth.Kokoro(threads=threads)


def _synth_job(job: tuple[str, str, str]) -> None:
    rel, phonemes, voice = job
    path = DATA / rel
    if not path.exists():
        tmp = path.with_suffix(".tmp.wav")
        synth.write_wav16(tmp, synth.to_16k(_TTS.say(phonemes, voice)))
        tmp.rename(path)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--workers", type=int, default=8)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--only", default="so762,libri,synth,neg")
    ap.add_argument("--freeze", action="store_true")
    a = ap.parse_args()
    only = set(a.only.split(","))
    items = bank_items()
    if only & {"synth", "neg"}:
        dry = Clip(dry=True)
        build_synth(dry, items)
        build_negatives(dry, items)
        jobs = sorted(set(dry.jobs))
        print(f"{len(jobs)} clips to synthesise with {a.workers} workers", flush=True)
        import multiprocessing as mp

        with mp.get_context("spawn").Pool(a.workers, initializer=_init, initargs=(a.threads,)) as pool:
            for i, _ in enumerate(pool.imap_unordered(_synth_job, jobs, chunksize=4)):
                if i % 100 == 0:
                    print(f"  synthesised {i}/{len(jobs)}", flush=True)
    c = Clip()
    if "so762" in only:
        write_jsonl("so762.jsonl", build_so762())
    if "libri" in only:
        write_jsonl("libri.jsonl", build_libri(c))
    if "synth" in only:
        write_jsonl("synth.jsonl", build_synth(c, items))
    if "neg" in only:
        write_jsonl("negatives.jsonl", build_negatives(c, items))
    if a.freeze:
        lines = []
        for p in sorted(OUT.glob("*.jsonl")):
            lines.append(f"{sha_file(p)}  {p.name}")
        (OUT / "FROZEN.sha256").write_text("\n".join(lines) + "\n")
        print("\n".join(lines))


if __name__ == "__main__":
    main()
