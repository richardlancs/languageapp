#!/usr/bin/env python3
"""Build content/bank/*.jsonl from the reviewed selections in bank_src/.

Needs: pip install pyyaml  (no wordfreq: zipf values are cached in bank_src/zipf.json)
Inputs: bank_src/{pairs.json,words.json,sentences.txt,zipf.json,pron_overrides.json},
        content/{skills.yaml,l1_profiles/*.yaml}, CMUdict (CMUDICT env var).
Outputs (all committed): content/bank/{minimal_pairs,words,sentences}.jsonl, lexicon_subset.json,
        coverage.json, COVERAGE.md.  Deterministic: same inputs give byte-identical output.
"""
import hashlib
import json
import os
import re
import sys
import uuid
from collections import Counter, defaultdict

import yaml

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bank_lib import base, is_vowel, load_cmudict, uk_variant  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
CONTENT = os.path.dirname(HERE)
SRC = os.path.join(HERE, "bank_src")
OUT = os.path.join(CONTENT, "bank")
# Namespace for stable item IDs: uuid5(NS, content_id). Never change it, or every item gets a new ID.
NS = uuid.uuid5(uuid.NAMESPACE_DNS, "bank.content.clearspeak.invalid")
LEVELS = ["A1", "A2", "B1", "B2", "C1", "C2"]
L1S = ["zh", "yue", "ja", "ko", "vi", "hi"]
STOPWORDS = set("a an the of to and in on at by for with from is are was were be it its he she we you they i me my your his her our their this that these those do does did have has had not no".split())


