# Listener panel protocol (P3-ML-2)

Component: **P3-ML-2** (`sections/speech-ai-models.md`), roadmap gate "correlation >= 0.7 with listener panel".
Status: **protocol written; panel not run.** Nothing in this folder is a listener result. Running the panel
(recruiting, consent, payment, sessions) is a person's job. Until it passes, the shipped model is calibrated
against the speechocean762 proxy (`calibration: so762_proxy`, see `ml/reports/p3-intelligibility.md`).

Files:

| File | What it is |
|---|---|
| `protocol.md` | This document: design, listeners, procedure, scoring, agreement, pass rule, recalibration. |
| `sampling-plan.md` | Which 300 clips, from whom, and how they are split. |
| `rating-sheet.html` | Static, offline rating page for one listener session (open the file in a browser; no server, nothing leaves the machine until the listener exports the CSV). |
| `manifest.example.json` | The session manifest format `rating-sheet.html` reads (placeholder clips). |
| `analyze.py` | Scores transcriptions, computes Krippendorff's alpha, clip means, the model correlation with a bootstrap CI, and fits the `listener_panel` recalibration. `python3 analyze.py --selftest` checks it on synthetic data. |

## 1. What is measured

Two listener measures per clip (Munro and Derwing's distinction):

1. **Intelligibility (primary)**: the listener hears the clip **once** and types what was said
   (orthographic transcription). Word intelligibility (WI) of a response = share of reference words that
   appear, in order, in the transcription (word-level alignment, section 5). Clip WI = mean over listeners,
   0 to 100.
2. **Ease of understanding (comprehensibility)**: after transcribing, the listener rates "How easy was this
   speaker to understand?" on a 1 to 9 scale (1 = extremely difficult, 9 = extremely easy). Clip ease = mean
   over listeners, rescaled to 0 to 100 as `(mean - 1) / 8 * 100`.

**Panel score** (the model target): `0.5 * WI + 0.5 * ease_0_100`. Read-speech WI sits near the ceiling for
most learners (a listener who knows English can often guess a scripted sentence), so WI alone has little spread;
the rating adds spread, the transcription keeps the measure anchored to what was actually understood. WI and ease
are also reported separately.

Accentedness is deliberately **not** asked: the product goal is being understood, not sounding native, and
asking for it biases listeners towards rating accent.

## 2. Design

* **Clips:** 6 L1s (zh, yue, ja, ko, vi, hi) x 50 clips = 300 clips (25 read sentences, 25 free-speech answers
  of 10 to 30 s per L1), plus 20 native-speaker control clips. Details in `sampling-plan.md`.
* **Listeners:** at least 5 per clip (target 6). Native speakers of English, or fluent L2 speakers
  (self-reported C2 or 10+ years of daily use), any variety; record variety (US, UK, AU, IN, other).
  Exclusions: self-reported hearing loss; trained phoneticians and ESL teachers are capped at one third of each
  clip's listeners (they understand accented speech unusually well); listeners who share the speaker's L1 are
  capped at one per clip and flagged (familiarity raises intelligibility).
* **Assignment:** 30 listeners x 60 clips each = 1800 responses = 6 per clip. A session is 60 clips in about
  40 minutes. Each listener gets 10 clips per L1, a mix of read and free, and 4 native controls, in a random
  order. **No listener hears the same prompt sentence twice** (read clips share prompts; a second hearing is
  much easier to transcribe). 3 clips per session are repeated at the end (not announced) to measure
  intra-rater consistency.
* **Listening conditions:** headphones, quiet room, a fixed level set by the calibration clip at the start of
  the session, audio loudness-normalised (-23 LUFS) and trimmed to 200 ms of silence at each end, no noise
  added. Remote sessions are allowed with the same checks (headphone check: the two-tone antiphase test).

## 3. Procedure per session

1. Consent and a short demographic form (age band, English variety, L1s spoken, phonetics/teaching training,
   familiarity with each of the six L1 accents on a 1 to 5 scale).
2. Headphone check and level calibration (one native clip, adjust to comfortable).
3. Practice: 4 clips (not from the 300) with feedback on the transcription rules, and the two ends of the
   rating scale illustrated by 2 anchor clips (one very easy native clip, one very hard learner clip). The same
   anchors are used for every listener.
4. 60 clips, each: play once (no replay, no scrubbing) -> type what you heard (guess if unsure, `[x]` for a
   word you could not catch) -> rate ease 1 to 9 -> optional flag (`audio problem`, `not English`,
   `I know this sentence`). Break offered after clip 30.
5. Export the CSV (rating sheet) and send it to the study coordinator.

Transcription rules shown to listeners: write words as you heard them, spelling does not matter much, no need for
punctuation or capitals, numbers in digits or words, `[x]` for each word you could not catch.

## 4. Free-speech reference transcripts

Read clips have the prompt as reference. Free-speech clips need a reference of what the speaker actually said:
a trained transcriber (not a panel listener) transcribes each free clip with unlimited replay and slowed playback,
a second transcriber checks it, and disagreements are resolved by listening together. Disfluencies (`um`,
repetitions, false starts) are removed from the reference; words that remain truly unclear after adjudication
are marked `[?]` and excluded from WI scoring.

## 5. Scoring a transcription

1. Normalise both strings: lowercase, strip punctuation, expand contractions (`don't` -> `do not`), numbers
   to words, British/American spelling folded (`colour` = `color`), remove filled pauses.
2. Accept a transcribed word as matching a reference word when they are equal after normalisation, or are a
   listed homophone, or are within edit distance 1 for words of 5+ letters (misspelling). Morphological
   errors (`walk` for `walked`) are **not** accepted: they are what an intelligibility problem looks like.
3. Align with word-level Levenshtein (cost 1 for substitution, insertion, deletion); WI = matched reference
   words / reference words, 0 to 100. Insertions do not lower WI.

`analyze.py` implements rules 1 (a reduced version: lowercase, punctuation, contractions, digits 0 to 20) and 3,
plus the edit-distance-1 rule; a person extends the homophone and spelling lists before the real run.

## 6. Agreement and quality control

* **Krippendorff's alpha** (interval metric) over the listener x clip matrix, separately for WI and for ease,
  and per L1. Pass bar: **alpha >= 0.67** for both (Krippendorff's lowest bar for tentative conclusions); 0.80
  or more is good.
* **Intra-rater**: mean absolute difference on the 3 repeated clips; a listener whose ease ratings differ by more
  than 3 points on average, or whose native-control WI is below 80, is excluded and replaced.
* Responses flagged `audio problem` are dropped; `I know this sentence` responses are dropped from WI only.
* A clip keeps its place only with at least 4 valid responses after exclusions.

## 7. Pass rule for P3-ML-2

On the **held-out** clips (speaker-disjoint, `sampling-plan.md`), the shipped model's score must reach
**Pearson r >= 0.7** with the clip panel score, with the 95% bootstrap CI (resampling speakers) reported. Report
also Spearman, MAE after recalibration, r per L1 and r for read vs free separately; the gate is the pooled r,
and any L1 with r < 0.5 is a launch risk to raise, not a silent pass.

## 8. Recalibration and switching the calibration

1. Score every clip with the current model (`features_from_read` / `features_from_free`, then the linear part:
   `raw`).
2. On the calibration half of the clips, fit isotonic regression from `raw` to the panel score (`analyze.py fit`),
   and set `residual_sd` to the held-out residual SD.
3. Evaluate on the held-out half (section 7). If it passes, publish the model JSON with the new
   `calibration_knots`, `residual_sd`, `calibration: "listener_panel"` and a new `version`
   (`intel-v1.x.y-panel`), and point `INTELLIGIBILITY_MODEL_PATH` at it.
4. If it fails: refit the linear weights on the calibration half (ridge, same features) and evaluate once more on
   the held-out half. If that also fails, the model stays `so762_proxy` and the report says why.

The held-out half is used once per model version. A new panel round is needed for a new major model.
