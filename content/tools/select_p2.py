#!/usr/bin/env python3
"""Phase 2 selection (P2-CON-1): extra minimal pairs, words and lexical-stress words.

Writes bank_src/pairs_p2.json, bank_src/words_p2.json and bank_src/stress_words.json. The Phase 1 selections
(pairs.json, words.json) are frozen: nothing here changes them, so item IDs stay stable. Candidates already
used in Phase 1 are excluded.

Needs: pip install wordfreq (build-time only), CMUdict (CMUDICT env var), macOS /usr/share/dict.
Deterministic: same inputs give the same output. The committed JSON is the reviewed result.
"""
import json
import os
import re
import sys
from collections import defaultdict

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bank_lib import base, is_vowel, load_cmudict  # noqa: E402
from select_candidates import BLOCK, LETTERS, STOP, load_dict_words, load_exclude  # noqa: E402
from wordfreq import zipf_frequency  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "bank_src")

# (skill, A, B, extra quota). Quotas are upper bounds: the candidate pool decides.
SUBS = [
    ("contrast:L-R", "L", "R", 26), ("contrast:TH-S", "TH", "S", 18), ("contrast:TH-T", "TH", "T", 16),
    ("contrast:TH-F", "TH", "F", 26), ("contrast:DH-D", "DH", "D", 12), ("contrast:DH-Z", "DH", "Z", 16),
    ("contrast:V-W", "V", "W", 18), ("contrast:V-B", "V", "B", 14), ("contrast:F-P", "F", "P", 14),
    ("contrast:IY-IH", "IY", "IH", 22), ("contrast:EH-AE", "EH", "AE", 20), ("contrast:AE-AH", "AE", "AH", 20),
    ("contrast:UW-UH", "UW", "UH", 28), ("contrast:AA-AH", "AA", "AH", 16), ("contrast:S-SH", "S", "SH", 16),
    ("contrast:Z-JH", "Z", "JH", 10), ("contrast:N-L", "N", "L", 16), ("contrast:S-Z", "S", "Z", 14),
    ("contrast:CH-SH", "CH", "SH", 14), ("contrast:EY-EH", "EY", "EH", 14), ("contrast:OW-AO", "OW", "AO", 14),
    ("contrast:R-W", "R", "W", 12), ("contrast:F-HH", "F", "HH", 10), ("contrast:P-B", "P", "B", 14),
    ("contrast:ZH-JH", "ZH", "JH", 8), ("contrast:AA-AO", "AA", "AO", 12), ("contrast:AE-AA", "AE", "AA", 10),
    ("contrast:N-NG", "N", "NG", 14),
]
CODA_SUBS = [("phone:D@coda", "T", "D", 12), ("phone:G@coda", "K", "G", 10)]
# final-consonant deletion pairs (word vs word minus its last consonant)
DEL = {"T": 16, "K": 14, "P": 12, "S": 12, "Z": 12, "N": 12, "L": 12, "D": 12, "B": 8, "G": 8}


def build_pool(cmu, relax=False):
    web2, names = load_dict_words()
    excl = load_exclude()
    pool = {}
    for w, prons in cmu.items():
        if not re.fullmatch(r"[a-z]{2,11}", w) or w in BLOCK or w in STOP or w in excl or w in LETTERS:
            continue
        z = zipf_frequency(w, "en")
        if z < (2.9 if relax else 3.0):
            continue
        if len({tuple(base(t) for t in p) for p in prons}) > 1:
            continue
        if w in names and w not in web2:
            continue
        if w in web2:
            if z < (3.3 if relax else 3.5) or (len(w) < 3 and z < 5.0) or (len(w) == 3 and z < 3.8):
                continue
        else:
            stems = [w[:-1], w[:-2], w[:-3], w[:-3] + "e", w[:-2] + "e"]
            if not (w.endswith(("s", "ed", "ing", "er")) and any(st in web2 for st in stems) and z >= 3.5):
                continue
        pool[w] = (prons[0], z)
    return pool