def jl(path, rows):
    with open(path, "w", encoding="utf8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=False) + "\n")


def main():
    cmu = load_cmudict()
    skills_doc = yaml.safe_load(open(os.path.join(CONTENT, "skills.yaml"), encoding="utf8"))
    skills = {s["id"]: s for s in skills_doc["skills"]}
    zipf = json.load(open(os.path.join(SRC, "zipf.json")))
    ov_path = os.path.join(SRC, "pron_overrides.json")
    overrides = json.load(open(ov_path)) if os.path.exists(ov_path) else {}

    # ---- L1 map: skill -> {l1: best likelihood} (high and medium only)
    rank = {"high": 2, "medium": 1, "low": 0}
    skill_l1 = defaultdict(dict)

    def mark(skill, l1, lik):
        if skill in skills and rank[lik] >= 1:
            skill_l1[skill][l1] = max(skill_l1[skill].get(l1, 0), rank[lik])

    for l1 in L1S:
        prof = yaml.safe_load(open(os.path.join(CONTENT, "l1_profiles", f"{l1}.yaml"), encoding="utf8"))
        for sec in ("substitutions", "deletions", "insertions", "vowel_mergers", "distortions", "prosody"):
            for e in prof.get(sec, []) or []:
                lik = e["likelihood"]
                keys = [e.get("skill")] + list(e.get("also_skills", []) or [])
                tg = e.get("target")
                ctx = e.get("context")
                phs = [tg] if tg else []
                phs += list(e.get("pair", []) or [])
                for p in phs:
                    keys.append(f"phone:{p}")
                    if ctx and sec != "insertions":
                        keys.append(f"phone:{p}@{ctx}")
                for k in keys:
                    if k:
                        mark(k, l1, lik)

    def l1_tags(skill_ids):
        t = set()
        for s in skill_ids:
            t.update(skill_l1.get(s, {}))
        return [l for l in L1S if l in t]

    # ---- pronunciation helpers
    used_words = {}

    def pron(word):
        w = word.lower()
        if w not in cmu:
            sys.exit(f"word not in CMUdict: {w}")
        if w in used_words:
            return used_words[w]
        o = overrides.get(w)
        if isinstance(o, int):
            us = cmu[w][o]
        elif isinstance(o, str):
            us = o.split()
        else:
            us = cmu[w][0]
        uk, changed = uk_variant(w, us)
        entry = {"us": " ".join(us), "uk": " ".join(uk), "uk_needs_review": True}
        used_words[w] = entry
        return entry

    def level_from_zipf(z):
        return "A1" if z >= 5.0 else "A2" if z >= 4.6 else "B1" if z >= 4.1 else "B2" if z >= 3.7 else "C1"

    def slug(skill):
        return re.sub(r"[^a-z0-9]+", "-", skill.lower().replace("phone:", "").replace("contrast:", "").replace("stress:", "str-").replace("rhythm:", "rhy-")).strip("-")

    def with_phones(skill_id):
        return [p for p in skills[skill_id]["phonemes"]]

    def base_phone_skills(skill_id):
        out = []
        m = re.match(r"phone:([A-Z]+)@", skill_id)
        if m and f"phone:{m.group(1)}" in skills:
            out.append(f"phone:{m.group(1)}")
        m = re.match(r"contrast:([A-Z]+)-([A-Z]+)", skill_id)
        if m:
            out += [f"phone:{x}" for x in m.groups() if f"phone:{x}" in skills]
        return out

    counters = Counter()

    def make_id(prefix):
        counters[prefix] += 1
        return f"{prefix}-{counters[prefix]:04d}"

    def finish(item):
        item["id"] = str(uuid.uuid5(NS, item["content_id"]))
        item["reference_audio"] = ["us", "uk"]  # accents that need reference audio (files: ml/tts/generate.py)
        return item

    def targets(skill_ids):
        ph = []
        for s in skill_ids:
            for p in skills[s]["phonemes"]:
                if p not in ph:
                    ph.append(p)
        return ph

    # ---- minimal pairs
    pairs = json.load(open(os.path.join(SRC, "pairs.json")))
    # stable order: by skill then by words
    pairs.sort(key=lambda c: (c["skill"], c["contrast"][0], c["contrast"][1] or "", c["a"], c["b"]))
    mp_rows = []
    for c in pairs:
        a, b = c["a"], c["b"]
        pa, pb = pron(a), pron(b)
        prim = c["skill"]
        sk = [prim]
        for s in base_phone_skills(prim):
            sk.append(s)
        if c["contrast"][1] is None:
            ctxs = [f"phone:{c['contrast'][0]}"]
            sk = [prim] + [x for x in ctxs if x in skills and x != prim]
        # coda-position pairs also exercise the coda skill if present
        if c["position"] == "coda":
            for p in c["contrast"]:
                if p and f"phone:{p}@coda" in skills and f"phone:{p}@coda" not in sk:
                    sk.append(f"phone:{p}@coda")
        cid = f"mp-{a}-{b}"
        z = zipf.get(a, 3.0)
        z = min(z, zipf.get(b, 3.0))
        item = {
            "content_id": cid,
            "kind": "minimal_pair",
            "text": f"{a} / {b}",
            "words": [{"word": a, **pa}, {"word": b, **pb}],
            "phones": {"us": f"{pa['us']} / {pb['us']}", "uk": f"{pa['uk']} / {pb['uk']}"},
            "primary_skill": prim,
            "skills": sk,
            "target_phonemes": [p for p in c["contrast"] if p],
            "l1_tags": l1_tags([prim]),
            "level": level_from_zipf(z),
            "pair": {"words": [a, b], "contrast": {"a": c["contrast"][0], "b": c["contrast"][1], "position": c["position"]}},
        }
        mp_rows.append(finish(item))

    # ---- words
    wl = json.load(open(os.path.join(SRC, "words.json")))
    wl.sort(key=lambda c: (c["skill"], c["word"]))
    w_rows = []
    for c in wl:
        w = c["word"]
        p = pron(w)
        prim = c["skill"]
        sk = [prim] + base_phone_skills(prim)
        cid = f"w-{w}"
        item = {
            "content_id": cid, "kind": "word", "text": w,
            "words": [{"word": w, **p}],
            "phones": {"us": p["us"], "uk": p["uk"]},
            "primary_skill": prim, "skills": sk,
            "target_phonemes": targets([prim]),
            "l1_tags": l1_tags(sk if prim.startswith(("stress", "rhythm")) else [prim] + base_phone_skills(prim)),
            "level": level_from_zipf(zipf.get(w, c.get("zipf", 3.0))),
        }
        w_rows.append(finish(item))

    # ---- sentences
    s_rows = []
    lines = [l.rstrip("\n") for l in open(os.path.join(SRC, "sentences.txt"), encoding="utf8") if l.strip() and not l.startswith("#")]
    for line in lines:
        sk_part, text = [x.strip() for x in line.split("|", 1)]
        sk = sk_part.split("+")
        prim = sk[0]
        toks = re.findall(r"[A-Za-z']+", text)
        words = [{"word": t.lower(), **pron(t)} for t in toks]
        n = len(words)
        assert 4 <= n <= 12, (n, text)
        content = [zipf.get(w["word"], 3.0) for w in words if w["word"] not in STOPWORDS] or [5.0]
        lv = LEVELS.index(level_from_zipf(min(content)))
        if n > 8:
            lv = max(lv, 1)
        if n > 10:
            lv = max(lv, 2)
        allsk = list(sk)
        for s in list(sk):
            for b in base_phone_skills(s):
                if b not in allsk:
                    allsk.append(b)
        cid = "s-" + hashlib.sha1(text.encode()).hexdigest()[:8]
        item = {
            "content_id": cid, "kind": "sentence", "text": text,
            "words": words,
            "phones": {"us": " ".join(w["us"] for w in words), "uk": " ".join(w["uk"] for w in words)},
            "primary_skill": prim, "skills": allsk,
            "target_phonemes": targets(sk),
            "l1_tags": l1_tags(allsk),
            "level": LEVELS[lv],
        }
        s_rows.append(finish(item))

    os.makedirs(OUT, exist_ok=True)
    jl(os.path.join(OUT, "minimal_pairs.jsonl"), mp_rows)
    jl(os.path.join(OUT, "words.jsonl"), w_rows)
    jl(os.path.join(OUT, "sentences.jsonl"), s_rows)
    json.dump(dict(sorted(used_words.items())), open(os.path.join(OUT, "lexicon_subset.json"), "w"), indent=0, sort_keys=False)

    # ---- coverage report
    allrows = mp_rows + w_rows + s_rows
    kinds = Counter(r["kind"] for r in allrows)
    per_l1 = {k: Counter(r["kind"] for r in allrows if l in r["l1_tags"]) for k, l in [(l, l) for l in L1S]}
    per_ph = defaultdict(Counter)
    for r in allrows:
        for p in r["target_phonemes"]:
            per_ph[p][r["kind"]] += 1
    per_skill = Counter(r["primary_skill"] for r in allrows)
    levels = Counter(r["level"] for r in allrows)
    phones_all = [p for p in "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH".split()]
    gaps = {
        "phonemes_with_no_target_item": [p for p in phones_all if p not in per_ph],
        "phonemes_under_5_target_items": [p for p in phones_all if 0 < sum(per_ph[p].values()) < 5],
    }
    # high-likelihood L1 skills with fewer than 3 primary items
    thin = defaultdict(list)
    for sid, d in skill_l1.items():
        n = sum(1 for r in allrows if sid in r["skills"])
        if n < 3:
            for l1, rk in d.items():
                if rk == 2:
                    thin[l1].append(f"{sid} ({n})")
    gaps["high_likelihood_l1_skills_with_under_3_items"] = {k: sorted(v) for k, v in sorted(thin.items())}
    gaps["minimal_pair_contrasts_under_quota"] = [
        f"{k}: {v}" for k, v in sorted(Counter(r["primary_skill"] for r in mp_rows).items()) if v < 5
    ]
    cov = {
        "counts_per_kind": dict(kinds), "counts_per_level": dict(sorted(levels.items())),
        "counts_per_l1": {k: dict(v) | {"total": sum(v.values())} for k, v in per_l1.items()},
        "counts_per_target_phoneme": {p: dict(per_ph[p]) | {"total": sum(per_ph[p].values())} for p in phones_all},
        "counts_per_primary_skill": dict(sorted(per_skill.items())),
        "gaps": gaps,
        "notes": [
            "UK phones are derived by rule from CMUdict (content/lexicon.md) and every one needs human review.",
            "No perception (listen-and-pick) items yet: they can be generated from minimal pairs at serve time.",
            "L1 tags come from the L1 profiles' high/medium entries, which are pending teacher review.",
        ],
    }
    json.dump(cov, open(os.path.join(OUT, "coverage.json"), "w"), indent=1)
    md = ["# Seed bank coverage (generated by content/tools/build_bank.py; do not edit)", ""]
    md.append("| kind | items |\n|---|---|")
    md += [f"| {k} | {v} |" for k, v in kinds.items()]
    md += ["", "## Per L1 (items tagged for the L1; an item can carry several tags)", "", "| L1 | pairs | words | sentences | total |", "|---|---|---|---|---|"]
    for l1 in L1S:
        c = per_l1[l1]
        md.append(f"| {l1} | {c['minimal_pair']} | {c['word']} | {c['sentence']} | {sum(c.values())} |")
    md += ["", "## Per target phoneme", "", "| phone | pairs | words | sentences | total |", "|---|---|---|---|---|"]
    for p in phones_all:
        c = per_ph[p]
        md.append(f"| {p} | {c['minimal_pair']} | {c['word']} | {c['sentence']} | {sum(c.values())} |")
    md += ["", "## CEFR levels", "", " ".join(f"{k}={v}" for k, v in sorted(levels.items())), "", "## Gaps", ""]
    for k, v in gaps.items():
        md.append(f"- **{k}**: {json.dumps(v, ensure_ascii=False)}")
    md += ["", "## Notes", ""] + [f"- {n}" for n in cov["notes"]]
    open(os.path.join(OUT, "COVERAGE.md"), "w").write("\n".join(md) + "\n")
    print(dict(kinds), "words in lexicon subset:", len(used_words))


if __name__ == "__main__":
    main()
