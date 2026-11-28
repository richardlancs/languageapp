#!/usr/bin/env python3
"""Pick the minimal pairs and words for the seed bank. Writes bank_src/pairs.json and bank_src/words.json.

Needs: pip install wordfreq  (build-time only; wordfreq is used to rank common words and is not shipped)
Reads: CMUdict (CMUDICT env var), /usr/share/dict/{words,propernames} (macOS), bank_src/exclude.txt
Reproducible: same inputs give the same output. The committed JSON files are the reviewed result;
build_bank.py consumes them and does not need wordfreq.
"""
import json
import os
import re
import sys
from collections import defaultdict

sys.path.insert(0, os.path.dirname(__file__))
from bank_lib import base, is_vowel, load_cmudict  # noqa: E402
from wordfreq import zipf_frequency  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "bank_src")

BLOCK = set("""ass arse bitch bastard crap damn hell shit piss fuck sex sexy sexual porn nude naked rape rapist kill killer
murder suicide dead death die dies died dying drunk drug drugs gun guns bomb weapon shot shoot shooting blood gay
jew jews jap chink coon spic dyke fag fat fatty ugly stupid idiot dumb moron slut whore hooker pimp penis boob boobs
breast breasts butt poop pee pea? vomit sick sin sins devil satan gang cocaine heroin beer wine liquor vodka
alcohol cigar cigarette smoke smoking tobacco poison toxic lice louse pus dung nazi hitler terror terrorist
war wars army navy lover lust sexist racist abuse slave slaves sue sued suing tit tits twat cock cocks cunt
thug pot wines weed lap bum bummed rum dick fuckin fucking damned gays jesus christ god gods lord banger sinner sinners nuke hung hang hanged hanging bash slap kidney rust""" .replace("?", "").split())
STOP = set("""the a an of to and in on at by for with from as is are was were be been am it its he she we you they me him her us
them my your his our their this that these those there here not no yes do does did done have has had will would can could
shall should may might must if or but so than then too very just also only own same such what who whom whose which when
where why how all any each both few more most other some oh ok okay uh um""".split())
# Words that are valid English but make bad drill items (abbreviations, interjections, names of letters, inflection fragments).
LETTERS = set("bee cee dee gee jay kay ell em en pea tee you why zed".split())


def load_exclude():
    p = os.path.join(SRC, "exclude.txt")
    if not os.path.exists(p):
        return set()
    return {w for l in open(p) for w in l.split("#")[0].split()}


def load_dict_words():
    web2 = {l.strip() for l in open("/usr/share/dict/web2")}
    names = {l.strip() for l in open("/usr/share/dict/propernames")}
    lower_web2 = {w for w in web2 if w.islower()}
    return lower_web2, {n.lower() for n in names}


def trim(items, target, group, keep=3):
    """Drop the lowest-zipf items from the biggest groups until len == target."""
    items = list(items)
    while len(items) > target:
        sizes = defaultdict(int)
        for c in items:
            sizes[group(c)] += 1
        big = max(sizes.values())
        victims = [c for c in items if sizes[group(c)] == big and big > keep and not c.get("manual")]
        victim = min(victims, key=lambda c: (c["zipf"], str(c)))
        items.remove(victim)
    return items


