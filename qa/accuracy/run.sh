#!/usr/bin/env bash
# Usage: qa/accuracy/run.sh <out-prefix> [accuracy-eval flags...]   (writes <prefix>.json and <prefix>.html)
# Needs MODEL_PATH, LEXICON_PATH, ... in the environment (see crates/scoring/src/config.rs).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
prefix=${1:?out prefix}; shift || true
PY=${PY:-$HOME/languageapp-phase0-speech-ai/ml/.venv312/bin/python}
cargo run --release -q -p clearspeak-scoring -- accuracy-eval --out "$prefix.json" "$@"
"$PY" ml/accuracy/render_scorecard.py "$prefix.json" "$prefix.html"
echo "wrote $prefix.json and $prefix.html"
