#!/usr/bin/env python3
"""Generate reference audio (P1-CON-2) for every item in content/bank/*.jsonl (pairs, words, phrases, sentences, perception), US and UK.

    python3 ml/tts/generate.py [--backend say|kokoro] [--bank content/bank] [--out ml/tts/out]
                               [--limit N] [--jobs 4] [--force] [--slow]

Backends (pluggable, see BACKENDS):
  say     macOS `say` (Samantha en_US, Daniel en_GB). DEV-ONLY PLACEHOLDER. Apple's voices are not licensed for
          redistribution, so every manifest entry carries placeholder_not_for_release=true. Needs ffmpeg.
  kokoro  Kokoro-82M (Apache-2.0), voices af_* (US) and bf_* (UK). Code path is implemented but NOT exercised:
          it needs `pip install kokoro soundfile` and a model download, which has not been approved yet.
          Select with --backend kokoro (voices via KOKORO_VOICE_US / KOKORO_VOICE_UK, defaults af_heart / bf_emma).

Output: <out>/<accent>/<content_id>.wav (16 kHz, mono, 16-bit PCM WAV) and <out>/manifest.json.
Why WAV: reference clips are 1-5 s, so a 16 kHz mono PCM file is about 32 KB/s and the whole bank is under
100 MB; WAV needs no decoder in the browser or in the scorer. A 24 kHz Opus variant can be added later if
egress cost matters. The audio is gitignored and never committed.

Manifest entry fields mirror the item_audio table: content_id, item_id, accent, voice, storage_key, mime_type,
duration_ms, sample_rate_hz, source ('tts'), plus backend, file, text_sha1 and placeholder_not_for_release.
"""
import argparse
import concurrent.futures as cf
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
SAMPLE_RATE = 16000
LICENCE = {"macos-say": "Apple (dev-only placeholder, not redistributable)", "kokoro-82m": "Apache-2.0"}


def spoken_text(item):
    """Text sent to the synthesiser. Minimal pairs are read as two separate words with a pause between."""
    if item["kind"] == "minimal_pair":
        a, b = item.get("tts_text") or item["pair"]["words"]  # stress pairs carry context ("a record" / "to record")
        return f"{a}. ... {b}."
    return item["text"]  # perception items play the answer word, which is their text


def to_wav16k(src, dst):
    """Convert any audio file to 16 kHz mono 16-bit PCM WAV, trimming leading/trailing silence."""
    flt = "silenceremove=start_periods=1:start_threshold=-50dB,areverse,silenceremove=start_periods=1:start_threshold=-50dB,areverse"
    cmd = ["ffmpeg", "-v", "error", "-y", "-i", src, "-af", flt, "-ar", str(SAMPLE_RATE), "-ac", "1", "-c:a", "pcm_s16le", dst]
    subprocess.run(cmd, check=True)


def wav_duration_ms(path):
    with wave.open(path, "rb") as w:
        return round(1000 * w.getnframes() / w.getframerate()), w.getframerate()


class SayBackend:
    name = "macos-say"
    placeholder = True
    voices = {"us": "Samantha", "uk": "Daniel"}

    def __init__(self, slow=False):
        if not shutil.which("say") or not shutil.which("ffmpeg"):
            sys.exit("the say backend needs macOS `say` and ffmpeg on PATH")
        self.rate = 110 if slow else 170  # words per minute (say's default is about 175)

    def voice_label(self, accent):
        return f"say:{self.voices[accent]}"

    def synth(self, text, accent, dst):
        with tempfile.TemporaryDirectory() as td:
            tmp = os.path.join(td, "a.aiff")
            subprocess.run(["say", "-v", self.voices[accent], "-r", str(self.rate), "-o", tmp, "--", text], check=True)
            to_wav16k(tmp, dst)


class KokoroBackend:
    """Kokoro-82M (Apache-2.0) through the `kokoro-onnx` package (needs Python <= 3.12: see ml/tts/requirements-kokoro.txt).

    Model files: KOKORO_MODEL (kokoro-v1.0.onnx) and KOKORO_VOICES (voices-v1.0.bin), default
    ~/clearspeak-models/kokoro/. Voices: KOKORO_VOICE_US (default af_heart, any af_*/am_*), KOKORO_VOICE_UK (default
    bf_emma, any bf_*/bm_*).
    """

    name = "kokoro-82m"
    placeholder = False
    out_subdir = "kokoro"  # clips go to <out>/kokoro/<accent>/ so they never overwrite the `say` placeholders

    def __init__(self, slow=False):
        try:
            from kokoro_onnx import Kokoro  # type: ignore
            import soundfile  # noqa: F401
        except ImportError as e:
            sys.exit(f"kokoro backend needs `pip install kokoro-onnx soundfile` on Python 3.12 ({e})")
        d = os.path.expanduser("~/clearspeak-models/kokoro")
        import onnxruntime as ort

        opts = ort.SessionOptions()
        opts.intra_op_num_threads = int(os.environ.get("KOKORO_THREADS", "2"))  # a shared dev machine: do not grab every core
        sess = ort.InferenceSession(os.environ.get("KOKORO_MODEL", f"{d}/kokoro-v1.0.onnx"), sess_options=opts, providers=["CPUExecutionProvider"])
        self.k = Kokoro.from_session(sess, os.environ.get("KOKORO_VOICES", f"{d}/voices-v1.0.bin"))
        self.voices = {"us": os.environ.get("KOKORO_VOICE_US", "af_heart"), "uk": os.environ.get("KOKORO_VOICE_UK", "bf_emma")}
        self.lang = {"us": "en-us", "uk": "en-gb"}
        self.speed = 0.7 if slow else 1.0

    def voice_label(self, accent):
        return f"kokoro:{self.voices[accent]}"

    def synth(self, text, accent, dst):
        import soundfile as sf

        samples, sr = self.k.create(text, voice=self.voices[accent], speed=self.speed, lang=self.lang[accent])
        with tempfile.TemporaryDirectory() as td:
            tmp = os.path.join(td, "a.wav")
            sf.write(tmp, samples, sr)
            to_wav16k(tmp, dst)


