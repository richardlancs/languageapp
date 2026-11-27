# Annotator recruitment, training and agreement

Component: P0-QA-1. Status: **plan only; no annotators recruited, no agreement measured yet.**

## 1. Who we need

### Profile

Each annotator must have:

- Formal phonetics training (at least one university course in phonetics, including transcription of English), **or** at least 2 years teaching English pronunciation.
- Very good perception of US or UK English (native speaker, or near-native with phonetics training).
- Familiarity with Praat (or willingness to complete the 1-hour tooling module).

Strongly preferred per L1 stratum: knowledge of the learner's L1 sound system (native speaker of it, or teaches learners with that L1). L1 knowledge helps annotators *notice* typical errors but can also make them *accept* them, so **each annotator pair mixes one L1-familiar annotator with one who is not.**

### Numbers for benchmark-v0

| Role | Count | Covers |
|---|---|---|
| Annotator, Mandarin/Cantonese-familiar | 1–2 | Mandarin strata (and later Cantonese) |
| Annotator, Hindi-familiar | 1 | Hindi stratum |
| Annotator, Korean-familiar | 1 | Korean stratum |
| Annotator, Vietnamese-familiar | 1 | Vietnamese stratum |
| Annotator, general (native English, phonetics grad student), at least one US and one UK | 2 | Every stratum, as second annotator; native controls |
| Adjudicator (senior phonetician / QA linguist) | 1 | Disagreement resolution, guideline owner |

4–6 annotators plus 1 adjudicator. Japanese-familiar annotators join for v0.1 when Japanese audio exists.

### Where to recruit

- University linguistics/phonetics departments (graduate students; paid hourly, posted through the department).
- ESL/EFL teacher networks, TESOL associations, pronunciation-teaching communities.
- Freelance phonetic transcribers (vetted by the screening test below, not by platform rating).

Contracts include confidentiality, no retention of audio, and the data-handling terms of P0-SEC-1 (learner audio in later versions is personal data). Pay hourly, not per item, so speed does not compete with care.

## 2. Screening

Candidates label a **screening set of 10 utterances** (drawn from corpus material outside benchmark-v0 and dev; ideally including 2 native controls) after reading the guidelines. Scored against the adjudicator's reference labels:

- Binary (correct vs error) Cohen's kappa vs reference ≥ 0.5, and
- No systematic issue (e.g. flagging all accented phones, or never using `D`).

Candidates who miss narrowly may be accepted after one feedback round.

## 3. Training and calibration

1. **Read** `guidelines.md` and `tooling.md` (about 1.5 h).
2. **Tooling module** (1 h): open a pre-filled TextGrid, label, add insertions, export, run the validator (`kappa.py` rejects malformed files).
3. **Calibration round 1:** all annotators label the same **20 utterances** (outside v0/dev; balanced across strata, including the speechocean762 `000010011` item named in `guidelines.md` §5.4 if licence allows its use outside the test split — otherwise an equivalent train-split item). Compute pairwise Cohen's kappa and Fleiss' kappa (`kappa.py --fleiss`), all three modes.
4. **Calibration meeting** (1–2 h): walk through every disagreement cluster; the adjudicator decides; update `guidelines.md` (new version) with any new rule or example.
5. **Calibration round 2** on 20 new utterances. Proceed to production when binary Fleiss' kappa ≥ 0.6. If not reached, repeat once more; if still not reached, revise the guidelines (the problem is usually the guidelines, not the people).

Calibration labels are kept (they become the first audio example pack) but never enter the benchmark.

## 4. Production annotation

- **Double annotation:** every v0 utterance is labelled independently by 2 annotators. Pairs are rotated (no fixed pair labels more than about 40% of one stratum) so pair effects can be detected.
- **Blind:** annotators do not see each other's labels, the corpus's own error labels, model output, or whether a speaker is a native control.
- **Order:** utterances are shuffled across strata per annotator, so fatigue does not land on one L1.
- **Drift check:** 10% of each annotator's queue is a repeated item (re-labelled after at least a week) to measure intra-annotator agreement.
- **Throughput:** sessions of at most 2 hours with breaks. Expected about 7 minutes per sentence with pre-aligned TextGrids.

## 5. Inter-annotator agreement procedure

Computed with `qa/annotation/kappa.py` (stdlib Python; tested by `qa/annotation/tests/test_kappa.py`).

### 5.1 Unit of agreement

Each canonical phone is one item; each insertion slot that either annotator used is one more item (an annotator who did not mark it is counted as "no insertion", `C`). Phones marked `unjudgeable` by either annotator, and words marked `misread`, are written as `U` in the label file and removed before computing agreement (`kappa.py` prints the count as `excluded_U`).

### 5.2 Statistics

- **Cohen's kappa** for each annotator pair, from the pair's shared items: κ = (p_o − p_e) / (1 − p_e), with p_o the observed agreement and p_e the agreement expected from each annotator's own label distribution.
- **Fleiss' kappa** when 3+ annotators label the same items (calibration rounds; any triple-annotated subset).
- **Intra-annotator** Cohen's kappa on the repeated items.
- Each in three modes:
  - `binary` (correct vs error): the headline number, because it is what the MDD metrics depend on.
  - `type` (C/S/D/I/X).
  - `detail` (S and I with realized phone).
- Report raw agreement and the confusion table (`--confusion`) next to every kappa. Kappa is low when errors are rare even if raw agreement is high, so both are needed.
- Report per stratum (L1) as well as overall, and 95% CIs by bootstrap over utterances.

### 5.3 Targets

| Measure | Target | Minimum to release v0 |
|---|---|---|
| Binary kappa, each pair, overall | ≥ 0.6 | ≥ 0.4, with the reason documented |
| Type kappa, overall | ≥ 0.5 | reported |
| Intra-annotator binary kappa | ≥ 0.7 | reported |

These are our targets, not results. If v0 falls below the minimum, it is released as `benchmark-v0-provisional` and the guidelines are revised before v1.

### 5.4 Adjudication

1. Items where the two labels agree (in `type` mode, and in realized phone for `S`/`I`) are accepted.
2. Disagreements go to the adjudicator, who listens blind to who labelled what and picks a label (or a third label, with a comment).
3. Kappa is always reported on the **pre-adjudication** labels. Adjudicated labels are the benchmark ground truth.
4. Recurring disagreement patterns become guideline rules (§6 of `guidelines.md`) in the next version.

### 5.5 Outputs per release

`agreement.json` in the release directory: for each pair and mode, n_items, observed agreement, expected agreement, kappa, CI; Fleiss values; intra-annotator values; removed-item counts.
