# Section brief: QA and evaluation

**Owner:** QA lead + ML evaluation lead
**Read first:** `docs/02-system-architecture.md`, `sections/speech-ai-models.md`

## Mission

Two jobs. (1) Software quality: the product works, every release. (2) Scoring quality: our verdicts about a learner's speech agree with expert listeners. Job 2 is the product's credibility; treat the benchmark as a first-class asset.

## The benchmark

- Utterances from each launch L1 (target: 300 per L1 by end of Phase 1, 1,000 per L1 by Phase 3), covering items from the seed bank, plus native-speaker controls.
- Each utterance annotated by at least 2 trained annotators: per-phone label (correct / substitution with what / deletion / insertion / distortion), word stress, and an overall intelligibility rating.
- Inter-annotator agreement reported (Cohen's kappa); disagreements adjudicated.
- Frozen test split never used for training. Versioned (`benchmark-v0`, `v1`, ...).
- Metrics: mispronunciation detection precision / recall / F1 (overall and per L1, per phoneme), false-error rate (we said wrong when it was right), phone error rate, stress accuracy, correlation of intelligibility score with listeners.

---

## Phase 0

### P0-QA-1 Benchmark design and annotation guidelines
Annotation guidelines with audio examples, annotator recruitment plan (phonetics students or teachers per L1), tooling (a simple annotation UI or an existing tool such as Praat TextGrids or Label Studio), first 200 utterances annotated as `benchmark-v0`.
**Done:** guidelines merged; v0 annotated with kappa reported.

## Phase 1

### P1-QA-1 Test suites
- Rust unit and property tests (for example `proptest` on audio decode and alignment invariants).
- Contract tests: API handlers vs. `openapi.yaml`; scoring gRPC vs. `proto/`.
- End-to-end core loop: Playwright drives the web app with a fake microphone (pre-recorded WAVs) and checks the result view.
- Scoring regression suite: fixed audio set with expected outputs; CI fails if metrics drop beyond tolerance or latency exceeds budget.
**Done:** all suites run in CI on every PR.

## Phase 2

### P2-QA-1 Engine simulation and A/B framework
Synthetic learners with per-skill true ability and learning/forgetting curves, driven by L1 profiles. Replay any engine version and compare predicted gain, review load and success rate. Feature-flag based A/B for live experiments, with pre-registered metrics.
**Done:** engine PRs include a simulation report.

## Phase 3

### P3-QA-1 Launch readiness
Cross-browser/device matrix, WCAG 2.1 AA audit, load tests (with DevOps), exploratory testing per L1 with native-speaker testers, bug bar: zero open P0/P1.
