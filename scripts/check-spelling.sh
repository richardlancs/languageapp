#!/usr/bin/env bash
# Fails if the British spelling "practise" (practised, practises, practising),
# in any case, appears in tracked files. The app uses US "practice" everywhere.
#
# Allowed on purpose:
#   - content/bank/lexicon_subset.json, content/tools/bank_src/zipf.json:
#     pronunciation lexicon and word-frequency data; "practise" is a real word entry.
#   - lines with `serde(alias = ...)`: old wire names still accepted on input.
#   - this script.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

hits=$(git grep -I -n -i -E 'practis(e|ed|es|ing)' -- . \
  ':!content/bank/lexicon_subset.json' \
  ':!content/tools/bank_src/zipf.json' \
  ':!scripts/check-spelling.sh' \
  | grep -v 'serde(alias = ' || true)

if [ -n "$hits" ]; then
  echo "Use US spelling: practice, practiced, practices, practicing." >&2
  echo "$hits" >&2
  exit 1
fi
echo "spelling: ok"
