#!/usr/bin/env python3
"""Static DSAR coverage check across migration directories (any branch).

Usage: check_dsar_coverage.py [MIGRATIONS_DIR ...]
Default: crates/store/migrations of this checkout. Pass sibling worktrees' dirs to check
Phase 3 branches before they are merged. Parses CREATE TABLE blocks; a table with a
user_id / attempt_id / conversation_id column (or an FK to users/attempts/conversations)
must be in EXPORT_TABLES (or EXPORT_EXEMPT) and DELETE_ORDER (or ANONYMISE_TABLES) in
crates/dsar/src/lib.rs. Exit 1 on any gap.
"""
import pathlib, re, sys

root = pathlib.Path(__file__).resolve().parents[2]
lib = (root / "crates/dsar/src/lib.rs").read_text()

def const_list(name):
    m = re.search(r"pub const %s: &\[[^\]]*?\] = &\[(.*?)\];" % name, lib, re.S)
    return set(re.findall(r'"([a-z_0-9]+)"', m.group(1))) if m else set()

export = const_list("EXPORT_TABLES")
exempt = {m for m in re.findall(r'\(\s*"([a-z_0-9]+)",', re.search(r"pub const EXPORT_EXEMPT.*?\n\];", lib, re.S).group(0))}
delete = const_list("DELETE_ORDER") | const_list("ANONYMISE_TABLES") | {"dsar_jobs"}

dirs = [pathlib.Path(a) for a in sys.argv[1:]] or [root / "crates/store/migrations"]
tables = {}
for d in dirs:
    for f in sorted(d.glob("*.sql")):
        sql = re.sub(r"--[^\n]*", "", f.read_text())
        for m in re.finditer(r"CREATE TABLE (?:IF NOT EXISTS )?([a-z_0-9]+)\s*\((.*?)\n\);", sql, re.S):
            name, body = m.groups()
            if re.search(r"\b(user_id|attempt_id|conversation_id)\b", body) or \
               re.search(r"REFERENCES\s+(users|attempts|conversations)\s*\(", body):
                tables[name] = f.name
        for m in re.finditer(r"ALTER TABLE ([a-z_0-9]+)\s+ADD COLUMN\s+(user_id|attempt_id|conversation_id)\b", sql):
            tables[m.group(1)] = f.name

bad = []
for t, f in sorted(tables.items()):
    if t not in export and t not in exempt:
        bad.append(f"{t} ({f}): missing from EXPORT_TABLES")
    if t not in delete:
        bad.append(f"{t} ({f}): missing from DELETE_ORDER/ANONYMISE_TABLES")
print(f"{len(tables)} learner tables found in {', '.join(map(str, dirs))}")
for b in bad:
    print("GAP:", b)
sys.exit(1 if bad else 0)
