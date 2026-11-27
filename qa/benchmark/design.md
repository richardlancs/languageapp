# benchmark-v0: design

Component: **P0-QA-1** (`sections/qa-and-evaluation.md`). Owner: QA lead + ML evaluation lead.
Status: **design written; annotation pending** (needs human annotators and audio; nothing in this repo is an annotation result).

The benchmark measures how often Clearspeak's phone-level verdicts (`PhoneScore.error` in the `ScoringResult` contract, `docs/02-system-architecture.md`) agree with trained human listeners. It is the reference for the P1-ML-2 gate ("F1 ≥ 0.65 on benchmark v0") and for every later model promotion.

Related files:

- `qa/annotation/guidelines.md`: how a phone is labelled.
- `qa/annotation/recruitment.md`: who labels, training, calibration, agreement procedure.
- `qa/annotation/tooling.md`: Praat TextGrid conventions, the label TSV format, `kappa.py`.
- `qa/benchmark/manifest.schema.json`: one JSON object per benchmark utterance (JSON Schema 2020-12); `qa/benchmark/examples/manifest.example.jsonl` shows the format with placeholder values.

---

## 1. Goals and non-goals

**Goals for v0**

1. 200 utterances with phone-level human labels from at least 2 annotators each, plus adjudicated labels.
2. Cover as many of the six launch L1s (Mandarin, Cantonese, Japanese, Korean, Vietnamese, Hindi) as public data allows, plus native-speaker controls.
3. Report inter-annotator agreement (Cohen's kappa per annotator pair, Fleiss' kappa when 3+ annotators label the same items).
4. Be a frozen, never-trained-on test set, so the P1-ML-2 F1 gate is honest.

**Non-goals for v0**

- Word stress and intelligibility are recorded when cheap (fields exist in the schema) but are not gating metrics until v1 (Phase 2 owns stress in `ScoringResult`).
- No seed-bank items yet: the P1-CON-1 seed bank does not exist in Phase 0. v1 replaces most corpus material with seed-bank items recorded by consented learners.

---

## 2. Sources

All facts below were checked on the linked pages on 2026-11-27. Licences must be re-checked by P0-ML-1 (`sections/speech-ai-models.md`, principle 4) and signed off before download.