def main():
    cmu = load_cmudict()
    web2, names = load_dict_words()
    excl = load_exclude()
    pool = {}  # word -> (phones, zipf)
    for w, prons in cmu.items():
        if not re.fullmatch(r"[a-z]{2,11}", w) or w in BLOCK or w in STOP or w in excl or w in LETTERS:
            continue
        z = zipf_frequency(w, "en")
        if z < 3.0:
            continue
        # single pronunciation (ignoring stress-only differences on function-like variants)
        first = prons[0]
        if len({tuple(base(t) for t in p) for p in prons}) > 1:
            continue  # variants differ in phones (e.g. read, live): skip as drill items
        if w in names and w not in web2:
            continue
        if w in web2:
            if z < 3.5 or (len(w) < 3 and z < 5.0):
                continue
        else:
            # inflections of dictionary words must be frequent
            stems = [w[:-1], w[:-2], w[:-3], w[:-3] + "e", w[:-2] + "e", w[:-4] if w.endswith("ing") and len(w) > 5 and w[-4] == w[-5] else w[:-3]]
            if not (w.endswith(("s", "ed", "ing", "er")) and any(st in web2 for st in stems) and z >= 3.5):
                continue
        pool[w] = (first, z)
    json.dump({"pool_size": len(pool)}, sys.stderr)
    print(file=sys.stderr)

    # ---------- minimal pairs ----------
    SUBS = [  # (skill, A, B, quota)
        ("contrast:L-R", "L", "R", 32), ("contrast:TH-S", "TH", "S", 22), ("contrast:TH-T", "TH", "T", 14),
        ("contrast:TH-F", "TH", "F", 14), ("contrast:DH-D", "DH", "D", 8), ("contrast:DH-Z", "DH", "Z", 4),
        ("contrast:V-W", "V", "W", 20), ("contrast:V-B", "V", "B", 14), ("contrast:F-P", "F", "P", 8),
        ("contrast:IY-IH", "IY", "IH", 26), ("contrast:EH-AE", "EH", "AE", 20), ("contrast:AE-AH", "AE", "AH", 10),
        ("contrast:UW-UH", "UW", "UH", 12), ("contrast:AA-AH", "AA", "AH", 6), ("contrast:S-SH", "S", "SH", 14),
        ("contrast:Z-JH", "Z", "JH", 5), ("contrast:N-L", "N", "L", 14), ("contrast:S-Z", "S", "Z", 10),
        ("contrast:CH-SH", "CH", "SH", 10), ("contrast:EY-EH", "EY", "EH", 6), ("contrast:OW-AO", "OW", "AO", 8),
        ("contrast:R-W", "R", "W", 6), ("contrast:F-HH", "F", "HH", 6), ("contrast:P-B", "P", "B", 10),
        ("contrast:ZH-JH", "ZH", "JH", 2), ("contrast:AA-AO", "AA", "AO", 6), ("contrast:AE-AA", "AE", "AA", 5),
        ("contrast:N-NG", "N", "NG", 10),
    ]
    # final-consonant contrasts use the coda phone skill as primary
    CODA_SUBS = [("phone:D@coda", "T", "D", 14), ("phone:G@coda", "K", "G", 8)]
    idx = defaultdict(list)  # key -> [(word, pos, phone)]
    for w, (ph, z) in pool.items():
        for i, t in enumerate(ph):
            idx[(tuple(ph[:i]), tuple(ph[i + 1:]))].append((w, i, t))
    cand = defaultdict(list)  # skill -> list
    specs = {(a, b): (sk, a, b) for sk, a, b, _ in SUBS}
    specs.update({(a, b): (sk, a, b) for sk, a, b, _ in CODA_SUBS})

    def position(ph, i):
        if i == len(ph) - 1:
            return "coda"
        if i == 0:
            return "onset"
        return "onset" if is_vowel(ph[i - 1]) is False and False else ("medial")

    for key, lst in idx.items():
        for x in range(len(lst)):
            for y in range(len(lst)):
                if x == y:
                    continue
                w1, i, t1 = lst[x]
                w2, _, t2 = lst[y]
                a, b = base(t1), base(t2)
                if (a, b) not in specs:
                    continue
                if is_vowel(t1) != is_vowel(t2):
                    continue
                if is_vowel(t1) and t1[-1] != t2[-1]:
                    continue
                if w1.startswith(w2) or w2.startswith(w1):
                    if abs(len(w1) - len(w2)) <= 2 and w1[:3] == w2[:3] and (w1 + "s" == w2 or w2 + "s" == w1):
                        continue
                sk, A, B = specs[(a, b)]
                ph = pool[w1][0]
                if any(w1.endswith(sx) and w2.endswith(sx) and w1[: -len(sx)] in pool and w2[: -len(sx)] in pool for sx in ("s", "ed", "ing", "er", "ers")):
                    continue  # inflected twin of another candidate pair
                cand[sk].append({
                    "skill": sk, "a": w1, "b": w2, "contrast": [A, B],
                    "position": "coda" if i == len(ph) - 1 else ("onset" if i == 0 else "medial"),
                    "zipf": min(pool[w1][1], pool[w2][1]),
                })
    # coda presence/absence pairs: word vs word minus a final consonant
    for w, (ph, z) in pool.items():
        if len(ph) > 2 and not is_vowel(ph[-1]) and base(ph[-1]) in ("T", "D", "K", "P", "S", "Z", "N", "L", "B", "G", "V"):
            for w2, (ph2, z2) in pool.items():
                pass
    by_ph = {}
    for w, (ph, z) in pool.items():
        by_ph.setdefault(tuple(ph), []).append(w)
    for w, (ph, z) in pool.items():
        if len(ph) > 2 and not is_vowel(ph[-1]) and base(ph[-1]) in ("T", "D", "K", "P", "S", "N", "L", "G", "B", "Z"):
            for w2 in by_ph.get(tuple(ph[:-1]), []):
                sk = f"phone:{base(ph[-1])}@coda"
                cand["coda-" + sk].append({
                    "skill": sk, "a": w, "b": w2, "contrast": [base(ph[-1]), None], "position": "coda",
                    "zipf": min(z, pool[w2][1]),
                })
    # dedupe unordered, order a/b by skill convention (A-word first)
    def canon(c):
        if c["contrast"][1] is None:
            return c
        return c
    chosen = []
    used = defaultdict(int)
    seen = set()
    quotas = {sk: q for sk, a, b, q in SUBS + CODA_SUBS}
    quotas.update({"coda-phone:T@coda": 4, "coda-phone:K@coda": 4, "coda-phone:D@coda": 4, "coda-phone:P@coda": 3,
                   "coda-phone:S@coda": 3, "coda-phone:N@coda": 3, "coda-phone:L@coda": 3, "coda-phone:B@coda": 0,
                   "coda-phone:Z@coda": 2, "coda-phone:G@coda": 0})
    summary = {}
    for group in list(quotas):
        q = quotas[group]
        items = cand.get(group, [])
        # keep only the orientation with A first for substitution contrasts
        pick = []
        gseen = set()
        uniq = {}
        for c in items:
            if c["contrast"][1] is not None:
                A, B = c["contrast"]
                wa, wb = (c["a"], c["b"])
                if base(pool[wa][0][[i for i in range(len(pool[wa][0])) if i < len(pool[wb][0]) and pool[wa][0][i] != pool[wb][0][i]][0]]) != A:
                    continue
            k = frozenset([c["a"], c["b"]])
            if k in uniq:
                continue
            uniq[k] = c
        items = sorted(uniq.values(), key=lambda c: (-c["zipf"], c["a"]))
        if group in ("phone:D@coda", "phone:G@coda"):
            items = [c for c in items if c["position"] == "coda"]
        # position balance: round-robin onset/coda/medial
        buckets = defaultdict(list)
        for c in items:
            buckets[c["position"]].append(c)
        order = ["onset", "coda", "medial"]
        while len(pick) < q and any(buckets[p] for p in order):
            for p in order:
                while buckets[p]:
                    c = buckets[p].pop(0)
                    pk = (tuple(pool[c["a"]][0]), tuple(pool[c["b"]][0]))
                    if pk[0] in gseen or pk[1] in gseen:
                        continue
                    if used[c["a"]] >= 2 or used[c["b"]] >= 2 or frozenset([c["a"], c["b"]]) in seen:
                        continue
                    gseen.update(pk)
                    pick.append(c)
                    used[c["a"]] += 1
                    used[c["b"]] += 1
                    seen.add(frozenset([c["a"], c["b"]]))
                    break
                if len(pick) >= q:
                    break
        summary[group] = (len(pick), len(uniq), q)
        chosen += pick
    manual = json.load(open(os.path.join(SRC, "manual_pairs.json")))
    have = {frozenset([c["a"], c["b"]]) for c in manual}
    chosen = [c for c in chosen if frozenset([c["a"], c["b"]]) not in have]
    for m in manual:
        m = dict(m)
        m["zipf"] = round(min(zipf_frequency(m["a"], "en"), zipf_frequency(m["b"], "en")), 2)
        m["manual"] = True
        chosen.append(m)
    chosen = trim(chosen, 300, lambda c: c["skill"] + "|" + str(c["contrast"]))
    json.dump(chosen, open(os.path.join(SRC, "pairs.json"), "w"), indent=1)
    print("pairs", len(chosen))
    for k, v in summary.items():
        print(f"  {k}: picked {v[0]} / quota {v[2]} (candidates {v[1]})")

    # ---------- words ----------
    def syll(ph):
        return sum(is_vowel(t) for t in ph)

    def onset_cluster(ph, c):
        return len(ph) > 2 and base(ph[0]) == c and not is_vowel(ph[1])

    def has_cluster_final(ph, c):
        return len(ph) > 2 and base(ph[-1]) == c and not is_vowel(ph[-2])

    def stress_nonfirst(ph):
        v = [t for t in ph if is_vowel(t)]
        return len(v) >= 2 and v[0][-1] != "1" and any(t.endswith("1") for t in v)

    def P(t, i):
        return base(ph_[i]) == t

    def any_phone(ph, t):
        return any(base(x) == t for x in ph)

    def init(ph, t):
        return base(ph[0]) == t

    def final(ph, t):
        return base(ph[-1]) == t

    def med(ph, t):
        return any(base(x) == t for x in ph[1:-1])

    def unstressed_ah(ph):
        v = [x for x in ph if is_vowel(x)]
        return len(v) >= 2 and any(x == "AH0" for x in v[1:])

    def cl_s(ph):
        return any(base(ph[i]) == "S" and i + 1 < len(ph) and base(ph[i + 1]) in ("T", "P", "K", "L", "M", "N", "W") and (i == 0 or is_vowel(ph[i - 1]) is False or i == 0) for i in range(len(ph))) and (init(ph, "S") and len(ph) > 2 and not is_vowel(ph[1]) or final(ph, "S") and not is_vowel(ph[-2]))

    W = [  # (skill, predicate, quota, label)
        ("phone:TH", lambda ph: any_phone(ph, "TH"), 14),
        ("phone:DH", lambda ph: any_phone(ph, "DH"), 10),
        ("phone:R@onset", lambda ph: init(ph, "R") or (len(ph) > 2 and base(ph[1]) == "R" and not is_vowel(ph[0])), 16),
        ("phone:R@coda", lambda ph: base(ph[-1]) == "R", 6),
        ("phone:L@onset", lambda ph: init(ph, "L") or (len(ph) > 2 and base(ph[1]) == "L" and not is_vowel(ph[0])), 12),
        ("phone:L@coda", lambda ph: base(ph[-1]) == "L", 10),
        ("phone:V", lambda ph: any_phone(ph, "V") and not final(ph, "V"), 12),
        ("phone:V@coda", lambda ph: final(ph, "V"), 5),
        ("phone:W", lambda ph: init(ph, "W"), 5),
        ("phone:Z@coda", lambda ph: final(ph, "Z"), 8),
        ("phone:S@cluster", cl_s, 14),
        ("phone:T@cluster", lambda ph: any(base(ph[i]) == "T" and i > 0 and not is_vowel(ph[i - 1]) and i + 1 < len(ph) for i in range(len(ph))) or (final(ph, "T") and len(ph) > 2 and not is_vowel(ph[-2])), 10),
        ("phone:D@cluster", lambda ph: final(ph, "D") and len(ph) > 2 and not is_vowel(ph[-2]), 8),
        ("phone:T@coda", lambda ph: final(ph, "T") and is_vowel(ph[-2]), 12),
        ("phone:D@coda", lambda ph: final(ph, "D") and is_vowel(ph[-2]), 10),
        ("phone:K@coda", lambda ph: final(ph, "K"), 6),
        ("phone:P@coda", lambda ph: final(ph, "P"), 4),
        ("phone:G@coda", lambda ph: final(ph, "G"), 4),
        ("phone:B@coda", lambda ph: final(ph, "B"), 4),
        ("phone:S@coda", lambda ph: final(ph, "S") and is_vowel(ph[-2]), 6),
        ("phone:N@coda", lambda ph: final(ph, "N") and is_vowel(ph[-2]), 6),
        ("phone:NG@coda", lambda ph: final(ph, "NG"), 6),
        ("phone:SH", lambda ph: any_phone(ph, "SH"), 8),
        ("phone:CH", lambda ph: any_phone(ph, "CH"), 6),
        ("phone:JH", lambda ph: any_phone(ph, "JH"), 8),
        ("phone:ZH", lambda ph: any_phone(ph, "ZH"), 3),
        ("phone:F", lambda ph: any_phone(ph, "F"), 6),
        ("phone:HH", lambda ph: init(ph, "HH"), 6),
        ("phone:IY", lambda ph: any_phone(ph, "IY") and syll(ph) <= 2, 8),
        ("phone:IH", lambda ph: any_phone(ph, "IH") and syll(ph) <= 2, 8),
        ("phone:EH", lambda ph: any_phone(ph, "EH") and syll(ph) <= 2, 7),
        ("phone:AE", lambda ph: any_phone(ph, "AE") and syll(ph) <= 2, 7),
        ("phone:AH", lambda ph: ph and any(x == "AH1" for x in ph) and syll(ph) <= 2, 6),
        ("phone:UH", lambda ph: any_phone(ph, "UH"), 5),
        ("phone:UW", lambda ph: any_phone(ph, "UW") and syll(ph) <= 2, 5),
        ("phone:AA", lambda ph: any_phone(ph, "AA") and syll(ph) <= 2, 6),
        ("phone:AO", lambda ph: any_phone(ph, "AO") and syll(ph) <= 2, 5),
        ("phone:EY", lambda ph: any_phone(ph, "EY") and syll(ph) <= 2, 5),
        ("phone:OW", lambda ph: any_phone(ph, "OW") and syll(ph) <= 2, 5),
        ("phone:AW", lambda ph: any_phone(ph, "AW") and syll(ph) <= 2, 3),
        ("phone:AY", lambda ph: any_phone(ph, "AY") and syll(ph) <= 2, 3),
        ("phone:OY", lambda ph: any_phone(ph, "OY") and syll(ph) <= 2, 2),
        ("phone:M", lambda ph: init(ph, "M") and syll(ph) <= 2, 3),
        ("phone:Y", lambda ph: init(ph, "Y") and syll(ph) <= 2, 3),
        ("phone:ER", lambda ph: any(x.startswith("ER1") for x in ph) and syll(ph) <= 2, 8),
        ("phone:AH@unstressed", unstressed_ah, 14),
        ("stress:lexical", lambda ph: stress_nonfirst(ph) and syll(ph) in (2, 3), 22),
    ]
    taken = {c["a"] for c in chosen} | {c["b"] for c in chosen}
    wchosen = []
    wused = set()
    stems = set()
    # rarest skills first so scarce categories are filled before broad ones
    order = sorted(W, key=lambda s: sum(1 for w, (ph, z) in pool.items() if s[1](ph)))
    wsummary = {}
    for sk, pred, q in order:
        cands = [(w, ph, z) for w, (ph, z) in pool.items() if w not in wused and w not in taken and len(w) >= 3 and syll(ph) <= 3 and pred(ph)]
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
        wsummary[sk] = (n, len(cands), q)
    wchosen = trim(wchosen, 300, lambda c: c["skill"])
    json.dump(wchosen, open(os.path.join(SRC, "words.json"), "w"), indent=1)
    print("words", len(wchosen))
    for k, v in wsummary.items():
        print(f"  {k}: picked {v[0]} / quota {v[2]} (candidates {v[1]})")


def dump_blocklist():
    open(os.path.join(SRC, "blocklist.txt"), "w").write("\n".join(sorted(BLOCK | set(["god"]))) + "\n")


def dump_zipf():
    """Cache zipf for every word the bank can use, so build_bank.py does not need wordfreq."""
    words = set()
    for f in ("pairs.json", "words.json"):
        for c in json.load(open(os.path.join(SRC, f))):
            words.update([c["a"], c["b"]] if "a" in c else [c["word"]])
    for line in open(os.path.join(SRC, "sentences.txt")):
        if line.strip() and not line.startswith("#"):
            words.update(re.findall(r"[a-z']+", line.split("|", 1)[1].lower()))
    z = {w: round(zipf_frequency(w, "en"), 2) for w in sorted(words)}
    json.dump(z, open(os.path.join(SRC, "zipf.json"), "w"), indent=0, sort_keys=True)


if __name__ == "__main__":
    main()
    dump_zipf()
    dump_blocklist()
