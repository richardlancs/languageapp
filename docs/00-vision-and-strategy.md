# Vision and strategy (CEO view)

## The problem

Hundreds of millions of people from Asian language backgrounds speak English well enough to work and study in it, yet are still misunderstood or judged by their accent. The errors are not random. They come from the sound system of the learner's first language (L1):

- **Mandarin:** final consonants dropped or added (/t/, /d/), /θ/ and /ð/ as /s/, /z/, /f/, /d/; /v/ vs /w/; syllable-timed rhythm; tone habits bleeding into intonation.
- **Japanese:** /l/ vs /r/; vowel epenthesis ("strike" → "sutoraiku"); /θ/ → /s/; /v/ → /b/; flat pitch accent instead of stress.
- **Korean:** /f/ → /p/; /z/ → /dʒ/; /l/ vs /r/; final stops unreleased; lack of tense/lax vowel contrast.
- **Vietnamese / Thai:** final consonant clusters simplified; tone transfer; /ʃ/ vs /s/.
- **Cantonese:** /n/ vs /l/; final consonants unreleased; vowel length.
- **Hindi / Indian English:** /v/ vs /w/ merged; retroflex /t/ /d/; syllable timing.

Generic language apps grade "right or wrong" on whole words. Teachers who can diagnose sound-level errors cost $30 to $80 an hour. That gap is the business.

## The product in one sentence

Speak for ten seconds, and the app tells you which exact sounds you are getting wrong, why (because of your first language), and gives you the shortest path of drills to fix them, then proves you improved.

## Who we serve first

1. **Primary:** adult professionals and university students (ages 18 to 40) from China, Japan, Korea, Vietnam and India, preparing for interviews, presentations, IELTS/TOEFL speaking, or work abroad.
2. **Secondary (later):** schools and tutoring centres who want a pronunciation lab for their students (B2B seats).

## What makes us win

1. **L1-aware diagnosis.** We know the learner's first language and expect its specific errors. Feedback says "you replaced /θ/ with /s/, which is common for Mandarin speakers; put your tongue between your teeth," not "try again."
2. **Phoneme-level accuracy.** Scoring at the sound level, plus word stress and sentence rhythm, not just a word-level ASR transcript.
3. **Adaptive engine.** Every attempt updates a per-sound mastery model. The next exercise is the one most likely to move the learner's intelligibility, scheduled with spaced repetition.
4. **Fast and cheap to run.** Rust services and self-hosted open speech models give sub-second feedback at a cost per learner that supports a low-priced subscription in Asian markets.
5. **Measurable progress.** An "intelligibility score" learners can watch move week by week.

## What we will not do (for now)

- Teach grammar, vocabulary or general English. We are a pronunciation specialist.
- Build native mobile apps before the web product proves retention. (We design the API to be mobile-ready.)
- Train large models from scratch. We fine-tune and compose proven open models.
- Promise "accent removal." Our goal is intelligibility and confidence, and our language says so.

## Business model (initial hypothesis)

- Free tier: diagnostic test and a limited number of daily drills.
- Pro subscription: unlimited drills, conversation practice, detailed reports. Regional pricing.
- B2B later: classroom dashboards for teachers.

## Success metrics

| Metric | Target at public beta |
|---|---|
| Time from end of speech to feedback on screen | under 1.5 s (p95) for a sentence |
| Phoneme error detection agreement with expert annotators | F1 ≥ 0.75 on our benchmark |
| Day-7 retention | ≥ 35% |
| Learners who show measurable improvement on their top-3 weak sounds after 2 weeks | ≥ 60% |
| Inference cost per active learner per month | under $0.40 |

## Key risks and how we answer them

| Risk | Response |
|---|---|
| Open models mis-score accented speech and frustrate learners | Phase 0 model bake-off on L2 speech corpora; human-annotated benchmark; confidence thresholds so we stay silent rather than give wrong feedback |
| Voice data is sensitive (biometric in some jurisdictions) | Explicit consent, short default retention, opt-in for model improvement, regional storage (see security doc) |
| Rust ML ecosystem is younger than Python | Inference in Rust through ONNX Runtime; Python allowed only in the offline training/eval toolchain, never in the request path |
| Content quality | A linguist-owned content pipeline with review, not purely AI-generated drills |
