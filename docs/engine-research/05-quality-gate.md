# Recording-quality gate (`SCORING_QUALITY_GATE=on`, default off)

Built and measured 2026-12-10 on Richard's Mac. Code: `crates/scoring/src/quality.rs`, wired in
`scorer.rs`, flag in `config.rs`. No API or schema change: it uses the existing `unjudged` phone level,
the existing `no_speech` no-score outcome and `audio_quality.snr_db`. With the flag off the engine
is byte-identical to before (clean test half re-run, every field equal except latency).

## Method
- Tuned on the **dev** half condition variants only (`conditions.py --half dev`, 613 clips); the
  **test** half was scored once with the frozen values.
- **SNR:** the existing estimate (`clearspeak_speech::audio::quality`, p90/p10 frame energy) reads
  +4.2 / +5.3 / +6.0 dB high at true 20 / 10 / 5 dB, because p90 sits above the active level and noise
  is never subtracted. New minimum-statistics estimate: bias +0.6 / +1.3 / +2.0 dB, MAE 0.9 / 1.3 /
  2.1 dB, level-independent.
- **Reverb:** decay slope after speech offsets. Dry speech median 224 dB/s; RT60 0.5 s median
  102 dB/s (RT60 MAE 0.15 s); AUC 0.94 against good conditions, 0.71 against noise.
- **Gate:** severity = ramp(SNR, 15 dB to 5 dB). Wrong/accented phones with confidence below
  `0.5 + 0.3·severity` become `unjudged` and leave the word and overall scores. At severity 1 with at
  least 60% of phones gated, the no-speech outcome ("record again").
- **Reverb gating was rejected on dev evidence:** every setting cost 0.020-0.036 wrong recall on good
  conditions and none raised precision under reverb (the classifier's reverb false flags are
  confident). The estimator ships measured but unused.

## Test half, gate off → on (488 so762 + 99 native clips)

| Metric | clean | SNR 20 | SNR 10 | SNR 5 | reverb |
|---|---|---|---|---|---|
| so762 non-native precision | .526 | .492 | .353 → **.598** | .244 → **.564** | .322 |
| so762 wrong precision | .425 | .442 | .308 → **.480** | .166 → **.463** | .257 |
| so762 non-native recall | .551 | .529 | .556 → .108 | .570 → .060 | .523 |
| so762 wrong recall | .725 | .726 | .649 → .200 | .519 → .121 | .684 |
| native false flag, wrong | .009 → .008 | .008 → .007 | .010 → **.002** | .028 → **.002** | .020 → .019 |
| native false flag, accented | .003 | .004 → .003 | .008 → **.000** | .032 → **.000** | .010 |
| native clips < 80 (of 99) | 2 | 2 | 7 → **2** | 33 → **9** | 17 → 16 |
| median, so762 bottom quartile | 61 | 62.5 | 53.5 → 79.5 | 43 → 73.5 | 53 |
| phones turned unjudged | 0.2% | 0.1% | 6.9% | 11.8% | 0.2% |

Gain, clipping, phone band and codec: so762 numbers identical; 1-3 native clips per condition from
one LibriSpeech speaker (whose recordings genuinely read 8-15 dB) lose false flags.

## Trade-off and caveats
- In real noise the learner gets far fewer verdicts (recall .06-.20): "unsure" instead of wrong.
  That is the intended trade (prevent confident wrong feedback). The UI should show a "too noisy for
  detailed feedback" hint from `audio_quality.snr_db`; coordinate with the UI thread before relying
  on it.
- Noise is synthetic pink noise and reverb is one synthetic room.
- A recording with no pause at all reads as low SNR; tightly trimmed client audio could trip the gate.
- Tuned for model A INT8 + classifier v3 at `clear`. Re-tune with any model change.
- Reverb remains open: needs a classifier trained or calibrated on reverberant audio.

## Checks (Mac)
fmt clean; clippy `-D warnings` clean; `cargo test -p clearspeak-scoring --release` 54 passed (8 new);
real_model 4/4; self_test 7/7 with the gate on (golden clips unaffected).

## v2 (2026-12-10): no score inflation

The v1 gate scored only the judged phones, which lifted strong-accent speakers in heavy noise above
their own clean score (test half SNR 10: bottom-quartile mean +11.8 vs clean). v2 treats a gated
phone as **missing evidence, never perfect evidence**:
- Scores start from the ungated score and may rise toward the judged-only score by at most
  `(judged − ungated)·max(0, 1 − 4·gated share)` and at most `5·severity` points (`quality::lift`).
- At severity ≥ 0.8 (estimated SNR ≤ 7 dB) the result is withheld (existing no-speech path: "record
  again").
- Tuned on dev (grid over shrink 2-12, cap 3-15; constraint: every band's mean noisy score ≤ clean).

Test half, per clip vs the same clip on clean audio (gate off):

| condition | run | so762 clips > clean+5 | mean noisy − clean, so762 top / mid / bottom | no score so762 / native |
|---|---|---|---|---|
| SNR 10 | off | 12% | −3.5 / −7.3 / −6.0 | 0 / 0 |
| SNR 10 | v1 | 37% | +1.1 / +3.3 / **+11.8** | 0 / 0 |
| SNR 10 | **v2** | 13% | −3.1 / −6.5 / −5.0 | 0 / 1 |
| SNR 5 | off | 8% | −9.2 / −18.4 / −13.5 | 5 / 0 |
| SNR 5 | v1 | 29% | −1.6 / −2.4 / **+8.6** | 6 / 0 |
| SNR 5 | **v2** | 11% of scored | −3.5 / −13.0 / −11.9 | 249 / 36 |

Phone-level gains stay (SNR 10 native false flags wrong .010 → .002, accented .008 → .000, both
significant by paired speaker bootstrap). Overall-score gains for native speakers at SNR 10 are gone
(native < 80: 7 → 7); at SNR 5 about half of clips are asked to re-record. Clean, gain, SNR 20, phone
band, codec and reverb: identical to gate off. Checks (Mac): fmt, clippy, scoring 57 passed,
self_test 7/7 with the gate on, real_model 4/4.

Recommendation: the gate is safe to turn on for the "record again" and phone-level protection, but
its overall-score effect at moderate noise is now neutral by design.