def main():
    cmu = load_cmudict()
    global load_exclude
    _orig = load_exclude
    load_exclude = lambda: _orig() | {w for l in open(os.path.join(SRC, "exclude_p2.txt")) for w in l.split("#")[0].split()}
    pool = build_pool(cmu)
    relaxed = build_pool(cmu, relax=True)
    old_pairs = json.load(open(os.path.join(SRC, "pairs.json")))
    old_words = json.load(open(os.path.join(SRC, "words.json")))
    seen = {frozenset([c["a"], c["b"]]) for c in old_pairs}
    used = defaultdict(int)
    for c in old_pairs:
        used[c["a"]] += 1
        used[c["b"]] += 1
    taken_words = {c["a"] for c in old_pairs} | {c["b"] for c in old_pairs} | {c["word"] for c in old_words}

    specs = {(a, b): (sk, a, b) for sk, a, b, _ in SUBS + CODA_SUBS}
    cand = defaultdict(list)

    def collect(p, tag_relaxed=False):
        idx = defaultdict(list)
        for w, (ph, z) in p.items():
            for i, t in enumerate(ph):
                idx[(tuple(ph[:i]), tuple(ph[i + 1:]))].append((w, i, t))
        for lst in idx.values():
            for x in range(len(lst)):
                for y in range(len(lst)):
                    if x == y:
                        continue
                    w1, i, t1 = lst[x]
                    w2, _, t2 = lst[y]
                    a, b = base(t1), base(t2)
                    if (a, b) not in specs or is_vowel(t1) != is_vowel(t2):
                        continue
                    if is_vowel(t1) and t1[-1] != t2[-1]:
                        continue
                    if w1.startswith(w2) or w2.startswith(w1):
                        if w1 + "s" == w2 or w2 + "s" == w1:
                            continue
                    if any(w1.endswith(sx) and w2.endswith(sx) and w1[: -len(sx)] in p and w2[: -len(sx)] in p for sx in ("s", "ed", "ing", "er", "ers")):
                        continue
                    sk, A, B = specs[(a, b)]
                    ph = p[w1][0]
                    cand[sk].append({
                        "skill": sk, "a": w1, "b": w2, "contrast": [A, B],
                        "position": "coda" if i == len(ph) - 1 else ("onset" if i == 0 else "medial"),
                        "zipf": round(min(p[w1][1], p[w2][1]), 2), "relaxed": tag_relaxed,
                    })

    collect(pool)
    collect(relaxed, True)

    def collect_del(p):
        by_ph = defaultdict(list)
        for w, (ph, z) in p.items():
            by_ph[tuple(ph)].append(w)
        for w, (ph, z) in p.items():
            if len(ph) > 2 and not is_vowel(ph[-1]) and base(ph[-1]) in DEL:
                for w2 in by_ph.get(tuple(ph[:-1]), []):
                    cand["del-" + base(ph[-1])].append({
                        "skill": f"phone:{base(ph[-1])}@coda", "a": w, "b": w2, "contrast": [base(ph[-1]), None],
                        "position": "coda", "zipf": round(min(z, p[w2][1]), 2), "relaxed": p is not pool,
                    })

    collect_del(pool)
    collect_del(relaxed)

    quotas = {sk: q for sk, a, b, q in SUBS + CODA_SUBS}
    quotas.update({f"del-{k}": v for k, v in DEL.items()})
    chosen, summary = [], {}
    for group, q in quotas.items():
        uniq = {}
        for c in cand.get(group, []):
            if c["contrast"][1] is not None:
                ph = relaxed[c["a"]][0]
                ph2 = relaxed[c["b"]][0]
                diff = [i for i in range(min(len(ph), len(ph2))) if ph[i] != ph2[i]]
                if not diff or base(ph[diff[0]]) != c["contrast"][0]:
                    continue
            k = frozenset([c["a"], c["b"]])
            if k in seen:
                continue
            # prefer the non-relaxed record when both exist
            if k not in uniq or (uniq[k]["relaxed"] and not c["relaxed"]):
                uniq[k] = c
        items = sorted(uniq.values(), key=lambda c: (c["relaxed"], -c["zipf"], c["a"], c["b"]))
        if group in ("phone:D@coda", "phone:G@coda"):
            items = [c for c in items if c["position"] == "coda"]
        buckets = defaultdict(list)
        for c in items:
            buckets[c["position"]].append(c)
        order = ["onset", "coda", "medial"]
        pick, gseen = [], set()
        progress = True
        while len(pick) < q and progress:
            progress = False
            for pos in order:
                while buckets[pos]:
                    c = buckets[pos].pop(0)
                    pa = tuple(relaxed[c["a"]][0])
                    pb = tuple(relaxed[c["b"]][0])
                    if pa in gseen or pb in gseen or used[c["a"]] >= 2 or used[c["b"]] >= 2 or frozenset([c["a"], c["b"]]) in seen:
                        continue
                    gseen.update([pa, pb])
                    pick.append(c)
                    used[c["a"]] += 1
                    used[c["b"]] += 1
                    seen.add(frozenset([c["a"], c["b"]]))
                    progress = True
                    break
                if len(pick) >= q:
                    break
        summary[group] = (len(pick), len(uniq), q)
        chosen += pick
    for c in chosen:
        c.pop("relaxed", None)
    chosen.sort(key=lambda c: (c["skill"], c["contrast"][0], c["contrast"][1] or "", c["a"], c["b"]))
    json.dump(chosen, open(os.path.join(SRC, "pairs_p2.json"), "w"), indent=1)
    print("pairs_p2", len(chosen))
    for k, v in summary.items():
        print(f"  {k}: picked {v[0]} / quota {v[2]} (candidates {v[1]})")
    taken_words |= {c["a"] for c in chosen} | {c["b"] for c in chosen}

    # ---------------- words ----------------
    def syll(ph):
        return sum(is_vowel(t) for t in ph)

    def init(ph, t):
        return base(ph[0]) == t

    def final(ph, t):
        return base(ph[-1]) == t

    def anyp(ph, t):
        return any(base(x) == t and (not is_vowel(x) or x[-1] != "0") for x in ph)

    def after_cons_init(ph, t):
        return len(ph) > 2 and base(ph[1]) == t and not is_vowel(ph[0])

    def medial(ph, t):
        return any(base(x) == t for x in ph[1:-1])

    W = [  # (skill, predicate, quota, max_syll)
        ("phone:ZH", lambda ph: anyp(ph, "ZH"), 14, 4),
        ("phone:OY", lambda ph: anyp(ph, "OY"), 16, 3),
        ("phone:Y", lambda ph: anyp(ph, "Y"), 14, 3),
        ("phone:M", lambda ph: anyp(ph, "M"), 14, 2),
        ("phone:AW", lambda ph: anyp(ph, "AW"), 16, 3),
        ("phone:AY", lambda ph: anyp(ph, "AY"), 16, 3),
        ("phone:ER", lambda ph: any(x.startswith("ER1") for x in ph), 16, 3),
        ("phone:UH", lambda ph: anyp(ph, "UH"), 12, 3),
        ("phone:UW", lambda ph: anyp(ph, "UW"), 12, 3),
        ("phone:OW", lambda ph: anyp(ph, "OW"), 12, 3),
        ("phone:EY", lambda ph: anyp(ph, "EY"), 12, 3),
        ("phone:AO", lambda ph: anyp(ph, "AO"), 12, 3),
        ("phone:AA", lambda ph: anyp(ph, "AA"), 12, 3),
        ("phone:AE", lambda ph: anyp(ph, "AE"), 12, 3),
        ("phone:EH", lambda ph: anyp(ph, "EH"), 12, 3),
        ("phone:IH", lambda ph: anyp(ph, "IH"), 12, 3),
        ("phone:IY", lambda ph: anyp(ph, "IY"), 12, 3),
        ("phone:AH", lambda ph: any(x == "AH1" for x in ph), 12, 3),
        ("phone:CH", lambda ph: anyp(ph, "CH"), 14, 3),
        ("phone:JH", lambda ph: anyp(ph, "JH"), 14, 3),
        ("phone:SH", lambda ph: anyp(ph, "SH"), 14, 3),
        ("phone:HH", lambda ph: init(ph, "HH"), 12, 3),
        ("phone:G", lambda ph: anyp(ph, "G") and not final(ph, "G"), 14, 3),
        ("phone:K", lambda ph: anyp(ph, "K") and not final(ph, "K"), 12, 3),
        ("phone:P", lambda ph: anyp(ph, "P") and not final(ph, "P"), 12, 3),
        ("phone:B", lambda ph: anyp(ph, "B") and not final(ph, "B"), 12, 3),
        ("phone:N", lambda ph: anyp(ph, "N") and not final(ph, "N"), 10, 3),
        ("phone:NG", lambda ph: anyp(ph, "NG") and not final(ph, "NG"), 10, 3),
        ("phone:F", lambda ph: anyp(ph, "F"), 12, 3),
        ("phone:W", lambda ph: anyp(ph, "W"), 12, 3),
        ("phone:V", lambda ph: anyp(ph, "V") and not final(ph, "V"), 12, 3),
        ("phone:TH", lambda ph: anyp(ph, "TH"), 14, 3),
        ("phone:DH", lambda ph: anyp(ph, "DH"), 10, 3),
        ("phone:Z", lambda ph: anyp(ph, "Z") and not final(ph, "Z"), 12, 3),
        ("phone:S", lambda ph: anyp(ph, "S") and not final(ph, "S"), 12, 3),
        ("phone:T", lambda ph: anyp(ph, "T") and not final(ph, "T"), 12, 3),
        ("phone:D", lambda ph: anyp(ph, "D") and not final(ph, "D"), 12, 3),
        ("phone:L", lambda ph: anyp(ph, "L"), 12, 3),
        ("phone:R", lambda ph: anyp(ph, "R"), 12, 3),
        ("phone:R@onset", lambda ph: init(ph, "R") or after_cons_init(ph, "R"), 14, 3),
        ("phone:R@coda", lambda ph: final(ph, "R"), 14, 3),
        ("phone:L@onset", lambda ph: init(ph, "L") or after_cons_init(ph, "L"), 14, 3),
        ("phone:L@coda", lambda ph: final(ph, "L"), 14, 3),
        ("phone:T@coda", lambda ph: final(ph, "T") and is_vowel(ph[-2]), 12, 3),
        ("phone:D@coda", lambda ph: final(ph, "D") and is_vowel(ph[-2]), 12, 3),
        ("phone:K@coda", lambda ph: final(ph, "K"), 12, 3),
        ("phone:P@coda", lambda ph: final(ph, "P"), 12, 3),
        ("phone:G@coda", lambda ph: final(ph, "G"), 10, 3),
        ("phone:B@coda", lambda ph: final(ph, "B"), 10, 3),
        ("phone:S@coda", lambda ph: final(ph, "S") and is_vowel(ph[-2]), 12, 3),
        ("phone:Z@coda", lambda ph: final(ph, "Z") and is_vowel(ph[-2]), 12, 3),
        ("phone:N@coda", lambda ph: final(ph, "N") and is_vowel(ph[-2]), 12, 3),
        ("phone:NG@coda", lambda ph: final(ph, "NG"), 10, 3),
        ("phone:V@coda", lambda ph: final(ph, "V"), 10, 3),
        ("phone:S@cluster", lambda ph: (init(ph, "S") and len(ph) > 2 and base(ph[1]) in ("T", "P", "K", "L", "M", "N", "W")) or (final(ph, "S") and len(ph) > 2 and not is_vowel(ph[-2])), 16, 3),
        ("phone:T@cluster", lambda ph: final(ph, "T") and len(ph) > 2 and not is_vowel(ph[-2]), 14, 3),
        ("phone:D@cluster", lambda ph: final(ph, "D") and len(ph) > 2 and not is_vowel(ph[-2]), 12, 3),
        ("phone:AH@unstressed", lambda ph: sum(is_vowel(x) for x in ph) >= 2 and any(x == "AH0" for x in [t for t in ph if is_vowel(t)][1:]), 18, 3),
    ]
    RARE = {"phone:ZH", "phone:OY", "phone:Y", "phone:AW", "phone:AY", "phone:ER", "phone:M", "phone:UH"}
    W = [(sk, pred, q if sk in RARE else max(6, round(q * 0.5)), ms) for sk, pred, q, ms in W]
    wchosen, wused, stems = [], set(), set()
    order = sorted(W, key=lambda s: sum(1 for w, (ph, z) in relaxed.items() if s[1](ph)))
    wsum = {}
    for sk, pred, q, ms in order:
        cands = [(w, ph, z) for w, (ph, z) in relaxed.items()
                 if w not in wused and w not in taken_words and len(w) >= 3 and syll(ph) <= ms and pred(ph)]
        cands.sort(key=lambda c: (-c[2], c[0]))
        n = 0
        for w, ph, z in cands:
            if n >= q:
                break
            stem = w.rstrip("s")
            if stem in stems:
                continue
            stems.add(stem)
            wused.add(w)
            wchosen.append({"skill": sk, "word": w, "zipf": round(z, 2)})
            n += 1
        wsum[sk] = (n, len(cands), q)
    wchosen.sort(key=lambda c: (c["skill"], c["word"]))
    json.dump(wchosen, open(os.path.join(SRC, "words_p2.json"), "w"), indent=1)
    print("words_p2", len(wchosen))
    for k, v in wsum.items():
        if v[0] < v[2]:
            print(f"  {k}: picked {v[0]} / quota {v[2]} (candidates {v[1]})")
    taken_words |= wused

    # ---------------- lexical stress words ----------------
    def stress_pattern(ph):
        return "".join(x[-1] for x in ph if is_vowel(x))

    buckets = defaultdict(list)
    for w, (ph, z) in pool.items():
        n = syll(ph)
        if not 2 <= n <= 4 or w in taken_words or len(w) < 4 or z < 3.6:
            continue
        pat = stress_pattern(ph)
        if pat.count("1") != 1:
            continue
        buckets[pat].append((w, z))
    QUOTA = {"10": 22, "01": 30, "100": 22, "010": 30, "001": 16, "201": 10, "102": 10, "0100": 16, "1000": 10, "0010": 12, "2010": 10, "0201": 8}
    stress = []
    stems = set()
    for pat, q in QUOTA.items():
        lst = sorted(buckets.get(pat, []), key=lambda c: (-c[1], c[0]))
        n = 0
        for w, z in lst:
            if n >= q:
                break
            stem = w.rstrip("s")
            if stem in stems or (w.endswith(("ing", "ed")) and w[:-3] in stems):
                continue
            stems.add(stem)
            stress.append({"skill": "stress:lexical", "word": w, "pattern": pat, "zipf": round(z, 2)})
            n += 1
        print(f"  stress {pat}: {n}/{q} (candidates {len(lst)})")
    json.dump(stress, open(os.path.join(SRC, "stress_words.json"), "w"), indent=1)
    print("stress_words", len(stress))


