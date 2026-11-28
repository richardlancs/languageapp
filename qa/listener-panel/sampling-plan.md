# Listener panel sampling plan (P3-ML-2)

Status: **plan only.** No clips have been selected. The clips come from consented Clearspeak beta users
(recordings stored under the research-use consent), not from speechocean762: so762 is the training proxy and
is Mandarin only.

## Cells

| L1 | Read clips | Free clips | Speakers (min) | Clips per speaker (max) |
|---|---|---|---|---|
| zh (Mandarin) | 25 | 25 | 10 | 5 |
| yue (Cantonese) | 25 | 25 | 10 | 5 |
| ja (Japanese) | 25 | 25 | 10 | 5 |
| ko (Korean) | 25 | 25 | 10 | 5 |
| vi (Vietnamese) | 25 | 25 | 10 | 5 |
| hi (Hindi) | 25 | 25 | 10 | 5 |
| native controls | 10 | 10 | 6 | 4 |

300 learner clips + 20 controls. Within a speaker, mix read and free clips.

## Selection inside a cell

1. Candidate pool: every final attempt of a consenting user in the cell with `audio_quality.too_short = false`,
   `clipped = false`, SNR >= 15 dB, and (free speech) `intelligibility.reliable = true` and 10 to 30 s long.
2. Score the pool with the current model (`ml/intelligibility/model/intel-v0.1.0-so762.json`).
3. **Stratify by model score**: split the pool at the model-score quintiles and draw 5 read + 5 free clips per
   quintile (fewer in a quintile with too few candidates; fill from the neighbour). This spreads the clips over
   the whole range; a random sample would be dominated by mid-range learners and shrink r.
4. Respect the speaker caps; draw with a fixed, recorded seed.
5. Read clips: at most 2 clips per prompt sentence across the whole panel, and prompts from at least 3 CEFR
   levels. Free clips: at least 3 different prompt types (picture, open question, interview).
6. Gender balance within 40/60 per cell where the pool allows. Record age band, gender, CEFR placement and
   device class of each speaker.

## Split

Speaker-disjoint, stratified by L1 and model-score quintile:

* **Calibration half** (150 clips, about half the speakers per L1): isotonic recalibration and, if needed, the
  ridge refit (`protocol.md` section 8).
* **Held-out half** (150 clips): the P3-ML-2 gate, used once per model version.

With 150 held-out clips the 95% CI half-width of r around 0.7 is about +/-0.08 (Fisher z), so a measured r of
0.78 or more is needed to be confident the true r is >= 0.7. Report the CI; the gate is the point estimate.

## Listener allocation

30 listeners x 60 clips (see `protocol.md` section 2): build the session lists with a Latin-square style
rotation over the 300 clips so that every clip gets 6 listeners, every session has 10 clips per L1 (5 read,
5 free where possible) and 4 controls, and no session contains the same prompt twice. Save the allocation (seed,
listener id -> clip list) with the results.

## Effort estimate (for the person running it)

* Clip selection and free-speech reference transcripts: about 2 days (2 transcribers for 150 free clips).
* Recruitment and sessions: 30 x 45 min, plus no-shows (recruit 36).
* Analysis: `analyze.py` plus half a day of checking.
