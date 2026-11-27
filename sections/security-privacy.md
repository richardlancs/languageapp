# Section brief: Security and privacy

**Owner:** security lead / security agent
**Read first:** `docs/02-system-architecture.md`

## Mission

Voice recordings are personal data, and in some jurisdictions voiceprints are biometric data. Learners must trust us with their voice. Collect the minimum, keep it for the shortest time, and make consent explicit.

## Principles

- **Purpose-limited consent.** Two separate consents: (1) process my audio to give me feedback (required to use the product); (2) use my audio to improve the models (optional, off by default, revocable).
- **Short retention by default.** Raw audio deleted after a short window (proposal: 30 days) unless the learner opts in to keep a history or to model improvement. Scores and derived features (no audio) kept for progress.
- **No speaker identification.** We never build voiceprints or identify people by voice.
- **Data subject rights.** Export and delete everything from the account settings.
- **Regional awareness.** Plan for GDPR (EU/UK users), China PIPL (cross-border transfer rules for learners in mainland China), Japan APPI, Korea PIPA, India DPDP Act, and US state biometric laws. Legal review before public beta.
- **Minors.** Adults only at launch (18+), until a children's-privacy plan exists.

## Technical controls

- TLS everywhere; HSTS; secure, httpOnly, SameSite cookies; CSRF protection on cookie-auth routes.
- Argon2id for passwords; OAuth via well-maintained crates; session revocation.
- Audio objects encrypted at rest, keyed by random IDs, accessed only via short-lived presigned URLs.
- Least-privilege service accounts; secrets in a secret manager; `cargo deny` / `cargo audit` in CI.
- LLM calls send only what is needed (scores, words, L1, level): no raw audio, no names, no email.
- Audit log of access to user audio by staff (should be near zero).
- Rate limiting and abuse protection on auth and attempt endpoints.

---

## Phase 0

### P0-SEC-1 Data classification, consent model, retention policy
Classify data (account, audio, derived scores, analytics), define consent records (type, version, timestamps), retention periods, and the model-training data pipeline filter (only opt-in audio flows to `ml/`).
**Done:** policy approved; consent fields present in schema P0-BE-1.

## Phase 3

### P3-SEC-1 Security review and compliance
Threat model, external penetration test, DSAR export/delete tooling verified end to end, privacy policy and terms with legal review, cross-border data plan for China.
**Done:** no open high/critical findings; export and delete flows verified.