def dump_zipf_p2():
    """Cache zipf for every word the Phase 2 sources can use, so build_bank.py does not need wordfreq."""
    words = set()
    for f in ("pairs_p2.json", "manual_pairs_p2.json"):
        for c in json.load(open(os.path.join(SRC, f))):
            words.update([c["a"], c["b"]])
    for f in ("words_p2.json", "stress_words.json"):
        words.update(c["word"] for c in json.load(open(os.path.join(SRC, f))))
    words.update("record present object permit contrast convert desert import insult produce progress project protest rebel refuse subject survey suspect conduct content increase decrease address combine compound conflict contract digest extract insert perfect research reject transfer transport upset update discount contest defect impact dessert insight incite".split())
    for f in ("sentences_p2.txt", "phrases_p2.txt", "rhythm_p2.txt", "connected_p2.txt"):
        for line in open(os.path.join(SRC, f), encoding="utf8"):
            if line.strip() and not line.startswith("#"):
                text = line.split("|", 1)[1] if "|" in line else line
                words.update(re.findall(r"[a-z]+(?:'[a-z]+)?", re.sub(r"~\d", "", text.lower())))
    z = {w: round(zipf_frequency(w, "en"), 2) for w in sorted(words)}
    json.dump(z, open(os.path.join(SRC, "zipf_p2.json"), "w"), indent=0, sort_keys=True)
    print("zipf_p2", len(z))


if __name__ == "__main__":
    if "--zipf-only" not in sys.argv:
        main()
    dump_zipf_p2()
