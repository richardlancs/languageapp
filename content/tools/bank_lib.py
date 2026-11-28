"""Shared helpers for the bank build: CMUdict loading and the UK derivation rules.

CMUdict (BSD-2-Clause, https://github.com/cmusphinx/cmudict) supplies US phones.
UK (RP) forms are derived by the rules in content/lexicon.md and are always
flagged needs_review (Britfone is not downloaded yet).
"""
import os
import re

VOWELS = set("AA AE AH AO AW AY EH ER EY IH IY OW OY UH UW".split())
DEFAULT_CMUDICT = os.path.join(os.environ.get("CLEARSPEAK_ML_DIR", "ml"), "data", "cmudict.dict")


def base(tok):
    return re.sub(r"[012]$", "", tok)


def is_vowel(tok):
    return base(tok) in VOWELS


def load_cmudict(path=None):
    """word -> list of phone lists (all variants, file order)."""
    path = path or os.environ.get("CMUDICT", DEFAULT_CMUDICT)
    d = {}
    with open(path, encoding="utf8") as f:
        for line in f:
            line = line.split("#", 1)[0].rstrip()
            if not line or line.startswith(";;;"):
                continue
            w, *ph = line.split()
            w = re.sub(r"\(\d+\)$", "", w)
            d.setdefault(w, []).append(ph)
    return d


# Curated lists from content/lexicon.md ("BATH words", "yod words").
BATH = set("""bath path pass class glass grass last fast past ask task mask answer after afternoon
master plant dance chance France castle can't half laugh example branch demand command""".split())
YOD = set("tune tube tuesday due duty during new news student tutor stupid nephew avenue".split())


def uk_variant(word, us):
    """Derive an RP phone list from a US phone list. Returns (phones, changed)."""
    n = len(us)
    # centring diphthongs / rhotic vowels, working on the US list so we can see the dropped R
    res = []
    i = 0
    while i < n:
        t = us[i]
        b = base(t)
        nxt = us[i + 1] if i + 1 < n else None
        nn = us[i + 2] if i + 2 < n else None
        pre_r = nxt is not None and base(nxt) == "R" and (nn is None or not is_vowel(nn))
        stress = t[-1] if t[-1] in "012" else "1"
        if b in ("IY", "IH") and pre_r:
            res += [f"IH{stress}", "AH0"]
            i += 2
            continue
        if b in ("EH", "EY") and pre_r:
            res += [f"EH{stress}", "AH0"]
            i += 2
            continue
        if b in ("UH", "UW") and pre_r:
            res += [f"UH{stress}", "AH0"]
            i += 2
            continue
        if b in ("AW", "AY") and nxt and base(nxt) == "ER" and nn is None:
            res += [t, "AH0"]
            i += 2
            continue
        if b == "AA" and pre_r:
            res.append(t)
            i += 2
            continue
        if b == "AO" and pre_r:
            res.append(t)
            i += 2
            continue
        if b == "ER":
            res.append("AH0" if stress == "0" else f"ER{stress}")
            i += 1
            continue
        if b == "R" and res and is_vowel(res[-1]) and (nxt is None or not is_vowel(nxt)):
            i += 1
            continue
        res.append(t)
        i += 1
    if word in BATH:
        res = [("AA" + t[2:]) if base(t) == "AE" else t for t in res]
    if word in YOD:
        r2 = []
        for j, t in enumerate(res):
            if base(t) == "UW" and r2 and base(r2[-1]) in ("T", "D", "N") and t.endswith("1"):
                r2.append("Y")
            r2.append(t)
        res = r2
    return res, res != us
