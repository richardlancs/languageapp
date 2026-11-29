# qa/accuracy: accent ladder and scorecard (PA-EVAL-1)

The benchmark and harness that measure every exit gate of `docs/phase5a-accuracy-plan.md` section 2.

| Path | What |
|---|---|
| `manifests/*.jsonl` | Frozen manifests, one clip per line, sha256 of every wav. `FROZEN.sha256` holds the sha256 of each manifest; `cargo test -p clearspeak-scoring` fails if one changes. |
| `manifests/l2arctic.stub.json` | Placeholder for L2-ARCTIC (TODO: download not approved, D-A.3). |
| `baseline-main.json`, `.html` | Scorecard of the `main` pipeline (before any Phase 5A change). |
| `run.sh` | Run the harness and render the HTML. |
| `../../ml/accuracy/` | `build_manifests.py` (manifests and synthetic audio), `synth.py` (Kokoro from phone strings), `render_scorecard.py`. |
| `../../crates/scoring/src/accuracy_eval.rs` | `scoring accuracy-eval` and the metrics. |

Audio is never committed. It lives in `~/clearspeak-data/accuracy/` (`CLEARSPEAK_ACCURACY_DIR`); so762 clips are read in place from
`$SO762_DIR` (default `~/languageapp-phase0-speech-ai/ml/data/speechocean762`). The harness checks each wav against its manifest sha256
before scoring (`--no-verify` to skip).

## Sources

| Source | Clips | Label | Rung |
|---|---|---|---|
| `so762` | 1000: 8 per speaker, all 125 test speakers | Three levels from the mean expert phone accuracy: `>= 1.5` native, `>= 0.5` accented, else wrong (2 = native, 1 = accented, 0 = wrong on the experts' scale). | By speaker: speakers ranked by mean utterance accuracy; bottom quartile = `strong`, top quartile = `mild`, middle = `moderate`. |
| `libri` | 200 LibriSpeech test-clean clips of at most 10 s, 8-140 phones, canonical phones as one pseudo-word | all native | `native` |
| `synth` | Kokoro (US voices) reading a phone string. `native_tts`: 60 bank sentences x 6 voices, no edits. `l1_substitution`: for each of hi, ja, ko, vi, yue, zh, 12 bank sentences with >= 4 eligible phones, edits on 10%, 30% and 60% of eligible phones (seeded, at least one), 6 voices. | Per phone: native, `sub:X` (wrong), `del` (wrong), `ins_after:V` / `ins_before:V` (the host phone is `accented`; an inserted vowel is not a target phone). | 10% = `mild`, 30% and 60% = `strong` |
| `neg` | Per kind 96 clips (16 items x 6 voices): `wrong_sentence`, `shuffled_words`, `first_half` (expect partial), `gibberish` (random CV(C) phone strings); 48 each of `silence`, `room_noise` (pink), `tones`. | none; `expect` is `off_target`, `partial` or `no_speech` | `negative` |

Eligible phones and contexts come from `content/l1_profiles/*.yaml` (`substitutions`, `deletions`, `insertions`). Contexts are approximated on the
word's phone string (onset = before a vowel, coda = not before a vowel, cluster = next to another consonant, `before_X`, word initial/final);
`unstressed`, vowel mergers and distortions are not modelled. All substitutions are labelled wrong: Kokoro cannot produce a "mild accent that keeps
the phoneme", so the accented level comes from so762 (and later L2-ARCTIC) and from insertion host phones.

**Halves.** Frozen by speaker, never by clip: so762 speakers alternate dev/test inside each accuracy quartile; LibriSpeech speakers alternate;
synthetic clips split by voice (dev: af_heart, am_adam, af_nicole; test: af_bella, am_michael, af_sarah); non-speech negatives by variant number.
Each synthetic row also carries `item_half`, a hash split of the item, so a trainer can hold out items too.
Per the plan, tune on dev and report on test once.

**Why Python for the audio.** `clearspeak-tts` only takes text, so a phone string with substituted phones cannot go through it without editing that
crate. `ml/accuracy/synth.py` drives the Kokoro ONNX model directly with a port of the ARPAbet to Kokoro mapping in `crates/tts/src/g2p.rs`.

## Reading the scorecard

`scoring accuracy-eval` scores each clip with the clip's target phones (`expected`, no lexicon, like `mdd-eval`) and writes
`halves.{dev,test,all}`. Each has the gate rows (`gates`), detection by source, native false flags, off-target by kind, score separation by rung,
guards, per-L1 recall, latency and a confusion table.

* **raw** = the scorer's own verdict; **shown** = what the learner sees. For pre-5A results that is `phoneVerdict` in `web/app/src/results/verdict.ts`:
  confidence below 0.5 is "unsure" and never a flag. A 5A scorer's `level` is used directly (`unjudged` = unsure).
* Detection pool = `so762` plus synthetic L1 substitutions. Native sources (LibriSpeech, native TTS) only feed the false-flag and guard rows.
* "Caught" off-target = `utterance_check` is set and not `matched`. A scorer error (for example too little audio) is reported separately and does not count.
* Insertions: the scorer cannot report them on `main`; the `insertion` block counts any flag on the host phone.
* The guards (native false flags, mild-accent wrong calls, strong-accent rejection, per-L1 gap) pass vacuously on `main` because it flags almost nothing and never rejects; read them together with the strictness gates, as the plan says.
* `--strictness` is recorded but ignored until `ScoreInput` has the field (it is not in this crate's owner list for this stream).

## Run

```bash
export PATH=$HOME/.cargo/bin:$PATH; set -a; . ~/languageapp/.env; set +a
qa/accuracy/run.sh qa/accuracy/baseline-main        # writes .json and .html
qa/accuracy/run.sh /tmp/mine --half test            # extra flags go to accuracy-eval
```

Rebuild the manifests (changes the frozen hashes, so only for a new version of the set):
`ml/.venv312/bin/python ml/accuracy/build_manifests.py --freeze`.

## TODO

* L2-ARCTIC (hi, ko, vi, zh, ar; annotated substitutions and deletions; CC BY-NC, evaluation only): needs Richard's yes to download (D-A.3). The stub lists the schema the
  manifest will use (same fields as above, `source: "l2arctic"`, labels from the annotations).
* Free-speech row: needs the free-speech pipeline and free-speech reads of the synthetic set (PA-ML-6).
* Per-strictness runs once `ScoreInput.strictness` exists.
* Mispronounced-word set for the free-speech gate.
