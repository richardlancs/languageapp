# Robustness to recording conditions (baseline INT8 engine, ae97896)

Measured 2026-12-10 on Richard's Mac. Frozen accent-ladder **test half**: 488 so762 clips (50% bottom
quartile, 25% middle, 25% top speakers) and 99 LibriSpeech native clips. Strictness `clear`, same
flags as the baseline. Variants made by `ml/accuracy/conditions.py` (deterministic; manifest sha256s
in `~/clearspeak-data/accuracy/conditions/conditions.json`). The clean run reproduces the baseline's
test-half counts exactly. 0 scorer errors.

| Metric (so762 for detection; Libri for native) | clean | −20 dB | −10 dB | +12 dB clipped | SNR 20 | SNR 10 | SNR 5 | phone 8k | opus 16k | reverb 0.5 s |
|---|---|---|---|---|---|---|---|---|---|---|
| non-native recall | .551 | .548 | .542 | .553 | .529 | .556 | .570 | .523 | .558 | .523 |
| non-native precision | .526 | .519 | .518 | .526 | .492 | **.353** | **.244** | .493 | .502 | **.322** |
| wrong recall | .725 | .707 | .707 | .734 | .726 | .649 | **.519** | .657 | .735 | .684 |
| wrong precision | .425 | .416 | .425 | .408 | .442 | **.308** | **.166** | .409 | .412 | **.257** |
| native false flag, wrong | .009 | .009 | .008 | .009 | .008 | .010 | **.028** | .009 | .007 | .020 |
| native false flag, accented | .003 | .004 | .004 | .003 | .004 | .008 | **.032** | .003 | .003 | .010 |
| native clips < 80 (of 99) | 2 | 2 | 2 | 2 | 2 | 7 | **33** | 2 | 0 | **17** |
| median overall, native | 96 | 96 | 96 | 96 | 96 | 92 | 84 | 96 | 96 | 89 |
| median, so762 bottom quartile | 61 | 60.5 | 62 | 62 | 62.5 | 53.5 | 43 | 64.5 | 63 | 53 |
| utterance check not matched (of 587) | 8 | 9 | 8 | 9 | 5 | 9 | 45 | 8 | 8 | 15 |
| engine SNR estimate, median dB | 38.3 | 38.0 | 38.2 | 38.0 | 24.3 | 15.4 | 11.0 | 41.2 | 40.6 | 36.5 |
| clips flagged clipped | 0 | 0 | 0 | 389 | 0 | 0 | 0 | 0 | 0 | 0 |

Uncertainty: wrong recall rests on 222 labelled-wrong phones (about ±0.06 at 95%), non-native recall
on 583 positives (about ±0.04). Differences of 0.02 or less are noise. SNR 10, SNR 5 and reverb are well
outside it. Binomial intervals; paired bootstrap comes with the tournament harness.

## Findings
1. **Heavy noise and reverb are scored as the speaker's fault.** At SNR 5, most "wrong" flags are
   false (precision .166) and a third of native clips score under 80. Reverb (RT60 0.5 s, a normal
   untreated room) drops native medians 7 points and doubles native false flags. **Nothing warns the
   learner:** only 53 of 587 SNR-5 clips read under 10 dB on the engine's own estimate, and reverb
   raises no flag at all.
2. **Volume, mild noise (SNR 20), phone band and a 16 kbps codec are harmless.**
3. **Clipping is detected but never acted on** on the read-aloud path (389 clips flagged, verdicts
   barely move, which is fine, but the flag is only returned).
4. Quiet input (−20 dB) raises no flag; accuracy is unaffected.

## Engine work this creates (ranked)
- **Audio-quality gate (high value, cheap):** a better noise estimate (the current SNR reads 11 dB
  for true 5 dB) plus a reverberation estimate (for example, a clarity C50 or decay-slope estimate
  from speech offsets), and below a threshold, soften verdicts to "unsure" and ask for a re-record
  instead of marking sounds wrong. Tune on these variants of the **train** half; test on this table.
- Noise/reverb augmentation for classifier training (with the tournament's retrain).
- Synthetic noise is pink noise only; real room noise (babble, HVAC, traffic) should be added when
  licensed recordings are available.
