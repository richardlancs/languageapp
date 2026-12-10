"""Recording-condition variants of the accent-ladder TEST half (robustness check).

Takes the so762 and LibriSpeech rows of the frozen manifests whose `half` is
`--half` (default `test`; tune on `dev`, report on `test`), degrades each wav
under one recording condition, and writes `<out>/<cond>/<id>.wav` plus
`<out>/<cond>/manifest.jsonl`: the original rows with only `wav` (now
`data:<out name>/<cond>/<id>.wav`) and `sha256` changed,
so `scoring accuracy-eval --set <out>/<cond>/manifest.jsonl` scores them with
the same labels. `<out>/clean/manifest.jsonl` holds the same rows untouched,
as the reference. Everything is deterministic (fixed seeds, per-clip seed from
the clip id); `<out>/conditions.json` records each manifest's sha256 and the
parameters.

Conditions
  gain_m20, gain_m10   -20 / -10 dB.
  gain_p12_clip        +12 dB, hard clipped at full scale.
  noise_snr20/10/5     Additive noise at 20 / 10 / 5 dB SNR. SNR is against the
                       *active* speech level: RMS over the 20 ms frames within
                       30 dB of the loudest frame. Noise comes from the
                       negatives' `room_noise` clips (synthetic pink noise from
                       build_manifests.py, each normalised to unit RMS and
                       concatenated), read from a seeded offset and looped.
                       If the mix would clip, the whole mix is scaled down.
  phone_8k             Resample to 8 kHz, 4th-order Butterworth band-pass
                       300-3400 Hz (zero phase), back to 16 kHz.
  codec_low            Opus (libopus) at 16 kbps through ffmpeg, decoded back
                       to 16 kHz mono. Skipped with a note if ffmpeg/libopus is
                       missing.
  reverb               Convolution with a synthetic RIR: unit direct path plus
                       seeded Gaussian noise under an exponential envelope with
                       RT60 0.5 s (0.5 s long, -20 dB reverberant tail
                       relative to the direct path at t = 0+), output rescaled
                       to the input RMS (and down if it would clip).

Usage (Phase 0 venv; nothing is downloaded):
    $CLEARSPEAK_ML_DIR/.venv312/bin/python ml/accuracy/conditions.py \
        [--half test|dev] [--manifests qa/accuracy/manifests] \
        [--out ~/clearspeak-data/accuracy/conditions] [--only gain_m20,reverb]
    The default --out is <data>/conditions for --half test, <data>/conditions-dev for dev.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import zlib
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import butter, fftconvolve, resample_poly, sosfiltfilt

SR = 16000
ROOT = Path(__file__).resolve().parents[2]
SEED = 5762  # global seed; per-clip rng is default_rng([SEED, crc32(condition), crc32(id)])

CONDITIONS = [
    "gain_m20", "gain_m10", "gain_p12_clip",
    "noise_snr20", "noise_snr10", "noise_snr5",
    "phone_8k", "codec_low", "reverb",
]


def sha256_bytes(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def sha256_file(p: Path) -> str:
    return sha256_bytes(p.read_bytes())


def clip_rng(cond: str, clip_id: str) -> np.random.Generator:
    return np.random.default_rng([SEED, zlib.crc32(cond.encode()), zlib.crc32(clip_id.encode())])


def active_rms(x: np.ndarray, frame: int = 320, floor_db: float = 30.0) -> float:
    """RMS over 20 ms frames within `floor_db` of the loudest frame."""
    n = len(x) // frame
    if n == 0:
        return float(np.sqrt(np.mean(x ** 2)) + 1e-12)
    e = np.mean(x[: n * frame].reshape(n, frame) ** 2, axis=1)
    keep = e >= e.max() * 10 ** (-floor_db / 10)
    return float(np.sqrt(e[keep].mean()) + 1e-12)


def no_clip(y: np.ndarray) -> np.ndarray:
    peak = np.max(np.abs(y))
    return y / peak * 0.999 if peak >= 1.0 else y


def noise_bank(data_dir: Path) -> np.ndarray:
    files = sorted((data_dir / "neg" / "room_noise").glob("*.wav"))
    if not files:
        raise SystemExit(f"no room_noise clips under {data_dir / 'neg'}")
    parts = []
    for f in files:
        a, sr = sf.read(str(f), dtype="float64")
        assert sr == SR, f
        parts.append(a / (np.sqrt(np.mean(a ** 2)) + 1e-12))
    return np.concatenate(parts)


def add_noise(x, snr_db, bank, rng):
    start = int(rng.integers(0, len(bank)))
    idx = (start + np.arange(len(x))) % len(bank)
    n = bank[idx]
    n = n * active_rms(x) / np.sqrt(np.mean(n ** 2)) * 10 ** (-snr_db / 20)
    return no_clip(x + n)


_BP = butter(4, [300, 3400], btype="bandpass", fs=8000, output="sos")


def phone_8k(x):
    y = resample_poly(x, 1, 2)
    y = sosfiltfilt(_BP, y)
    return no_clip(resample_poly(y, 2, 1)[: len(x)])


def make_rir(rt60=0.5, length_s=0.5, seed=SEED):
    rng = np.random.default_rng([seed, 60])
    n = int(length_s * SR)
    t = np.arange(n) / SR
    env = np.exp(-6.9078 * t / rt60)  # -60 dB at t = rt60
    h = rng.standard_normal(n) * env * 0.1  # tail starts 20 dB under the direct path
    h[0] = 1.0
    return h


_RIR = make_rir()


def reverb(x):
    y = fftconvolve(x, _RIR)[: len(x)]
    y *= np.sqrt(np.mean(x ** 2)) / (np.sqrt(np.mean(y ** 2)) + 1e-12)
    return no_clip(y)


def have_libopus() -> bool:
    if not shutil.which("ffmpeg"):
        return False
    out = subprocess.run(["ffmpeg", "-hide_banner", "-encoders"], capture_output=True, text=True).stdout
    return "libopus" in out


def codec_low(x):
    with tempfile.TemporaryDirectory() as d:
        src, enc, dec = Path(d, "in.wav"), Path(d, "x.opus"), Path(d, "out.wav")
        sf.write(str(src), x, SR, subtype="PCM_16")
        common = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error", "-y"]
        subprocess.run(common + ["-i", str(src), "-c:a", "libopus", "-b:a", "16k",
                                 "-application", "voip", "-ac", "1", "-map_metadata", "-1",
                                 "-fflags", "+bitexact", str(enc)], check=True)
        subprocess.run(common + ["-i", str(enc), "-ar", str(SR), "-ac", "1",
                                 "-c:a", "pcm_s16le", "-fflags", "+bitexact", str(dec)], check=True)
        y, sr = sf.read(str(dec), dtype="float64")
        assert sr == SR
    if len(y) < len(x):
        y = np.pad(y, (0, len(x) - len(y)))
    return y[: len(x)]


def apply(cond, x, rng, bank):
    if cond == "gain_m20":
        return x * 10 ** (-20 / 20)
    if cond == "gain_m10":
        return x * 10 ** (-10 / 20)
    if cond == "gain_p12_clip":
        return np.clip(x * 10 ** (12 / 20), -1.0, 32767 / 32768)
    if cond.startswith("noise_snr"):
        return add_noise(x, float(cond.removeprefix("noise_snr")), bank, rng)
    if cond == "phone_8k":
        return phone_8k(x)
    if cond == "codec_low":
        return codec_low(x)
    if cond == "reverb":
        return reverb(x)
    raise ValueError(cond)


def resolve(wav: str, so762: Path, data: Path) -> Path:
    if wav.startswith("so762:"):
        return so762 / wav.removeprefix("so762:")
    if wav.startswith("data:"):
        return data / wav.removeprefix("data:")
    raise ValueError(wav)


def main():
    ml = Path(os.environ.get("CLEARSPEAK_ML_DIR", Path.home() / "languageapp-phase0-speech-ai/ml"))
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifests", default=str(ROOT / "qa/accuracy/manifests"))
    ap.add_argument("--data", default=os.environ.get("CLEARSPEAK_ACCURACY_DIR",
                                                     str(Path.home() / "clearspeak-data/accuracy")))
    ap.add_argument("--so762", default=os.environ.get("SO762_DIR", str(ml / "data/speechocean762")))
    ap.add_argument("--half", default="test", choices=["test", "dev"])
    ap.add_argument("--out", default=None, help="default: <data>/conditions (test) or <data>/conditions-dev")
    ap.add_argument("--only", default="", help="comma-separated subset of conditions")
    a = ap.parse_args()
    data, so762 = Path(a.data).expanduser(), Path(a.so762).expanduser()
    default_out = data / ("conditions" if a.half == "test" else f"conditions-{a.half}")
    out = Path(a.out).expanduser() if a.out else default_out
    if out.resolve().parent != data.resolve():
        raise SystemExit("--out must be a direct child of --data so `data:<out name>/...` paths resolve")
    conds = [c for c in a.only.split(",") if c] or CONDITIONS
    unknown = set(conds) - set(CONDITIONS)
    if unknown:
        raise SystemExit(f"unknown conditions {sorted(unknown)}")

    rows = []
    for name in ("so762.jsonl", "libri.jsonl"):
        for line in Path(a.manifests, name).read_text().splitlines():
            if line.strip():
                r = json.loads(line)
                if r["half"] == a.half:
                    rows.append(r)
    print(f"{len(rows)} {a.half}-half rows "
          f"({sum(r['source'] == 'so762' for r in rows)} so762, {sum(r['source'] == 'libri' for r in rows)} libri)")

    clean_dir = out / "clean"
    clean_dir.mkdir(parents=True, exist_ok=True)
    clean_manifest = clean_dir / "manifest.jsonl"
    clean_manifest.write_text("".join(json.dumps(r, sort_keys=True) + "\n" for r in rows))

    record_path = out / "conditions.json"
    record = json.loads(record_path.read_text()) if record_path.exists() else {}
    record.update({
        "seed": SEED, "rows": len(rows), "source_halves": [a.half],
        "source_manifests": {n: sha256_file(Path(a.manifests, n)) for n in ("so762.jsonl", "libri.jsonl")},
        "noise": "neg/room_noise/*.wav (synthetic pink noise from build_manifests.py), unit-RMS, concatenated",
        "snr_reference": "active speech RMS: 20 ms frames within 30 dB of the loudest frame",
        "rir": {"rt60_s": 0.5, "length_s": 0.5, "tail_vs_direct_db": -20, "sha256": sha256_bytes(_RIR.astype("<f8").tobytes())},
    })
    record.setdefault("manifests", {})["clean"] = sha256_file(clean_manifest)
    record.setdefault("skipped", {})

    bank = noise_bank(data)
    for cond in conds:
        if cond == "codec_low" and not have_libopus():
            record["skipped"][cond] = "ffmpeg with libopus not found"
            print(f"{cond}: SKIPPED (ffmpeg with libopus not found)")
            continue
        d = out / cond
        d.mkdir(parents=True, exist_ok=True)
        new_rows, clipped = [], 0
        for r in rows:
            x, sr = sf.read(str(resolve(r["wav"], so762, data)), dtype="float64")
            assert sr == SR and x.ndim == 1, r["id"]
            y = apply(cond, x, clip_rng(cond, r["id"]), bank)
            clipped += int(np.any(np.abs(y) >= 32767 / 32768))
            p = d / f"{r['id']}.wav"
            sf.write(str(p), y, SR, subtype="PCM_16")
            nr = dict(r)
            nr["wav"] = f"data:{out.name}/{cond}/{p.name}"
            nr["sha256"] = sha256_file(p)
            nr["condition"] = cond
            new_rows.append(nr)
        m = d / "manifest.jsonl"
        m.write_text("".join(json.dumps(r, sort_keys=True) + "\n" for r in new_rows))
        record["manifests"][cond] = sha256_file(m)
        record["skipped"].pop(cond, None)
        print(f"{cond}: {len(new_rows)} clips, {clipped} at full scale, manifest sha256 {record['manifests'][cond]}")
    record_path.write_text(json.dumps(record, indent=2, sort_keys=True) + "\n")
    print(f"wrote {record_path}")


if __name__ == "__main__":
    main()
