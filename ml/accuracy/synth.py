"""Kokoro synthesis from ARPAbet phone strings (PA-EVAL-1).

The Rust `clearspeak-tts` crate only takes text, so a phone string with L1-typical
substitutions cannot go through it without editing that crate. This module drives the
Kokoro ONNX model directly. The ARPAbet to Kokoro (misaki, US) mapping below is a port of
`crates/tts/src/g2p.rs` (`to_kokoro`, `vowel`, `consonant`, `VOCAB`); keep them in step.
"""
from __future__ import annotations

import os
import re
import wave
from pathlib import Path

import numpy as np

MODELS = Path(os.environ.get("KOKORO_DIR", Path.home() / "clearspeak-models" / "kokoro"))
SR = 24_000

VOCAB = {
    ';': 1, ':': 2, ',': 3, '.': 4, '!': 5, '?': 6, '—': 9, '…': 10, '"': 11, '(': 12, ')': 13,
    '“': 14, '”': 15, ' ': 16, '̃': 17, 'ʣ': 18, 'ʥ': 19, 'ʦ': 20, 'ʨ': 21, 'ᵝ': 22, 'ꭧ': 23,
    'A': 24, 'I': 25, 'O': 31, 'Q': 33, 'S': 35, 'T': 36, 'W': 39, 'Y': 41, 'ᵊ': 42, 'a': 43,
    'b': 44, 'c': 45, 'd': 46, 'e': 47, 'f': 48, 'h': 50, 'i': 51, 'j': 52, 'k': 53, 'l': 54,
    'm': 55, 'n': 56, 'o': 57, 'p': 58, 'q': 59, 'r': 60, 's': 61, 't': 62, 'u': 63, 'v': 64,
    'w': 65, 'x': 66, 'y': 67, 'z': 68, 'ɑ': 69, 'ɐ': 70, 'ɒ': 71, 'æ': 72, 'β': 75, 'ɔ': 76,
    'ɕ': 77, 'ç': 78, 'ɖ': 80, 'ð': 81, 'ʤ': 82, 'ə': 83, 'ɚ': 85, 'ɛ': 86, 'ɜ': 87, 'ɟ': 90,
    'ɡ': 92, 'ɥ': 99, 'ɨ': 101, 'ɪ': 102, 'ʝ': 103, 'ɯ': 110, 'ɰ': 111, 'ŋ': 112, 'ɳ': 113,
    'ɲ': 114, 'ɴ': 115, 'ø': 116, 'ɸ': 118, 'θ': 119, 'œ': 120, 'ɹ': 123, 'ɾ': 125, 'ɻ': 126,
    'ʁ': 128, 'ɽ': 129, 'ʂ': 130, 'ʃ': 131, 'ʈ': 132, 'ʧ': 133, 'ʊ': 135, 'ʋ': 136, 'ʌ': 138,
    'ɣ': 139, 'ɤ': 140, 'χ': 142, 'ʎ': 143, 'ʒ': 147, 'ʔ': 148, 'ˈ': 156, 'ˌ': 157, 'ː': 158,
    'ʰ': 162, 'ʲ': 164, '↓': 169, '→': 171, '↗': 172, '↘': 173, 'ᵻ': 177,
}

VOWELS = {"AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW"}
CONSONANTS = {
    "B": "b", "CH": "ʧ", "D": "d", "DH": "ð", "F": "f", "G": "ɡ", "HH": "h", "JH": "ʤ", "K": "k",
    "L": "l", "M": "m", "N": "n", "NG": "ŋ", "P": "p", "R": "ɹ", "S": "s", "SH": "ʃ", "T": "t",
    "TH": "θ", "V": "v", "W": "w", "Y": "j", "Z": "z", "ZH": "ʒ",
}
# US vowels: (unstressed-or-default, stressed override)
US_VOWEL = {
    "AA": ("ɑ", "ɑ"), "AE": ("æ", "æ"), "AH": ("ə", "ʌ"), "AO": ("ɔ", "ɔ"), "AW": ("W", "W"),
    "AY": ("I", "I"), "EH": ("ɛ", "ɛ"), "ER": ("əɹ", "ɜɹ"), "EY": ("A", "A"), "IH": ("ɪ", "ɪ"),
    "IY": ("i", "i"), "OW": ("O", "O"), "OY": ("Y", "Y"), "UH": ("ʊ", "ʊ"), "UW": ("u", "u"),
}


def split_stress(p: str) -> tuple[str, int | None]:
    m = re.fullmatch(r"([A-Z]+)([012])?", p)
    if not m:
        raise ValueError(f"bad phone {p!r}")
    return m.group(1), (int(m.group(2)) if m.group(2) is not None else None)


def phone_to_kokoro(p: str) -> str:
    base, stress = split_stress(p)
    if base in CONSONANTS:
        return CONSONANTS[base]
    if base in VOWELS:
        stressed = stress in (1, 2)
        mark = "ˈ" if stress == 1 else "ˌ" if stress == 2 else ""
        return mark + US_VOWEL[base][1 if stressed else 0]
    raise ValueError(f"unknown phone {p!r}")


def words_to_kokoro(words: list[list[str]], end: str = ".") -> str:
    return " ".join("".join(phone_to_kokoro(p) for p in w) for w in words if w) + end


def tokenize(s: str) -> list[int]:
    return [VOCAB[c] for c in s if c in VOCAB]


def trim_silence(a: np.ndarray) -> np.ndarray:
    frame = 240
    if len(a) < frame * 3:
        return a
    n = (len(a) + frame - 1) // frame
    rms = np.array([np.sqrt(np.mean(a[i * frame:(i + 1) * frame] ** 2)) for i in range(n)])
    peak = rms.max()
    if peak <= 0:
        return a[:0]
    idx = np.nonzero(rms > peak * 0.01)[0]
    first, last = idx[0], idx[-1]
    return a[max(first - 3, 0) * frame:min((last + 4) * frame, len(a))]


class Kokoro:
    def __init__(self, threads: int = 4):
        import onnxruntime as ort

        so = ort.SessionOptions()
        so.intra_op_num_threads = threads
        self.sess = ort.InferenceSession(str(MODELS / "kokoro-v1.0.onnx"), so, providers=["CPUExecutionProvider"])
        self.voices = np.load(MODELS / "voices-v1.0.bin", allow_pickle=False)

    def say(self, phonemes: str, voice: str, speed: float = 1.0) -> np.ndarray:
        """24 kHz float32 audio for a Kokoro phoneme string (at most 510 tokens)."""
        toks = tokenize(phonemes)[:510]
        if not toks:
            raise ValueError("no tokens")
        style = self.voices[voice][len(toks) - 1]  # (1, 256)
        ids = np.array([[0, *toks, 0]], dtype=np.int64)
        out = self.sess.run(None, {"tokens": ids, "style": style.astype(np.float32),
                                   "speed": np.array([speed], dtype=np.float32)})[0]
        return trim_silence(np.asarray(out, dtype=np.float32).reshape(-1))


def to_16k(a24: np.ndarray) -> np.ndarray:
    from scipy.signal import resample_poly

    return resample_poly(a24, 2, 3).astype(np.float32)


def write_wav16(path: Path, a: np.ndarray) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    pcm = (np.clip(a, -1, 1) * 32767).astype("<i2")
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(16_000)
        w.writeframes(pcm.tobytes())
