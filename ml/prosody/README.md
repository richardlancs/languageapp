# P2-ML-1 prosody scorer: model and evaluation

The scorer runs in Rust on the request path (`crates/speech/src/pitch.rs`, `crates/speech/src/syllable.rs`,
`crates/scoring/src/prosody.rs`; method in the module docs of the latter). This directory holds the
offline fit (Python, train split only) and the reports.

| File | What |
|---|---|
| `model/prosody-v1.json` | Committed model, embedded in the scoring binary (`PROSODY_MODEL_PATH` overrides; `off` disables). |
| `fit_stress.py` | Fits stress weights, prior and rhythm reference from a Rust train dump. |
| `eval_stress.py` | Independent check of a Rust dump; annotator agreement; human stress-v0 labels (`--labels`). |
| `reports/so762-*.json` | Rust `prosody-eval` summaries (train, test) and the Python check of test. |

## Reproduce

```sh
export MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict CLEARSPEAK_ML_DIR=$ML
scoring prosody-eval --split train --cache /tmp/cache-train --dump train.jsonl     # aligns once, then cached
python ml/prosody/fit_stress.py --train train.jsonl --out ml/prosody/model/prosody-v1.json
cargo build --release -p clearspeak-scoring                                         # re-embeds the model
scoring prosody-eval --split test --cache /tmp/cache-test [--references DIR] --dump test.jsonl
python ml/prosody/eval_stress.py --rows test.jsonl --so762 $ML/data/speechocean762
```

`--references DIR` takes `<utt>.wav` reference recordings; for the intonation check we made 300 with
macOS `say` (Samantha, the same dev-only placeholder voice as `ml/tts/generate.py`).

## Label mapping (annotator proxy)

speechocean762 `scores.json` gives each word an expert stress score: **10 = stress placed correctly,
5 = misplaced** (monosyllables are always 10; per-expert scores are in `scores-detail.json`). For a word
with two or more syllables, our verdict `StressScore.correct` (detected syllable = lexicon primary syllable)
agrees with the annotators when `correct == (label == 10)`. **Stress placement accuracy** = share of
polysyllabic words where they agree. Only about 3% of test words are labelled 5, so we also report the
base rate, balanced accuracy, misplaced recall, AUC, and **acoustic placement accuracy**: on words the
experts judged correct, how often the acoustic prominence alone (no prior) peaks on the lexicon syllable.

## Results (prosody-p2-v1, speechocean762 test, 2500 utterances, 2259 polysyllabic words, 72 misplaced)

| Metric | Test | Train |
|---|---|---|
| Stress placement accuracy (gate >= 85%) | **96.8%** | 95.5% |
| Base rate (always "correct") | 96.8% | 95.6% |
| Misplaced recall / precision | 0% / - | 0% / - |
| AUC of 1 - p(expected) for misplaced | 0.76 | 0.74 |
| Acoustic placement accuracy (all / 2-syllable) | 84.2% / 87.5% | 84.3% / 87.7% |
| One expert vs. majority of the other four (ceiling of this label) | 92.8% | - |
| Rhythm: Spearman(rhythm_0_100, prosodic score) | 0.15 | 0.21 |
| Intonation vs `say` reference: Spearman with prosodic (300 utts) | 0.14 | - |
| Prosody time per 4 s of audio: p50 / p95 / max | 2.0 / 4.9 / 28.5 ms | 1.9 / 4.7 / 26.1 ms |

Read this honestly: the gate number is met, but only because the calibrated prior makes the verdict
"correct" for every word, which is also the base rate. The fitted prior (log-odds 2.9) is the maximum-
likelihood choice on train: the acoustic evidence (AUC 0.76) is not strong enough to overturn a 96% prior
on any word, so the scorer never tells a learner their stress is wrong (silence beats wrong feedback).
With a weaker prior (0.0) train misplaced recall rises to 52% but accuracy falls to 83%. The detector
itself (acoustic placement 84%) is just under the 85% we would want before showing "wrong stress"
verdicts. A real check needs the human stress-v0 labels (`qa/benchmark/stress/`) on error-enriched data.

Latency was measured with 12 eval processes and other agents' jobs on an 18-core machine (load average
above 100); the max includes scheduler stalls. Budget: 30 ms per 4 s clip.

No test numbers were used for tuning. One smoke run on the first 100 test clips used the hand-set v0
weights before any fit; nothing was taken from it.
