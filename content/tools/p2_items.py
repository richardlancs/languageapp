"""Phase 2 item builders (P2-CON-1), called by build_bank.py.

Builds: extra minimal pairs (selected, manual and lexical-stress pairs), extra words (selected and lexical-stress words),
phrases, sentences (phone-targeted, sentence-stress/rhythm and connected-speech) and perception (listen-and-pick) items.
All text sources live in bank_src/; nothing here uses randomness, so output is deterministic.
"""
import hashlib
import json
import os
import re
import sys

from bank_lib import base, is_vowel

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "bank_src")

STOPWORDS = set("a an the of to and in on at by for with from is are was were be it its he she we you they i me my your his her our their this that these those do does did have has had not no".split())
# Function words that do not carry sentence stress (rhythm items). Everything else counts as a content word.
FUNCTION = STOPWORDS | set("""am been being will would can could shall should may might must if or but so than then too very just also only own same
such what who whom whose which when where why how all any each both few more most other some oh ok okay there here as into onto over under about
above below between through during before after until while up down out off again further once because though although since unless whether
i'm i'll i'd i've you're you'll you'd you've he's she's it's we're we'll we'd we've they're they'll they'd they've isn't aren't wasn't weren't
don't doesn't didn't haven't hasn't hadn't won't wouldn't can't couldn't shouldn't that's there's here's what's let's let him her them us""".split())

# Weak (unstressed) forms of function words, ARPAbet. `the` and `to` depend on the next sound and are handled in code.
WEAK = {
    "a": "AH0", "an": "AH0 N", "of": "AH0 V", "for": "F ER0", "and": "AH0 N", "can": "K AH0 N", "at": "AH0 T", "from": "F R AH0 M",
    "as": "AH0 Z", "than": "DH AH0 N", "was": "W AH0 Z", "were": "W ER0", "are": "ER0", "her": "ER0", "him": "IH0 M", "his": "IH0 Z",
    "them": "DH AH0 M", "you": "Y AH0", "your": "Y ER0", "have": "AH0 V", "has": "AH0 Z", "had": "AH0 D", "would": "W AH0 D",
    "could": "K AH0 D", "should": "SH AH0 D", "do": "D AH0", "does": "D AH0 Z", "some": "S AH0 M", "there": "DH ER0", "or": "ER0",
    "but": "B AH0 T", "am": "AH0 M",
}
# Multi-word reductions: (words) -> (phones, label). Applied to unstarred runs of words.
CHUNKS = {
    ("going", "to"): ("G AH1 N AH0", "gonna"), ("want", "to"): ("W AA1 N AH0", "wanna"), ("got", "to"): ("G AA1 T AH0", "gotta"),
    ("have", "to"): ("HH AE1 F T AH0", "hafta"), ("has", "to"): ("HH AE1 S T AH0", "hasta"), ("had", "to"): ("HH AE1 T AH0", "hadta"),
    ("used", "to"): ("Y UW1 S T AH0", "usta"), ("kind", "of"): ("K AY1 N D AH0", "kinda"), ("sort", "of"): ("S AO1 R D AH0", "sorta"),
    ("a", "lot", "of"): ("AH0 L AA1 T AH0", "a lotta"), ("lot", "of"): ("L AA1 T AH0", "lotta"), ("out", "of"): ("AW1 T AH0", "outta"),
    ("let", "me"): ("L EH1 M IY0", "lemme"), ("give", "me"): ("G IH1 M IY0", "gimme"),
}
NOT_AFTER_GOING_TO = set("the a an my your his her our their this that school work bed church town".split())
# Fixed pronunciation variants for stress-pair words (CMUdict variant index for noun / verb readings) are derived from the
# stress digits, so no table is needed.


BLOCK = set(open(os.path.join(SRC, "blocklist.txt")).read().split())
# Words the general blocklist keeps out of the bank but the healthcare track needs (clinical use only; reviewed with the track).
HEALTH_OK = {"blood", "sick"}


