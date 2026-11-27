"""Map espeak-style IPA phone labels (output of the facebook *-espeak-cv-ft models)
onto the 39 CMU ARPAbet phones in content/phonemes.json. Unmapped labels return None
and are counted separately so we can see how much the mapping loses."""

ARPABET = {
    "AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH",
    "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH",
    "UH", "UW", "V", "W", "Y", "Z", "ZH",
}

IPA_TO_ARPA = {
    "ɑ": "AA", "ɑː": "AA", "ɒ": "AA", "a": "AA", "æ": "AE", "ʌ": "AH", "ə": "AH", "ɐ": "AH",
    "ɔ": "AO", "ɔː": "AO", "aʊ": "AW", "aɪ": "AY", "ɛ": "EH", "e": "EH", "ɝ": "ER", "ɚ": "ER",
    "ɜː": "ER", "ɜ": "ER", "eɪ": "EY", "ɪ": "IH", "ᵻ": "IH", "i": "IY", "iː": "IY", "oʊ": "OW",
    "əʊ": "OW", "o": "OW", "ɔɪ": "OY", "ʊ": "UH", "u": "UW", "uː": "UW",
    "b": "B", "tʃ": "CH", "d": "D", "ð": "DH", "f": "F", "ɡ": "G", "g": "G", "h": "HH",
    "dʒ": "JH", "k": "K", "l": "L", "ɫ": "L", "m": "M", "n": "N", "ŋ": "NG", "p": "P",
    "ɹ": "R", "r": "R", "ɾ": "T", "s": "S", "ʃ": "SH", "t": "T", "θ": "TH", "v": "V",
    "w": "W", "j": "Y", "z": "Z", "ʒ": "ZH",
}


# Single espeak tokens that stand for an English phone sequence.
MULTI = {
    "ɑːɹ": ["AA", "R"], "ɔːɹ": ["AO", "R"], "oːɹ": ["AO", "R"], "ɛɹ": ["EH", "R"], "ɪɹ": ["IH", "R"],
    "ʊɹ": ["UH", "R"], "aɪɚ": ["AY", "ER"], "aɪə": ["AY", "AH"], "əl": ["AH", "L"], "l̩": ["AH", "L"],
    "n̩": ["AH", "N"], "iə": ["IY", "AH"], "ʊə": ["UH", "AH"], "eə": ["EH", "AH"], "oɪ": ["OY"],
    "ʔ": ["T"],
}
NON_ENGLISH = "X"  # any label outside English: always counts as a mismatch, never silently dropped


def to_arpabet_seq(label: str):
    """Return the ARPAbet sequence for one model label; a label with no English mapping
    returns [NON_ENGLISH] so it still counts as a substitution in PER and MDD."""
    clean = label.strip().replace("ˈ", "").replace("ˌ", "")
    if clean in MULTI:
        return MULTI[clean]
    one = to_arpabet(clean)
    return [one] if one else [NON_ENGLISH]


def to_arpabet(label: str):
    """Return the ARPAbet symbol for one IPA label, or None if it has no mapping."""
    label = label.strip().replace("ˈ", "").replace("ˌ", "")
    return IPA_TO_ARPA.get(label) or IPA_TO_ARPA.get(label.rstrip("ː"))


def strip_stress(arpa: str) -> str:
    return arpa.rstrip("012")


if __name__ == "__main__":
    assert set(IPA_TO_ARPA.values()) <= ARPABET
    missing = ARPABET - set(IPA_TO_ARPA.values())
    assert not missing, missing
    assert all(set(v) <= ARPABET for v in MULTI.values())
    assert to_arpabet_seq("ɔːɹ") == ["AO", "R"] and to_arpabet_seq("ʁ") == ["X"]
    print(f"ok: {len(IPA_TO_ARPA)} IPA labels -> {len(ARPABET)} ARPAbet phones")
