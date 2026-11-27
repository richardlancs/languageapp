# Training-data filter

**Component:** P0-SEC-1 · **Status:** draft, not approved. The pipeline is built in Phase 2 (P2-ML-2, P2-BE event sink), but this rule is fixed now so that nothing built in Phase 1 can bypass it.
**Related:** [consent-model.md](consent-model.md) · [retention-policy.md](retention-policy.md) · [data-classification.md](data-classification.md) · `sections/speech-ai-models.md` (P2-ML-2)

## 1. The rule

> **Learner audio reaches `ml/` only through the training export job. The job includes an attempt only if, at the moment of export, its owner holds an active `model_training` consent and every other condition in §2 holds. Nothing else may copy production audio, scores or phone results into any training, evaluation or fine-tuning dataset.**

Corollaries:
- `ml/` (Python, offline) never has credentials for the production audio bucket or the production database. It reads only from the `training-corpus` bucket, and only the objects listed in a signed export manifest.
- Consent is checked **at export time against live state**, never against a cached flag, a copy in ClickHouse, or the state when the audio was recorded.
- The same rule covers derived data used for training (ScoringResult, phone results paired with audio). Fully anonymised aggregates with no per-utterance rows (e.g. error-rate tables by L1) are not covered. **[LEGAL]** confirm the anonymisation standard.
- Evaluation benchmarks (P0-QA-1) are training-adjacent and follow the same rule for any production audio.

## 2. Eligibility predicate

An attempt `a` owned by user `u` is eligible at export time `T` only when **all** of these hold:

| # | Condition | Why |
|---|---|---|
| E1 | `u` has a `consents` row with `consent_type = 'model_training'`, `revoked_at IS NULL`, `policy_version` in the accepted training set | Opt-in, current notice |
| E2 | That row's `granted_at <= a.created_at` | Only audio recorded **while** consent was active. Audio recorded before opt-in is not retroactively included. **[DECISION/LEGAL]** this is deliberately conservative. |
| E3 | `u` has an active `audio_processing` consent | No audio processing at all without it |
| E4 | `a.audio_deleted_at IS NULL` and the normalised object exists | Nothing to export otherwise; never resurrect |
| E5 | `u.deleted_at IS NULL` | Erasure in progress |
| E6 | `u.age_confirmed_at IS NOT NULL` | Adults only |
| E7 | `u.country_code` is not in the export exclusion list (initially `CN`; add others on counsel's advice) | Cross-border rules (PIPL Art. 38 to 39) |
| E8 | `a.status = 'scored'` and the audio-quality flags pass | Data quality, and no stray silent or failed uploads |
| E9 | `u` is not suspended or under an abuse or legal hold | Safety |

Reference query (illustrative; the backend owns the real one, in `crates/store`):

```sql
SELECT a.id AS attempt_id, a.user_id, c.id AS consent_id, c.policy_version
FROM attempts a
JOIN users u     ON u.id = a.user_id
JOIN consents c  ON c.user_id = a.user_id
                AND c.consent_type = 'model_training'
                AND c.revoked_at IS NULL
                AND c.policy_version = ANY($accepted_training_versions)
                AND c.granted_at <= a.created_at
JOIN consents p  ON p.user_id = a.user_id
                AND p.consent_type = 'audio_processing'
                AND p.revoked_at IS NULL
WHERE a.audio_deleted_at IS NULL
  AND a.status = 'scored'
  AND u.deleted_at IS NULL
  AND u.age_confirmed_at IS NOT NULL
  AND (u.country_code IS NULL OR u.country_code <> ALL($excluded_countries))
  AND a.id NOT IN (SELECT attempt_id FROM training_export_items)   -- incremental
FOR SHARE OF c;  -- consent cannot be revoked mid-export; a revoke waits or wins before the read
```

`country_code IS NULL` passing E7 is an open question. **[DECISION]** The conservative choice is to exclude unknown countries.

## 3. Export job

- **Owner:** backend (a Rust worker). It is **not** in `ml/`, so the decision about consent sits in reviewed, typed code next to the schema.
- **Schedule:** weekly, and more often than the 30-day audio retention, so consenting users' audio is captured before production deletion.
- **Steps:**
  1. Open a transaction and run the eligibility query (§2).
  2. Copy each normalised audio object from the production audio bucket to `training-corpus/{dataset_version}/{random_item_id}.wav`. The corpus object key does **not** contain `user_id`; the mapping lives only in `training_export_items`.
  3. Write the labels (target text, expected phones, ScoringResult, L1, accent), with no email, name or account fields.
  4. Insert `training_exports` and `training_export_items` rows; commit.
  5. Write a manifest (JSON lines: `item_id, sha256, labels_ref`), sign it (KMS signing key) and store it next to the dataset. `ml/` loaders must verify the signature and refuse unsigned or unknown manifests.
- **Two-person rule** for changes to the eligibility query or exclusion list: a PR needs approval from the security owner.

## 4. Revocation propagation

When `model_training` is revoked (or the account is erased, or E5 to E9 stop holding):

| Step | When | What |
|---|---|---|
| 1 | Immediately | `revoked_at` is set. Every later export run excludes the user automatically, because the filter reads live state. |
| 2 | Within 7 days target, 30 days hard limit | The `corpus-purge` job deletes every `training-corpus` object for the user's `training_export_items`, sets `purged_at`, and writes a deletion record. |
| 3 | At the next dataset build | Datasets are built from manifests minus purged items. A dataset version containing purged items is marked **superseded** and may not be used to start new training runs. |
| 4 | Models already trained | Not retrained by default. The consent text states this. Each model's model card lists the dataset versions it used, so a retrain can be scoped if counsel requires one. **[LEGAL]** confirm per market. |
| 5 | Copies outside the corpus | Not allowed: no local copies, notebooks with embedded audio, or third-party labelling tools. Any approved labelling vendor needs a DPA, works from the corpus only, and receives purge notices with the same deadline. |

## 5. Audit trail (schema needed before the first export)

```text
training_exports (
  id uuid PK, dataset_version text, created_at timestamptz,
  accepted_policy_versions text[], excluded_countries text[],
  item_count int, manifest_sha256 text, query_git_sha text, created_by text
)
training_export_items (
  export_id uuid FK, item_id uuid UNIQUE, attempt_id uuid,
  user_id uuid NULL,            -- tombstoned (NULL + user_id_hash kept) on erasure
  user_id_hash text, consent_id uuid, purged_at timestamptz NULL
)
```

Together with the `consents` history this answers, for any training item: who it came from (until erasure), under which consent row and policy version, in which export, and when it was purged. These tables are append-only apart from `purged_at` and the erasure tombstone.

## 6. Verification controls

- **Reconciliation job (daily):** every `training_export_items` row with `purged_at IS NULL` must still satisfy E1, E3, E5, E6 and E7. Any violation pages the security owner and triggers an immediate purge of that item.
- **Bucket inventory check (weekly):** every object in `training-corpus` maps to a non-purged `training_export_items` row. Orphans are deleted and investigated.
- **Tests (Phase 2, QA):** integration tests that seed users in each consent state (never granted, granted after recording, revoked, re-granted, under-age, excluded country, deleted) and assert the export includes exactly the eligible set.
- **Access logging:** reads from `training-corpus` by people (not jobs) are logged and reviewed monthly.

## 7. Open items

- **[LEGAL]** Whether training on voice audio for a phoneme recogniser (no speaker identification) counts as biometric processing anywhere. It changes the notice wording, not this filter.
- **[LEGAL]** Whether opt-in consent alone is enough to use EU/UK audio for training, or a DPIA and further safeguards are needed.
- **[DECISION]** E2 (no retroactive inclusion) and treating an unknown country as excluded.
- **[DECISION]** Whether research staff may ever hold local copies (default: no).

## Sources

- GDPR Art. 5(1)(b) purpose limitation, Art. 7(3) withdrawal, Art. 17 erasure, Art. 35 DPIA: https://eur-lex.europa.eu/eli/reg/2016/679/oj
- PIPL Art. 38 to 39 (cross-border): https://subsites.chinadaily.com.cn/spp/2021-12/29/c_948419_2.htm
- Illinois BIPA 740 ILCS 14/15 (retention, disclosure limits): https://codes.findlaw.com/il/chapter-740-civil-liabilities/il-st-sect-740-14-15/