def cid_word(w):
    return w.replace("'", "")


def uniq(seq):
    out = []
    for x in seq:
        if x not in out:
            out.append(x)
    return out


class Builder:
    def __init__(self, ctx):
        self.c = ctx
        self.cmu = ctx["cmu"]
        self.errors = []
        self.health_ok = False

    # ---------- shared helpers
    def stressed_has(self, phones, X):
        return any(base(t) == X and (not is_vowel(t) or t[-1] != "0") for t in phones)

    def check_skill_exercised(self, sk, wordphones, where):
        """Every targeted phone must occur (stressed, for vowels) in the item; context skills get a light check."""
        m = re.match(r"phone:([A-Z]+)(?:@(\w+))?$", sk)
        flat = [t for ws in wordphones for t in ws]
        if m:
            X, ctx = m.groups()
            if ctx == "coda":
                ok = any(ws and base(ws[-1]) == X for ws in wordphones)
            elif ctx == "onset":
                ok = any(ws and (base(ws[0]) == X or (len(ws) > 2 and base(ws[1]) == X and not is_vowel(ws[0]))) for ws in wordphones)
            elif ctx == "cluster":
                ok = any(base(ws[i]) == X and ((i > 0 and not is_vowel(ws[i - 1])) or (i + 1 < len(ws) and not is_vowel(ws[i + 1]))) for ws in wordphones for i in range(len(ws)))
            elif ctx == "unstressed":
                ok = any(t == "AH0" for t in flat)
            else:
                ok = self.stressed_has(flat, X)
            if not ok:
                self.errors.append(f"{where}: skill {sk} is not exercised by the phones")
                return
            return
        m = re.match(r"contrast:([A-Z]+)-([A-Z]+)$", sk)
        if m:
            for X in m.groups():
                if not self.stressed_has(flat, X):
                    self.errors.append(f"{where}: skill {sk} needs phone {X}")

    def parse_tokens(self, text):
        """Tokens of a source line: word, optional ~N CMUdict variant, optional star marks."""
        toks = []
        for m in re.finditer(r"(\*{0,2})([A-Za-z]+(?:'[A-Za-z]+)?)(?:~(\d))?(\*{0,2})", text):
            stars = max(len(m.group(1)), len(m.group(4)))
            toks.append((m.group(2).lower(), int(m.group(3)) if m.group(3) else None, stars))
        return toks

    def word_entry(self, w, variant=None):
        e = self.c["pron"](w, variant)
        d = {"word": w, **e}
        if variant is not None:
            d["variant"] = variant
        return d

    def text_level(self, words, kind):
        z = self.c["zipf"]
        content = [z.get(w, 3.0) for w in words if w not in STOPWORDS] or [5.0]
        lv = self.c["LEVELS"].index(self.c["level_from_zipf"](min(content)))
        n = len(words)
        if kind == "sentence":
            if n > 8:
                lv = max(lv, 1)
            if n > 10:
                lv = max(lv, 2)
        return self.c["LEVELS"][lv]

    def new_meta(self, **kw):
        m = {"review_status": "pending"}
        m.update({k: v for k, v in kw.items() if v is not None})
        return m

    # ---------- pairs
    def contrast_from_words(self, skill, a, b):
        """Find (word a variant, word b variant, contrast, position) so that the words differ by the skill's contrast."""
        m = re.match(r"contrast:([A-Z]+)-([A-Z]+)$", skill)
        A, B = m.groups()
        for ia, pa in enumerate(self.cmu[a]):
            for ib, pb in enumerate(self.cmu[b]):
                if len(pa) != len(pb):
                    continue
                d = [i for i in range(len(pa)) if pa[i] != pb[i]]
                if len(d) != 1:
                    continue
                i = d[0]
                x, y = base(pa[i]), base(pb[i])
                if {x, y} != {A, B}:
                    continue
                if is_vowel(pa[i]) and pa[i][-1] != pb[i][-1]:
                    continue
                pos = "coda" if i == len(pa) - 1 else ("onset" if i == 0 else "medial")
                return (ia, ib, [x, y], pos)
        return None

    def pair_item(self, c):
        ctx = self.c
        a, b = c["a"], c["b"]
        pa, pb = ctx["pron"](a), ctx["pron"](b)
        prim = c["skill"]
        sk = [prim]
        for s in ctx["base_phone_skills"](prim):
            sk.append(s)
        if c["contrast"][1] is None:
            ctxs = [f"phone:{c['contrast'][0]}"]
            sk = [prim] + [x for x in ctxs if x in ctx["skills"] and x != prim]
        if c["position"] == "coda":
            for p in c["contrast"]:
                if p and f"phone:{p}@coda" in ctx["skills"] and f"phone:{p}@coda" not in sk:
                    sk.append(f"phone:{p}@coda")
        z = min(ctx["zipf"].get(a, 3.0), ctx["zipf"].get(b, 3.0))
        item = {
            "content_id": f"mp-{cid_word(a)}-{cid_word(b)}", "kind": "minimal_pair", "text": f"{a} / {b}",
            "words": [{"word": a, **pa}, {"word": b, **pb}],
            "phones": {"us": f"{pa['us']} / {pb['us']}", "uk": f"{pa['uk']} / {pb['uk']}"},
            "primary_skill": prim, "skills": sk,
            "target_phonemes": [p for p in c["contrast"] if p],
            "l1_tags": ctx["l1_tags"]([prim]), "level": ctx["level_from_zipf"](z),
            "pair": {"words": [a, b], "contrast": {"a": c["contrast"][0], "b": c["contrast"][1], "position": c["position"]}},
            "meta": self.new_meta(),
        }
        # the transcriptions must differ by exactly the stated contrast
        xs, ys = pa["us"].split(), pb["us"].split()
        if c["contrast"][1] is None:
            ok = len(xs) == len(ys) + 1 and xs[:-1] == ys and base(xs[-1]) == c["contrast"][0]
        else:
            d = [i for i in range(len(xs)) if len(xs) == len(ys) and xs[i] != ys[i]]
            ok = len(d) == 1 and base(xs[d[0]]) == c["contrast"][0] and base(ys[d[0]]) == c["contrast"][1]
        if not ok:
            sys.exit(f"pair {a}/{b}: phones {pa['us']} / {pb['us']} do not differ by {c['contrast']}")
        return ctx["finish"](item)

    def pairs(self, p1_ids):
        ctx = self.c
        rows, seen = [], set(p1_ids)
        sel = json.load(open(os.path.join(SRC, "pairs_p2.json")))
        for c in sel:
            if f"mp-{c['a']}-{c['b']}" in seen or c["a"] in BLOCK or c["b"] in BLOCK:
                continue
            seen.add(f"mp-{c['a']}-{c['b']}")
            rows.append(self.pair_item(c))
        for c in json.load(open(os.path.join(SRC, "manual_pairs_p2.json"))):
            a, b = c["a"], c["b"]
            if f"mp-{a}-{b}" in seen or f"mp-{b}-{a}" in seen or a in BLOCK or b in BLOCK:
                continue
            for w in (a, b):
                if w not in self.cmu:
                    sys.exit(f"manual pair word not in CMUdict: {w}")
            r = self.contrast_from_words(c["skill"], a, b)
            if r is None:
                sys.exit(f"manual pair {a}/{b} is not a minimal pair for {c['skill']}")
            ia, ib, con, pos = r
            ctx["want_variant"](a, ia)
            ctx["want_variant"](b, ib)
            m = re.match(r"contrast:([A-Z]+)-([A-Z]+)$", c["skill"])
            if con[0] != m.group(1):  # orient so that word a carries the first phone of the skill id
                a, b, con = b, a, con[::-1]
            seen.add(f"mp-{cid_word(a)}-{cid_word(b)}")
            rows.append(self.pair_item({"skill": c["skill"], "a": a, "b": b, "contrast": con, "position": pos}))
        return rows

    def stress_pairs(self):
        """Lexical-stress minimal pairs: noun/verb heteronyms (REcord / reCORD) and a few distinct words (desert / dessert)."""
        ctx = self.c
        rows = []
        specs = [(w, w) for w in "record present object permit contrast convert desert import insult produce progress project protest rebel refuse subject survey suspect conduct content increase decrease address combine compound conflict contract digest extract insert perfect research reject transfer transport upset update discount contest defect impact".split()]
        specs += [("desert", "dessert"), ("insight", "incite")]
        for a, b in specs:
            if a == b:
                if len(self.cmu[a]) < 2:
                    sys.exit(f"stress pair {a}: needs two CMUdict variants")
                first = [i for i, p in enumerate(self.cmu[a]) if [t for t in p if is_vowel(t)][0][-1] == "1"]
                later = [i for i, p in enumerate(self.cmu[a]) if [t for t in p if is_vowel(t)][0][-1] != "1" and any(t.endswith("1") for t in p)]
                if not first or not later:
                    sys.exit(f"stress pair {a}: no first-stress and later-stress variants")
                ia, ib = first[0], later[0]
                pa_, pb_ = self.cmu[a][ia], self.cmu[a][ib]
            else:
                ia = ib = 0
                pa_, pb_ = self.cmu[a][0], self.cmu[b][0]
            va = [t for t in pa_ if is_vowel(t)]
            vb = [t for t in pb_ if is_vowel(t)]
            pat_a = "".join(t[-1] for t in va)
            pat_b = "".join(t[-1] for t in vb)
            uk_a, _ = ctx["uk_variant"](a, pa_)
            uk_b, _ = ctx["uk_variant"](b, pb_)
            ea = {"word": a, "us": " ".join(pa_), "uk": " ".join(uk_a), "uk_needs_review": True}
            eb = {"word": b, "us": " ".join(pb_), "uk": " ".join(uk_b), "uk_needs_review": True}
            if a == b:
                ea["variant"], eb["variant"] = ia, ib
            ctx["note_variant"](a, ia, ea)
            ctx["note_variant"](b, ib, eb)
            ps = lambda ph: [i + 1 for i, t in enumerate([x for x in ph if is_vowel(x)]) if t.endswith("1")][0]  # noqa: E731
            label = "noun / verb" if a == b else "different words"
            text = f"{a} (noun) / {a} (verb)" if a == b else f"{a} / {b}"
            z = min(ctx["zipf"].get(a, 3.0), ctx["zipf"].get(b, 3.0))
            tts = [f"a {a}", f"to {a}"] if a == b else [a, b]
            item = {
                "content_id": f"mp-stress-{a}" if a == b else f"mp-stress-{a}-{b}", "kind": "minimal_pair", "text": text,
                "words": [ea, eb],
                "phones": {"us": f"{ea['us']} / {eb['us']}", "uk": f"{ea['uk']} / {eb['uk']}"},
                "primary_skill": "stress:lexical", "skills": ["stress:lexical"], "target_phonemes": [],
                "l1_tags": ctx["l1_tags"](["stress:lexical"]), "level": ctx["level_from_zipf"](z),
                "pair": {"words": [a, b], "contrast": {"a": pat_a, "b": pat_b, "position": "stress"}},
                "tts_text": tts,
                "meta": self.new_meta(lexical_stress={"patterns": [pat_a, pat_b], "primary_syllables": [ps(pa_), ps(pb_)], "kind": label}),
            }
            rows.append(ctx["finish"](item))
        return rows

    # ---------- words
    def word_item(self, c):
        ctx = self.c
        w = c["word"]
        p = ctx["pron"](w)
        prim = c["skill"]
        sk = [prim] + ctx["base_phone_skills"](prim)
        ph = p["us"].split()
        item = {
            "content_id": f"w-{cid_word(w)}", "kind": "word", "text": w, "words": [{"word": w, **p}],
            "phones": {"us": p["us"], "uk": p["uk"]}, "primary_skill": prim, "skills": sk,
            "target_phonemes": ctx["targets"]([prim]),
            "l1_tags": ctx["l1_tags"](sk if prim.startswith(("stress", "rhythm")) else [prim] + ctx["base_phone_skills"](prim)),
            "level": ctx["level_from_zipf"](ctx["zipf"].get(w, c.get("zipf", 3.0))),
        }
        vs = [t for t in ph if is_vowel(t)]
        if prim == "stress:lexical":
            item["meta"] = self.new_meta(lexical_stress={
                "patterns": ["".join(t[-1] for t in vs)], "syllables": len(vs),
                "primary_syllables": [[i + 1 for i, t in enumerate(vs) if t.endswith("1")][0]]})
        else:
            self.check_skill_exercised(prim, [ph], f"word {w}")
            item["meta"] = self.new_meta()
        return ctx["finish"](item)

    def words(self, p1_ids):
        rows, seen = [], set(p1_ids)
        for f in ("words_p2.json", "stress_words.json"):
            for c in json.load(open(os.path.join(SRC, f))):
                cid = f"w-{cid_word(c['word'])}"
                if cid in seen or c["word"] in BLOCK:
                    continue
                seen.add(cid)
                rows.append(self.word_item(c))
        return rows

    # ---------- text items
    def read_lines(self, name):
        out = []
        for line in open(os.path.join(SRC, name), encoding="utf8"):
            if line.strip() and not line.startswith("#"):
                out.append(line.rstrip("\n"))
        return out

    def text_item(self, kind, sk_part, text, prefix, lo, hi, extra_meta=None):
        id_basis = text
        ctx = self.c
        sk = sk_part.split("+")
        prim = sk[0]
        toks = self.parse_tokens(text)
        clean = " ".join(t[0] for t in toks)
        words = []
        for w, var, _ in toks:
            if w not in self.cmu:
                self.errors.append(f"word not in CMUdict: {w} ({text})")
                words.append({"word": w, "us": "AH0", "uk": "AH0", "uk_needs_review": True})
                continue
            if w in BLOCK and not (self.health_ok and w in HEALTH_OK):
                self.errors.append(f"blocked word '{w}': {text}")
            words.append(self.word_entry(w, var))
        n = len(words)
        if not lo <= n <= hi:
            self.errors.append(f"{n} words (need {lo}-{hi}): {text}")
        allsk = list(sk)
        for s in list(sk):
            for b in ctx["base_phone_skills"](s):
                if b not in allsk:
                    allsk.append(b)
        for s in allsk:
            if s not in ctx["skills"]:
                sys.exit(f"unknown skill {s} in: {text}")
        wp = [w["us"].split() for w in words]
        if not prim.startswith(("rhythm", "stress")):
            for s in sk:
                self.check_skill_exercised(s, wp, f"{kind} '{text}'")
        display = re.sub(r"\*+", "", text).strip()
        # the displayed text keeps punctuation; ~N markers are not shown
        display = re.sub(r"~\d", "", display)
        cid = f"{prefix}-" + hashlib.sha1(id_basis.encode()).hexdigest()[:8]
        item = {
            "content_id": cid, "kind": kind, "text": display, "words": words,
            "phones": {"us": " ".join(w["us"] for w in words), "uk": " ".join(w["uk"] for w in words)},
            "primary_skill": prim, "skills": allsk, "target_phonemes": ctx["targets"](sk),
            "l1_tags": ctx["l1_tags"](allsk), "level": self.text_level([w["word"] for w in words], kind),
            "meta": self.new_meta(**(extra_meta or {})),
        }
        return ctx["finish"](item), toks

    def sentences_and_phrases(self, seen):
        s_rows, ph_rows = [], []
        for name, kind, prefix, lo, hi, bucket in (("sentences_p2.txt", "sentence", "s", 4, 12, s_rows), ("phrases_p2.txt", "phrase", "ph", 2, 6, ph_rows)):
            for line in self.read_lines(name):
                sk_part, text = [x.strip() for x in line.split("|", 1)]
                it, _ = self.text_item(kind, sk_part, text, prefix, lo, hi)
                if it["content_id"] in seen:
                    sys.exit(f"duplicate content id for: {text}")
                seen.add(it["content_id"])
                bucket.append(it)
        return s_rows, ph_rows

    def rhythm(self, seen):
        rows = []
        for line in self.read_lines("rhythm_p2.txt"):
            sk_part, text = [x.strip() for x in line.split("|", 1)]
            toks = self.parse_tokens(text)
            marked = any(t[2] for t in toks)
            if marked:
                stressed = [i for i, t in enumerate(toks) if t[2]]
                nuc = [i for i, t in enumerate(toks) if t[2] == 2]
                nuclear = nuc[-1] if nuc else stressed[-1]
            else:
                stressed = [i for i, t in enumerate(toks) if t[0] not in FUNCTION]
                if not stressed:
                    sys.exit(f"no content word: {text}")
                nuclear = stressed[-1]
            it, _ = self.text_item("sentence", sk_part, text, "r", 4, 12, {"sentence_stress": stressed, "nuclear_stress": nuclear})
            if it["content_id"] in seen:
                sys.exit(f"duplicate rhythm id: {text}")
            seen.add(it["content_id"])
            rows.append(it)
        return rows

    # ---------- connected speech
    def connected(self, seen):
        rows = []
        ctx = self.c
        for line in self.read_lines("connected_p2.txt"):
            toks = self.parse_tokens(line)
            n = len(toks)
            words = [t[0] for t in toks]
            strong = [t[2] > 0 for t in toks]
            cit = [ctx["pron"](w, v)["us"].split() for w, v, _ in toks]
            exp = [list(p) for p in cit]
            ann = {"reduction": [], "schwa": [], "elision": [], "assimilation": [], "linking": [], "glide": []}
            done = [False] * n
            # 1. multi-word reductions
            i = 0
            while i < n:
                hit = None
                for k in (3, 2):
                    key = tuple(words[i:i + k])
                    if key in CHUNKS and not any(strong[i:i + k]) and i + k < n + 1:
                        if key[:2] == ("going", "to") and i + 2 < n and words[i + 2] in NOT_AFTER_GOING_TO:
                            continue
                        hit = (k, CHUNKS[key])
                        break
                if hit:
                    k, (ph, label) = hit
                    exp[i] = ph.split()
                    for j in range(i + 1, i + k):
                        exp[j] = []
                    for j in range(i, i + k):
                        done[j] = True
                    ann["reduction"].append({"words": [i, i + k - 1], "form": label})
                    if any(t == "AH0" for t in ph.split()):
                        ann["schwa"].append(i + k - 1)
                    i += k
                else:
                    i += 1
            # 2. weak forms of single function words (not first, not last, not starred)
            for i, w in enumerate(words):
                if done[i] or strong[i] or i == n - 1:
                    continue
                nxt = next((exp[j] for j in range(i + 1, n) if exp[j]), None)
                nxt_vowel = bool(nxt) and is_vowel(nxt[0])
                if w == "the":
                    f = "DH IY0" if nxt_vowel else "DH AH0"
                elif w == "to":
                    f = "T UW0" if nxt_vowel else "T AH0"
                elif w in WEAK and not (i == 0 and w in ("you", "your", "can", "have", "has", "had", "do", "does", "are", "were", "was", "would", "could", "should", "her", "him", "his", "them", "there", "or", "but", "am", "some")):
                    f = WEAK[w]
                else:
                    continue
                if f.split() == cit[i]:
                    continue
                exp[i] = f.split()
                ann["reduction"].append({"words": [i, i], "form": w})
                if any(t in ("AH0", "ER0") for t in f.split()):
                    ann["schwa"].append(i)
            # 3. assimilation: final T/D + you/your
            for i in range(n - 1):
                if words[i + 1] in ("you", "your") and not strong[i + 1] and exp[i] and exp[i + 1] and exp[i][-1] in ("T", "D") and not done[i + 1]:
                    exp[i][-1] = "CH" if exp[i][-1] == "T" else "JH"
                    exp[i + 1] = ["AH0"] if words[i + 1] == "you" else ["ER0"]
                    ann["assimilation"].append({"words": [i, i + 1], "form": "T+you->CH" if exp[i][-1] == "CH" else "D+you->JH"})
                    if (i + 1) not in ann["schwa"]:
                        ann["schwa"].append(i + 1)
            # 4. elision of a final T/D inside a consonant cluster before a consonant
            for i in range(n - 1):
                ph = exp[i]
                nxt = next((exp[j] for j in range(i + 1, n) if exp[j]), None)
                if len(ph) >= 3 and nxt and not is_vowel(nxt[0]) and not strong[i] and not done[i]:
                    last, prev = ph[-1], base(ph[-2])
                    if (last == "T" and prev in ("S", "K", "P", "F")) or (last == "D" and prev in ("N", "L")):
                        if not is_vowel(ph[-2]):
                            exp[i] = ph[:-1]
                            ann["elision"].append({"words": [i], "dropped": last})
            # 5. linking and glide insertion between neighbouring non-empty words
            live = [i for i in range(n) if exp[i]]
            for a, b in zip(live, live[1:]):
                l, f = exp[a][-1], exp[b][0]
                if not is_vowel(f):
                    continue
                if not is_vowel(l):
                    ann["linking"].append([a, b])
                elif base(l) in ("IY", "EY", "AY", "OY") or (base(l) in ("UW", "OW", "AW")):
                    g = "Y" if base(l) in ("IY", "EY", "AY", "OY") else "W"
                    exp[a] = exp[a] + [g]
                    ann["glide"].append({"after": a, "glide": g})
            changed = {k: v for k, v in ann.items() if v}
            if not changed:
                self.errors.append(f"connected-speech line has no phenomenon: {line}")
                continue
            types = [k for k in ("linking", "glide", "reduction", "schwa", "elision", "assimilation") if k in changed]
            expected = " ".join(" ".join(p) for p in exp if p)
            for t in expected.split():
                if base(t) not in ctx["PHONES"] or (is_vowel(t) and t[-1] not in "012") or (not is_vowel(t) and t[-1] in "012"):
                    sys.exit(f"bad expected phone {t} in {line}")
            kind = "phrase" if n <= 5 else "sentence"
            extra = ["phone:AH@unstressed"] if "schwa" in changed and any("AH0" in c for c in cit) else []
            sk_part = "+".join(["rhythm:sentence"] + extra)
            text = re.sub(r"\*+", "", line).strip()
            text = re.sub(r"~\d", "", text)
            it, _ = self.text_item(kind, sk_part, line, "cs", 2, 12, {"connected_speech": {**changed, "types": types, "expected_phones": {"us": expected}}})
            if it["content_id"] in seen:
                sys.exit(f"duplicate connected-speech item: {line}")
            seen.add(it["content_id"])
            rows.append(it)
        return rows

    # ---------- perception (listen and pick)
    def perception(self, pair_rows, cap_per_skill):
        ctx = self.c
        by = {}
        for r in pair_rows:
            if r["primary_skill"].startswith("stress"):
                continue
            by.setdefault(r["primary_skill"], []).append(r)
        rows = []
        for sk, lst in sorted(by.items()):
            lst = sorted(lst, key=lambda r: hashlib.sha1(("pc" + r["content_id"]).encode()).hexdigest())
            for r in lst[:cap_per_skill]:
                a, b = r["pair"]["words"]
                h = int(hashlib.sha1(("ans" + r["content_id"]).encode()).hexdigest(), 16)
                ans = (a, b)[h % 2]
                ok_words = []
                for cand in (a, b):
                    w_ = next(x for x in r["words"] if x["word"] == cand)
                    if r["primary_skill"].startswith("contrast:"):
                        ok = any(self.stressed_has(w_["us"].split(), X) for X in r["target_phonemes"])
                    else:
                        n0 = len(self.errors)
                        self.check_skill_exercised(r["primary_skill"], [w_["us"].split()], "perception")
                        ok = len(self.errors) == n0
                        del self.errors[n0:]
                    if ok:
                        ok_words.append(cand)
                if not ok_words:
                    continue  # no single word of the pair exercises every skill: no perception item
                if ans not in ok_words:
                    ans = ok_words[0]
                other = b if ans == a else a
                choices = [a, b] if (h // 2) % 2 == 0 else [b, a]
                w = next(x for x in r["words"] if x["word"] == ans)
                sk_ok = [r["primary_skill"]]
                for sk in r["skills"][1:]:
                    n0 = len(self.errors)
                    self.check_skill_exercised(sk, [w["us"].split()], "perception")
                    if len(self.errors) == n0:
                        sk_ok.append(sk)
                    del self.errors[n0:]
                item = {
                    "content_id": f"pc-{cid_word(ans)}-{cid_word(other)}", "kind": "perception", "text": ans, "words": [dict(w)],
                    "phones": {"us": w["us"], "uk": w["uk"]}, "primary_skill": r["primary_skill"], "skills": sk_ok,
                    "target_phonemes": r["target_phonemes"], "l1_tags": r["l1_tags"], "level": r["level"], "pair": r["pair"],
                    "meta": self.new_meta(choices=choices, answer_index=choices.index(ans)),
                }
                rows.append(ctx["finish"](item))
        return rows

    # ---------- healthcare and workplace track (FIX-020). Every row is a draft: meta.track/theme + needs_review.
    def health_meta(self, track_theme):
        track, theme = [x.strip() for x in track_theme.split("/", 1)]
        if track not in ("healthcare", "workplace"):
            self.errors.append(f"bad track {track_theme}")
        return {"track": track, "theme": theme, "needs_review": ["native_speaker", "clinician"] if track == "healthcare" else ["native_speaker"]}

    def health(self, seen):
        """Returns (words, phrases, sentences) from bank_src/health_{words.json,phrases.txt,sentences.txt}."""
        words, phrases, sentences = [], [], []
        self.health_ok = True
        for c in json.load(open(os.path.join(SRC, "health_words.json"))):
            cid = f"w-{cid_word(c['word'])}"
            if cid in seen:
                continue  # already in the bank (an existing, untagged item is reused by the courses)
            seen.add(cid)
            it = self.word_item(c)
            it["meta"].update(self.health_meta(c["track"]))
            words.append(it)
        for name, kind, prefix, lo, hi, bucket in (("health_phrases.txt", "phrase", "ph", 2, 6, phrases), ("health_sentences.txt", "sentence", "s", 4, 12, sentences)):
            for line in self.read_lines(name):
                sk_part, tt, text = [x.strip() for x in line.split("|", 2)]
                extra = self.health_meta(tt)
                this_prefix = prefix
                if kind == "sentence" and sk_part.split("+")[0].startswith("rhythm"):
                    toks = self.parse_tokens(text)
                    stressed = [i for i, t in enumerate(toks) if t[0] not in FUNCTION]
                    if not stressed:
                        sys.exit(f"no content word: {text}")
                    extra.update({"sentence_stress": stressed, "nuclear_stress": stressed[-1]})
                    this_prefix = "r"
                it, _ = self.text_item(kind, sk_part, text, this_prefix, lo, hi, extra)
                if it["content_id"] in seen:
                    sys.exit(f"duplicate content id for: {text}")
                seen.add(it["content_id"])
                bucket.append(it)
        self.health_ok = False
        return words, phrases, sentences
