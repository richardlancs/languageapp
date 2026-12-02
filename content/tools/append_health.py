#!/usr/bin/env python3
"""Append the healthcare/workplace track rows (meta.track) from a fresh build to the committed bank, leaving every existing line untouched.

    BANK_OUT=/tmp/bank python3 build_bank.py      # builds the whole bank somewhere else (needs CMUDICT, pyyaml)
    python3 append_health.py /tmp/bank            # appends the new rows, new lexicon words and the coverage report

Why not just rebuild in place: a few committed rows were patched by hand after the build (for example the practise -> practice
spelling fix kept its content ID), so a full rebuild would change IDs. Re-running this script is idempotent.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BANK = os.path.join(os.path.dirname(HERE), "bank")
FILES = ["words.jsonl", "phrases.jsonl", "sentences.jsonl"]


def rows(path):
    with open(path, encoding="utf8") as f:
        return [json.loads(l) for l in f if l.strip()]


def main():
    src = sys.argv[1]
    added = 0
    for f in FILES:
        have = {r["content_id"] for r in rows(os.path.join(BANK, f))}
        new = [r for r in rows(os.path.join(src, f)) if r.get("meta", {}).get("track") and r["content_id"] not in have]
        with open(os.path.join(BANK, f), "a", encoding="utf8") as out:
            for r in new:
                out.write(json.dumps(r, ensure_ascii=False) + "\n")
        added += len(new)
        print(f, "+", len(new))
    lex_path = os.path.join(BANK, "lexicon_subset.json")
    lex = json.load(open(lex_path))
    new_lex = json.load(open(os.path.join(src, "lexicon_subset.json")))
    miss = {w: e for w, e in new_lex.items() if w not in lex}
    if miss:
        lex.update(miss)
        json.dump(dict(sorted(lex.items())), open(lex_path, "w"), indent=0, sort_keys=False)
    print("lexicon +", len(miss))
    for f in ("coverage.json", "COVERAGE.md"):
        with open(os.path.join(src, f), "rb") as a, open(os.path.join(BANK, f), "wb") as b:
            b.write(a.read())


if __name__ == "__main__":
    main()