BACKENDS = {"say": SayBackend, "kokoro": KokoroBackend}


def load_items(bank):
    items = []
    for f in ("minimal_pairs.jsonl", "words.jsonl", "sentences.jsonl", "phrases.jsonl", "perception.jsonl"):
        with open(os.path.join(bank, f), encoding="utf8") as fh:
            items += [json.loads(l) for l in fh if l.strip()]
    return items


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--backend", choices=BACKENDS, default="say")
    ap.add_argument("--bank", default=os.path.join(ROOT, "content", "bank"))
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    ap.add_argument("--limit", type=int, default=0, help="only the first N items (testing)")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--force", action="store_true", help="regenerate even if the file and text hash match")
    ap.add_argument("--slow", action="store_true", help="slow variant: voice label gets a -slow suffix and files go to <accent>-slow/")
    args = ap.parse_args()

    backend = BACKENDS[args.backend](slow=args.slow)
    items = load_items(args.bank)
    if args.limit:
        items = items[: args.limit]
    suffix = "-slow" if args.slow else ""
    mname = "manifest" + ("" if args.backend == "say" else "-" + args.backend) + ("-slow" if args.slow else "") + ".json"
    man_path = os.path.join(args.out, mname)
    old = {}
    if os.path.exists(man_path):
        for e in json.load(open(man_path)).get("entries", []):
            old[(e["content_id"], e["accent"])] = e

    def work(item, accent):
        text = spoken_text(item)
        sha = hashlib.sha1(f"{backend.name}|{backend.voice_label(accent)}|{args.slow}|{text}".encode()).hexdigest()
        sub = getattr(backend, "out_subdir", "")
        rel = os.path.join(sub, f"{accent}{suffix}", f"{item['content_id']}.wav")
        dst = os.path.join(args.out, rel)
        # The backend is part of the key so a later voice swap cannot collide with item_audio.storage_key (UNIQUE).
        skey = f"ref/{accent}{suffix}/{backend.name}/{item['content_id']}.wav"
        prev = old.get((item["content_id"], accent))
        if prev and prev["text_sha1"] == sha and os.path.exists(dst) and not args.force:
            return dict(prev, storage_key=skey)
        if not prev and os.path.exists(dst) and not args.force:
            # A run that was interrupted before it wrote the manifest leaves finished clips behind. The file name is the
            # content ID, which is derived from the item text, so a clip that decodes is adopted instead of regenerated.
            try:
                dur, sr = wav_duration_ms(dst)
            except (wave.Error, EOFError):
                dur = 0
            if dur > 0:
                voice = backend.voice_label(accent) + suffix
                return {
                    "content_id": item["content_id"], "item_id": item["id"], "accent": accent, "voice": voice,
                    "file": rel, "storage_key": skey, "mime_type": "audio/wav",
                    "duration_ms": dur, "sample_rate_hz": sr, "source": "tts", "backend": backend.name,
                    "text": text, "text_sha1": sha, "placeholder_not_for_release": backend.placeholder,
                    "listener_qa_pending": True, "licence": LICENCE[backend.name],
                }
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        backend.synth(text, accent, dst)
        dur, sr = wav_duration_ms(dst)
        if dur <= 0:
            raise RuntimeError(f"empty audio for {item['content_id']} {accent}")
        voice = backend.voice_label(accent) + suffix
        return {
            "content_id": item["content_id"], "item_id": item["id"], "accent": accent, "voice": voice,
            "file": rel, "storage_key": skey, "mime_type": "audio/wav",
            "duration_ms": dur, "sample_rate_hz": sr, "source": "tts", "backend": backend.name,
            "text": text, "text_sha1": sha, "placeholder_not_for_release": backend.placeholder,
            "listener_qa_pending": True, "licence": LICENCE[backend.name],
        }

    t0 = time.time()
    jobs = [(it, a) for it in items for a in ("us", "uk")]
    with cf.ThreadPoolExecutor(args.jobs) as ex:
        entries = list(ex.map(lambda j: work(*j), jobs))
    os.makedirs(args.out, exist_ok=True)
    manifest = {
        "format": {"container": "wav", "codec": "pcm_s16le", "sample_rate_hz": SAMPLE_RATE, "channels": 1},
        "backend": backend.name, "placeholder_not_for_release": backend.placeholder,
        "licence": "dev-only (Apple)" if backend.placeholder else "Apache-2.0 (Kokoro-82M)",
        "listener_qa_pending": True,
        "licence_note": "macOS say voices are a dev-only placeholder and must not ship; Kokoro-82M is Apache-2.0." if backend.placeholder else "Kokoro-82M, Apache-2.0.",
        "qa": "Not QA'd: a listener must approve every clip before release (item_audio.qa_status stays 'pending').",
        "entries": sorted(entries, key=lambda e: (e["content_id"], e["accent"])),
    }
    with open(man_path, "w", encoding="utf8") as f:
        json.dump(manifest, f, indent=1, ensure_ascii=False)
    total = sum(e["duration_ms"] for e in entries) / 1000
    print(f"{len(entries)} clips, {total:.0f} s of audio, {time.time() - t0:.0f} s -> {man_path}")


if __name__ == "__main__":
    main()
