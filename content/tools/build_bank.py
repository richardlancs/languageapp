#!/usr/bin/env python3
"""Build content/bank/*.jsonl from the reviewed selections in bank_src/.

Needs: pip install pyyaml  (no wordfreq: zipf values are cached in bank_src/zipf.json)
Inputs: bank_src/{pairs.json,words.json,sentences.txt,zipf.json,pron_overrides.json},
        content/{skills.yaml,l1_profiles/*.yaml}, CMUdict (CMUDICT env var).
Phase 2 adds bank_src/{pairs_p2,words_p2,stress_words,manual_pairs_p2}.json and the hand-written
        {sentences_p2,phrases_p2,rhythm_p2,connected_p2}.txt, built by p2_items.py (Phase 1 rows come first and are unchanged).
Outputs (all committed): content/bank/{minimal_pairs,words,sentences,phrases,perception}.jsonl, lexicon_subset.json,
        coverage.json, COVERAGE.md.  Deterministic: same inputs give byte-identical output.
Exit code 1 when any phoneme x L1 coverage cell is below 20 items (the report is still written).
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
import p2_items  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
CONTENT = os.path.dirname(HERE)
SRC = os.path.join(HERE, "bank_src")
OUT = os.environ.get("BANK_OUT") or os.path.join(CONTENT, "bank")  # BANK_OUT: build somewhere else (see content/bank/README.md, healthcare track)
# Namespace for stable item IDs: uuid5(NS, content_id). Never change it, or every item gets a new ID.
NS = uuid.uuid5(uuid.NAMESPACE_DNS, "bank.content.clearspeak.invalid")
MIN_CELL = 20  # every (phone, L1) cell needs at least this many items
PERCEPTION_CAP = 12  # perception items per contrast skill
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
    zipf.update(json.load(open(os.path.join(SRC, "zipf_p2.json"))))
    hz = os.path.join(SRC, "zipf_health.json")
    if os.path.exists(hz):  # estimates for the healthcare/workplace track (wordfreq was not available)
        zipf.update({k: v for k, v in json.load(open(hz)).items() if k not in zipf})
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

    variant_prons = {}  # (word, idx) -> entry, for words used with a non-default CMUdict variant

    def pron(word, variant=None):
        w = word.lower()
        if w not in cmu:
            sys.exit(f"word not in CMUdict: {w}")
        if variant is not None:
            if (w, variant) not in variant_prons:
                us = cmu[w][variant]
                uk, _ = uk_variant(w, us)
                variant_prons[(w, variant)] = {"us": " ".join(us), "uk": " ".join(uk), "uk_needs_review": True}
            default = pron(w)
            if variant_prons[(w, variant)]["us"] == default["us"]:
                return default
            return variant_prons[(w, variant)]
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

    def want_variant(w, idx):
        """Make CMUdict variant idx the default pronunciation of w (only before w has been used with another one)."""
        if overrides.get(w, 0) == idx and w not in used_words:
            return
        if w in used_words:
            if used_words[w]["us"] != " ".join(cmu[w][idx]):
                sys.exit(f"{w}: variant {idx} wanted but the word is already used with {used_words[w]['us']}")
            return
        overrides[w] = idx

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

    # ================= Phase 2 rows (appended after the frozen Phase 1 rows) =================
    uuid_of = lambda cid: str(uuid.uuid5(NS, cid))  # noqa: E731
    PHONES = "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH".split()
    ctx = {
        "cmu": cmu, "pron": pron, "want_variant": want_variant, "skills": skills, "zipf": zipf, "finish": finish,
        "l1_tags": l1_tags, "targets": targets, "base_phone_skills": base_phone_skills, "level_from_zipf": level_from_zipf,
        "LEVELS": LEVELS, "uk_variant": uk_variant, "uuid_of": uuid_of, "PHONES": set(PHONES),
        "note_variant": lambda w, idx, entry: variant_notes.setdefault(w, {}).__setitem__(str(idx), {"us": entry["us"], "uk": entry["uk"]}),
    }
    variant_notes = {}
    bld = p2_items.Builder(ctx)
    p1_pair_ids = {r["content_id"] for r in mp_rows}
    p1_word_ids = {r["content_id"] for r in w_rows}
    mp2 = bld.pairs(p1_pair_ids)
    sp2 = bld.stress_pairs()
    w2 = bld.words(p1_word_ids)
    seen = {r["content_id"] for r in s_rows}
    s2, ph2 = bld.sentences_and_phrases(seen)
    rh2 = bld.rhythm(seen)
    cs2 = bld.connected(seen)
    hw, hph, hs = bld.health(seen | {r["content_id"] for r in w_rows + w2})
    cs_sent = [r for r in cs2 if r["kind"] == "sentence"]
    cs_phr = [r for r in cs2 if r["kind"] == "phrase"]
    if bld.errors:
        sys.exit("\n".join(bld.errors))
    pc_rows = bld.perception(mp_rows + mp2, PERCEPTION_CAP)
    mp_all = mp_rows + mp2 + sp2
    w_all = w_rows + w2 + hw
    s_all = s_rows + s2 + rh2 + cs_sent + hs
    ph_all = ph2 + cs_phr + hph
    ids = [r["content_id"] for r in mp_all + w_all + s_all + ph_all + pc_rows]
    dup = [k for k, v in Counter(ids).items() if v > 1]
    if dup:
        sys.exit(f"duplicate content ids: {dup[:10]}")

    os.makedirs(OUT, exist_ok=True)
    jl(os.path.join(OUT, "minimal_pairs.jsonl"), mp_all)
    jl(os.path.join(OUT, "words.jsonl"), w_all)
    jl(os.path.join(OUT, "sentences.jsonl"), s_all)
    jl(os.path.join(OUT, "phrases.jsonl"), ph_all)
    jl(os.path.join(OUT, "perception.jsonl"), pc_rows)
    lex = dict(sorted(used_words.items()))
    for w, vs in variant_notes.items():
        lex.setdefault(w, pron(w))
        lex[w] = dict(lex[w], variants=dict(sorted(vs.items())))
    for (w, idx), e in sorted(variant_prons.items()):
        if e["us"] != lex[w]["us"]:
            lex[w] = dict(lex[w], variants={**lex[w].get("variants", {}), str(idx): {"us": e["us"], "uk": e["uk"]}})
    json.dump(dict(sorted(lex.items())), open(os.path.join(OUT, "lexicon_subset.json"), "w"), indent=0, sort_keys=False)

    # ---- coverage report
    allrows = mp_all + w_all + s_all + ph_all + pc_rows
    KINDS = ["minimal_pair", "word", "phrase", "sentence", "perception"]
    kinds = Counter(r["kind"] for r in allrows)
    # phones that some high/medium profile entry flags for an L1 (an item must carry the L1 tag to count for a flagged phone)
    flagged = {l: set() for l in L1S}
    for l1 in L1S:
        prof = yaml.safe_load(open(os.path.join(CONTENT, "l1_profiles", f"{l1}.yaml"), encoding="utf8"))
        for sec in ("substitutions", "deletions", "insertions", "vowel_mergers", "distortions"):
            for e in prof.get(sec, []) or []:
                if rank[e["likelihood"]] >= 1:
                    flagged[l1].update(([e["target"]] if e.get("target") else []) + list(e.get("pair", []) or []))
    phones_all = PHONES

    def counts_for(r, p, l1):
        return p in r["target_phonemes"] and (l1 in r["l1_tags"] or p not in flagged[l1])

    cells = {p: {l: sum(1 for r in allrows if counts_for(r, p, l)) for l in L1S} for p in phones_all}
    tagged = {p: {l: sum(1 for r in allrows if p in r["target_phonemes"] and l in r["l1_tags"]) for l in L1S} for p in phones_all}
    min_cell = min(v for row in cells.values() for v in row.values())
    low = [f"{p}/{l}={v}" for p, row in cells.items() for l, v in row.items() if v < MIN_CELL]
    per_l1 = {l: Counter(r["kind"] for r in allrows if l in r["l1_tags"]) for l in L1S}
    per_ph = defaultdict(Counter)
    for r in allrows:
        for p in r["target_phonemes"]:
            per_ph[p][r["kind"]] += 1
    per_skill = Counter(r["primary_skill"] for r in allrows)
    levels = Counter(r["level"] for r in allrows)
    gaps = {
        "phonemes_with_no_target_item": [p for p in phones_all if p not in per_ph],
        "phonemes_under_5_target_items": [p for p in phones_all if 0 < sum(per_ph[p].values()) < 5],
        "coverage_cells_below_minimum": low,
    }
    thin = defaultdict(list)
    for sid, d in skill_l1.items():
        n = sum(1 for r in allrows if sid in r["skills"])
        if n < 3:
            for l1, rk in d.items():
                if rk == 2:
                    thin[l1].append(f"{sid} ({n})")
    gaps["high_likelihood_l1_skills_with_under_3_items"] = {k: sorted(v) for k, v in sorted(thin.items())}
    pair_counts = Counter(r["primary_skill"] for r in mp_all)
    gaps["minimal_pair_skills_under_8_pairs"] = [f"{k}: {v}" for k, v in sorted(pair_counts.items()) if v < 8]
    cs_types = Counter(t for r in allrows for t in (r.get("meta", {}).get("connected_speech", {}) or {}).get("types", []))
    cov = {
        "min_cell_required": MIN_CELL, "min_cell": min_cell,
        "total_items": len(allrows),
        "counts_per_kind": {k: kinds[k] for k in KINDS},
        "counts_per_level": dict(sorted(levels.items())),
        "counts_per_l1": {k: {kk: v[kk] for kk in KINDS} | {"total": sum(v.values())} for k, v in per_l1.items()},
        "counts_per_target_phoneme": {p: {k: per_ph[p][k] for k in KINDS} | {"total": sum(per_ph[p].values())} for p in phones_all},
        "coverage_matrix": cells, "coverage_matrix_l1_tagged_only": tagged,
        "flagged_phones_per_l1": {l: sorted(v) for l, v in flagged.items()},
        "counts_per_primary_skill": dict(sorted(per_skill.items())),
        "special_items": {
            "lexical_stress_words": sum(1 for r in w_all if r["primary_skill"] == "stress:lexical"),
            "lexical_stress_pairs": sum(1 for r in mp_all if r["primary_skill"] == "stress:lexical"),
            "sentence_stress_items": sum(1 for r in allrows if "sentence_stress" in r.get("meta", {})),
            "connected_speech_items": sum(1 for r in allrows if "connected_speech" in r.get("meta", {})),
            "connected_speech_types": dict(sorted(cs_types.items())),
        },
        "gaps": gaps,
        "notes": [
            "UK phones are derived by rule from CMUdict (content/lexicon.md) and every one needs human review.",
            "All Phase 2 items carry meta.review_status=pending: sentences, phrases and connected-speech phones were drafted by an AI and need human review before release.",
            "Perception items are generated from minimal pairs (up to %d per contrast skill)." % PERCEPTION_CAP,
            "L1 tags come from the L1 profiles' high/medium entries, which are pending teacher review.",
            "A cell (phone, L1) counts items that target the phone and either carry the L1 tag or target a phone that no high/medium profile entry flags for that L1 (general practice).",
        ],
    }
    json.dump(cov, open(os.path.join(OUT, "coverage.json"), "w"), indent=1)
    md = ["# Bank coverage (generated by content/tools/build_bank.py; do not edit)", ""]
    md.append(f"Total items: **{len(allrows)}**. Smallest phoneme x L1 cell: **{min_cell}** (minimum required: {MIN_CELL}).\n")
    md.append("| kind | items |\n|---|---|")
    md += [f"| {k} | {kinds[k]} |" for k in KINDS]
    sp = cov["special_items"]
    md += ["", "Special items: " + ", ".join(f"{k}={v}" for k, v in sp.items() if k != "connected_speech_types") + f"; connected-speech phenomena {sp['connected_speech_types']}."]
    md += ["", "## Per L1 (items tagged for the L1; an item can carry several tags)", "", "| L1 | pairs | words | phrases | sentences | perception | total |", "|---|---|---|---|---|---|---|"]
    for l1 in L1S:
        c = per_l1[l1]
        md.append(f"| {l1} | {c['minimal_pair']} | {c['word']} | {c['phrase']} | {c['sentence']} | {c['perception']} | {sum(c.values())} |")
    md += ["", f"## Coverage matrix: items per target phoneme x L1 (every cell must be >= {MIN_CELL})", "",
           "| phone | " + " | ".join(L1S) + " | min |", "|---|" + "---|" * (len(L1S) + 1)]
    for p in phones_all:
        row = cells[p]
        md.append(f"| {p} | " + " | ".join(str(row[l]) for l in L1S) + f" | {min(row.values())} |")
    md += ["", "## Per target phoneme (all L1s)", "", "| phone | pairs | words | phrases | sentences | perception | total |", "|---|---|---|---|---|---|---|"]
    for p in phones_all:
        c = per_ph[p]
        md.append(f"| {p} | {c['minimal_pair']} | {c['word']} | {c['phrase']} | {c['sentence']} | {c['perception']} | {sum(c.values())} |")
    md += ["", "## Minimal pairs per primary skill", "", " ".join(f"{k}={v}" for k, v in sorted(pair_counts.items())), ""]
    md += ["## CEFR levels", "", " ".join(f"{k}={v}" for k, v in sorted(levels.items())), "", "## Gaps", ""]
    for k, v in gaps.items():
        md.append(f"- **{k}**: {json.dumps(v, ensure_ascii=False)}")
    md += ["", "## Notes", ""] + [f"- {n}" for n in cov["notes"]]
    open(os.path.join(OUT, "COVERAGE.md"), "w").write("\n".join(md) + "\n")
    print(dict(kinds), "total", len(allrows), "min cell", min_cell, "words in lexicon subset:", len(used_words))
    if low:
        print("COVERAGE FAILURE, cells below", MIN_CELL, low, file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