| Corpus | Speakers and L1s | Size | Existing human annotation | Licence | Link |
|---|---|---|---|---|---|
| **speechocean762** | 250 speakers, all Mandarin L1, about half children (age and gender given) | 5,000 read English sentences, train/test 2,500/2,500; download about 520 MB | 5 experts scored every utterance at sentence (accuracy, completeness, fluency, prosody), word (accuracy 0–10, stress) and phone level (0–2: 2 correct, 1 heavy accent, 0 incorrect or missed). `scores.json` has a `mispronunciations` block giving `canonical-phone` and `pronounced-phone` for low-scoring phones; `<unk>` for unrecognisable sounds, `R*` style for "close to R but not R". Phone set is ARPAbet with stress digits. Scores are aggregated across experts, not per-expert labels. | CC BY 4.0 (OpenSLR 101): commercial and non-commercial use | <https://www.openslr.org/101/>, <https://github.com/jimbozhang/speechocean762>, paper: <https://arxiv.org/abs/2104.01378> (INTERSPEECH 2021) |
| **L2-ARCTIC** (v5.0, 2020-03-12) | 24 speakers, 4 per L1 (2 M, 2 F): Hindi, Korean, Mandarin, Spanish, Arabic, Vietnamese | About 1 h read CMU ARCTIC prompts per speaker (about 1,132 sentences each); 44.1 kHz WAV | About 150 utterances per speaker manually annotated (100 shared sentences + 50 chosen for that L1's difficult phonemes) = about 3,600 annotated utterances. Praat TextGrids with `words` and `phones` tiers (some have a comments tier). Phone tier labels: correct phones keep the forced-alignment label; substitution `CPL,PPL,s`; deletion `CPL,sil,d`; addition `sil,PPL,a`; `err` when the perceived phone is hard to judge; `*` marks a non-native realisation (e.g. `AH,AO*,s`). Utterance IDs: `<speaker>_arctic_a0018`-style (speaker LXC, prompt `arctic_a0018`). No inter-annotator agreement is published on the corpus pages. | **CC BY-NC 4.0** (non-commercial). Other uses need permission from Dr. Ricardo Gutierrez-Osuna, Texas A&M. | <https://psi.engr.tamu.edu/l2-arctic-corpus/>, <https://psi.engr.tamu.edu/l2-arctic-corpus-docs/> |
| **UME-ERJ** (English Read by Japanese) | 202 Japanese-L1 speakers (100 M, 102 F) | Sentence and word sets; 16 kHz WAV; distributed on 1 DVD-DL | Read speech; documentation in Japanese. We have not verified whether it carries phone-level error labels; assume it does not. | Research use only, no fee, application required (NII SRC) | <https://research.nii.ac.jp/src/en/UME-ERJ.html> |
| **CMU ARCTIC** (native controls) | US English speakers bdl (M), slt (F), clb (F), rms (M); the set also has non-US speakers (e.g. awb, jmk, ksp) not used as US controls | About 1,150 prompts per speaker, the same prompt set L2-ARCTIC speakers read | Forced-alignment labels only; native speakers are labelled by our annotators like any other utterance (expect almost all `C`). | BSD-style free licence that explicitly allows commercial use, per the project report (Kominek & Black, SSW 2004); exact attribution text **to verify** in P0-ML-1 | <http://www.festvox.org/cmu_arctic/>, report: <https://www.isca-archive.org/ssw_2004/kominek04b_ssw.pdf> |

L2-ARCTIC speaker codes as listed on the docs page: ABA, SKA, YBAA, ZHAA, BWC, LXC, NCC, TXHC, ASI, RRBI, SVBI, TNI, HJK, HKK, YDCK, YKWK, EBVS, ERMS, MBMPS, NJS, HQTV, PNV, THV, TLV. The docs page does not map codes to L1. The grouping in blocks of four is commonly read as Arabic, Mandarin, Hindi, Korean, Spanish, Vietnamese in that order. **Verify against the corpus README before choosing held-out speakers.**

### Licence position

- **speechocean762** is safe for an evaluation set in a commercial product (CC BY 4.0; keep attribution in `qa/benchmark/ATTRIBUTION` when we ship data).
- **L2-ARCTIC** is CC BY-NC. Using it to evaluate a commercial product is arguably commercial use. **Before any L2-ARCTIC utterance enters benchmark-v0, the ML/QA lead emails the licensor for written permission** (internal evaluation only, no redistribution, no audio in the product). If refused, use the fallback mix in §3.2.
- **UME-ERJ** is research-only; same treatment as L2-ARCTIC, and it needs an application. Not in v0.
- Cantonese: **no suitable public phone-annotated corpus found.** Fill from our own recordings (consent per P0-SEC-1) in v0.1/v1.

### Coverage gap

Public data with phone-level labels covers Mandarin well, and Hindi, Korean and Vietnamese only through L2-ARCTIC (4 speakers each). **Japanese and Cantonese have no usable phone-labelled public source for v0.** v0 reports results for those L1s as "not covered". This is the most important weakness of v0 and the first thing v1 fixes.

---

## 3. benchmark-v0 utterance mix

### 3.1 Primary plan (needs L2-ARCTIC permission)

| Stratum | Source | Utterances | Speakers | Notes |
|---|---|---|---|---|
| Mandarin | speechocean762 **test split**, adult speakers preferred | 30 | ≥ 10 | Product targets adults; include at most 6 child utterances so we can see if child speech breaks scoring |
| Mandarin | L2-ARCTIC held-out Mandarin speaker(s) | 20 | 1–2 | Cross-corpus check against the same L1 |
| Hindi | L2-ARCTIC held-out speaker(s), annotated subset | 40 | 1–2 | |
| Korean | L2-ARCTIC held-out speaker(s), annotated subset | 40 | 1–2 | |
| Vietnamese | L2-ARCTIC held-out speaker(s), annotated subset | 40 | 1–2 | |
| Native US controls | CMU ARCTIC, same prompts as the L2-ARCTIC items | 30 | 2 M + 2 F | Measures false-error rate on speech that should be "correct" |
| Japanese, Cantonese | none | 0 | — | Reported as not covered |
| **Total** | | **200** | | |

### 3.2 Fallback (no L2-ARCTIC permission)

170 Mandarin from speechocean762 test split (stratified as below) + 30 CMU ARCTIC native controls. v0 is then a Mandarin-only benchmark and the per-L1 report says so.

### 3.3 Selection within a stratum

- **Error balance:** use the corpus's own labels only to *stratify*, never as our labels. Target per non-native stratum: about 70% utterances with at least one corpus-flagged phone error, 30% with none. This keeps enough positives for recall without making every phone look wrong.
- **Target-phone coverage:** prefer utterances containing the phones each L1 profile (P0-CON-2 `content/l1_profiles/*.yaml`) predicts as hard, e.g. TH/DH, R/L, V/W, Z, final stops and clusters. Record the target contrasts in `item.target_skills`.
- **Item type:** corpora are read sentences. v0 is therefore ~100% sentence items. Word-level metrics are computed on words inside sentences. Minimal-pair and isolated-word items arrive with the seed bank (v1). `item.item_type` keeps this explicit.
- **Length:** 3–15 words; drop utterances with clipping or SNR below 15 dB (computed once, stored in `audio`).
- **Randomness:** sampling uses a fixed seed recorded in the release notes, so the selection is reproducible.

### 3.4 Size and statistical power (why 200 is a start, not an end)

200 sentences × about 25 phones ≈ 5,000 labelled phones. At an L2 phone error rate of roughly 10–20% that is roughly 500–1,000 error phones overall, about 100–250 per covered L1: enough for an overall F1 with a useful confidence interval (bootstrap over speakers), not enough for per-phoneme results on rare phones. Per-phoneme results are reported only where a phone has ≥ 20 human-flagged errors; otherwise "insufficient support". Targets from the brief: 300 per L1 by end of Phase 1, 1,000 per L1 by Phase 3.

---

## 4. Split policy

1. **benchmark-v0 is a test set only.** No v0 audio, labels or derived features may be used for training, tuning, threshold selection or early stopping. Threshold tuning (e.g. the false-error-rate < 10% confidence threshold in `speech-ai-models.md`) uses a separate **dev** split.
2. **Speaker-disjoint.** Every v0 speaker is held out from all training data, across corpora:
   - speechocean762: v0 draws only from the official **test** split; ML must not train on that split (it trains on `train`).
   - L2-ARCTIC: the held-out speakers (proposed: one or two per L1, chosen by seeded random draw after verifying L1/gender from the README) are excluded from all training, *including their unannotated utterances*.
   - CMU ARCTIC control speakers are excluded from TIMIT/CMU-based fine-tuning.
3. **Prompt overlap.** L2-ARCTIC speakers read the same prompts. A model trained on other speakers reading the same sentence learns the text, not the speaker. Report results separately for "prompt seen in training" vs "prompt unseen", and for v1 prefer unseen prompts.
4. **dev split.** A parallel `dev` split of similar size and mix (different held-out speakers) is produced with the same guidelines, for tuning. Same manifest schema, `split: "dev"`.
5. **Enforcement.** The manifest lists `speaker.anon_id` and `source.corpus_speaker_id`. ML training scripts in `ml/` must load `qa/benchmark/heldout_speakers.txt` (generated from the manifest at release) and fail if any training utterance matches. QA adds a CI check in P1-QA-1.

---

## 5. Labels (summary)

Per canonical phone: `C` correct, `S` substitution (with realized phone), `D` deletion, `X` distortion; plus `I` insertion rows between phones. Mapping to `ScoringResult.PhoneScore.error`: `C`→`None`, `S`→`Substitution` (`recognized` = realized phone), `D`→`Deletion` (`recognized` = None), `I`→`Insertion`, `X`→`Distortion`. Full rules: `qa/annotation/guidelines.md`.

Optional per word: lexical stress correct (yes/no/unsure). Optional per utterance: intelligibility 1–5.

---

## 6. Metrics

All metrics are computed against the **adjudicated** labels, overall, per L1, per phoneme (where support ≥ 20), and per source corpus. 95% confidence intervals by bootstrap resampling of **speakers** (not phones; phones within a speaker are correlated), 1,000 resamples.

### 6.1 Mispronunciation detection and diagnosis (MDD), phone level

Standard MDD counting (as used in the L2-ARCTIC MDD literature, e.g. <https://arxiv.org/abs/2201.10198>), over canonical phones:

| | Human: correct (`C`) | Human: error (`S`/`D`/`X`) |
|---|---|---|
| **Model: no error** | TA (true acceptance) | FA (false acceptance, a missed error) |
| **Model: error** | FR (false rejection, a false alarm) | TR (true rejection) |

- **Precision** = TR / (TR + FR)
- **Recall** = TR / (TR + FA)
- **F1** = 2PR / (P + R) — the P1-ML-2 gate metric (≥ 0.65).
- **False-error rate (FER)** = FR / (TA + FR): "we said wrong when it was right". Product target < 10% (`speech-ai-models.md`). Reported separately on native controls.
- **Diagnostic accuracy** (within TR): share where the model's error *type* matches, and for `S`, where `recognized` equals the human realized phone. Reported as type accuracy and substitution-phone accuracy.
- **Insertions** are scored separately (precision/recall over insertion slots), because they have no canonical phone.

**Abstentions.** `PhoneScore.confidence` below threshold means the UI shows no verdict. Report **coverage** (share of phones with a verdict) and MDD on covered phones; also report MDD with abstentions counted as "no error", so a model cannot improve F1 by abstaining on everything hard.

### 6.2 Phone error rate (PER)

Edit distance between the model's recognized phone sequence and the human realized sequence (canonical sequence with `S` replaced by realized phone, `D` removed, `I` inserted; `X` keeps the canonical phone), divided by the number of human realized phones. Stress digits stripped.

### 6.3 Agreement

- **Human–human:** Cohen's kappa per annotator pair, Fleiss' kappa across all annotators where 3+ labelled the same items, in three granularities (`qa/annotation/kappa.py --mode binary|type|detail`). Plus raw percent agreement and the confusion table.
- **Model–human:** Cohen's kappa between the model's binary verdicts and the adjudicated label. Read against human–human kappa as a ceiling: a model at human–human kappa is as good as another trained listener.
- **Corpus–us:** kappa between our adjudicated labels and the corpus's own labels (mapped per `guidelines.md` §7). A low value means our guidelines diverge from the corpus and must be explained before mixing corpus labels into training.

### 6.4 Later (v1+)

Stress accuracy (word level), Pearson/Spearman correlation of `overall_0_100` with listener intelligibility, latency (owned by the P1-QA-1 regression suite).

---

## 7. Versioning and release

- Names: `benchmark-v0`, `benchmark-v0.1`, `benchmark-v1`... **Major** = new utterances or changed guidelines (results not comparable). **Minor** = label corrections after adjudication review, metadata fixes (results comparable, re-run and note).
- A release is a directory `qa/benchmark/releases/<version>/` containing `manifest.jsonl` (validated against `manifest.schema.json`), `labels/<annotator_id>/*.tsv`, `labels/adjudicated/*.tsv`, `agreement.json` (output of `kappa.py` for every pair and mode), `heldout_speakers.txt`, `RELEASE.md` (sampling seed, guideline version, licence sign-offs, known issues).
- **Audio is never committed to git.** The manifest stores `audio.uri` (object storage path) and `audio.sha256`; the release is only valid if every hash matches.
- Guidelines carry their own version (`guidelines.md` header). The manifest records `annotation.guideline_version` per utterance.
- A frozen release is immutable. Corrections go into a new minor version with a changelog.
- Every model evaluation report names the benchmark version, model version (`ScoringResult.model_version`) and commit of the metric code.

---

## 8. Getting the first 200 annotated (status: pending)

Nothing has been annotated yet. The fastest honest route:

1. **Licence (week 0).** P0-ML-1 confirms speechocean762 CC BY 4.0 and CMU ARCTIC terms; QA/ML lead writes to the L2-ARCTIC licensor for permission. Decide §3.1 vs §3.2 on the answer.
2. **Select (week 0–1).** Download speechocean762 (~520 MB) and the needed L2-ARCTIC / CMU ARCTIC speakers onto a project storage bucket (not git), run the seeded selection, write `manifest.jsonl` with `annotation.status = "pending"`.
3. **Pre-fill TextGrids.** Use the corpus's forced alignment (L2-ARCTIC `textgrid/`; for speechocean762 and CMU ARCTIC, an MFA alignment run by the ML team) so annotators correct labels, not boundaries. **Strip the corpus's error labels** from what annotators see: they must label blind.
4. **Recruit and calibrate** 4–6 annotators (`recruitment.md`); calibration round on 20 utterances *outside* v0.
5. **Double-annotate** all 200 (each utterance by 2 annotators, pairs rotated). Estimated effort: about 7 minutes per sentence per annotator with pre-aligned TextGrids → about 47 annotator-hours, plus about 10 hours adjudication.
6. **Compute agreement** with `kappa.py`, adjudicate disagreements, release `benchmark-v0` with `agreement.json`. Corpus labels are kept as a third, independent reference ("corpus annotator") for §6.3, not used as ground truth.

**Why not just use the corpus labels as v0?** It would be fastest, but (a) speechocean762's phone scores are aggregated across experts and L2-ARCTIC publishes no agreement figures, so we could not report kappa; (b) their conventions differ from ours (no explicit distortion class in L2-ARCTIC; speechocean762 scores rather than error types). Corpus labels are used to stratify selection and as a cross-check only.
