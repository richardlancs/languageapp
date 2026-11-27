# Consent model

**Component:** P0-SEC-1 · **Status:** draft, not approved. Needs approval from Richard and privacy counsel review.
**Related:** [data-classification.md](data-classification.md) · [retention-policy.md](retention-policy.md) · [training-data-filter.md](training-data-filter.md)

> Engineering policy draft, not legal advice. **[LEGAL]** marks points for counsel.

## 1. Consent types

The list is closed. These six values are the only valid `consent_type` values, and the backend `consents` table (P0-BE-1) uses the same list. Adding a type requires a change to this document and a migration owned by the backend lead.

| `consent_type` | What the learner agrees to | Required or opt-in | Default | Effect of not granting / revoking |
|---|---|---|---|---|
| `terms_of_service` | Terms of Service at `policy_version` | **Required** to create an account | n/a (must be granted) | Revoking means closing the account. The erasure workflow starts ([retention-policy.md](retention-policy.md) §4). |
| `privacy_policy` | Has been shown, and acknowledges, the privacy notice at `policy_version` | **Required** | n/a | Same as above. **[LEGAL]** under GDPR a privacy notice is information (Art. 13), not consent. This row records acknowledgement and which version was shown. It is not a lawful basis. |
| `audio_processing` | Our service records and processes their voice to score pronunciation and give feedback. Audio is kept for at most **30 days** (raw and normalised) and then deleted, unless `audio_storage` is granted. We never build a voiceprint or identify them by voice. | **Required to use speaking features** (asked at onboarding, before the first recording) | Unchecked. The learner must actively tick it or press "Allow". | No attempt can be created (API returns `403 consent_required`). The account still works for browsing, export and deletion. On revocation, all stored audio for the user is scheduled for deletion within 7 days, and derived scores are kept. |
| `audio_storage` | Keep my recordings longer (up to **12 months**) so I can listen to my progress | **Opt-in** | **Off** | Audio follows the 30-day default. On revocation, recordings older than 30 days are deleted within 7 days. |
| `model_training` | Use my recordings, and their scores, to improve Clearspeak's pronunciation models | **Opt-in** | **Off**. It must never be pre-ticked, bundled with another consent, or made a condition of service or of a discount. **[LEGAL]** a CCPA financial-incentive notice would be required if it ever were. | Audio is never exported to `ml/`. On revocation, the user's items are removed from the training corpus and from all future dataset versions ([training-data-filter.md](training-data-filter.md) §4). |
| `analytics` | Pseudonymous product analytics (which screens and drills are used) | **Opt-in** | **Off** | Only strictly necessary operational metrics with no user ID. Opt-in everywhere keeps one behaviour for all markets and matches EU/UK ePrivacy rules on non-essential storage and access. **[LEGAL]** confirm. |

### Why audio consents are separate rows
PIPL Art. 29 and Korea PIPA Art. 23(1) require **separate** consent for sensitive information. GDPR Art. 7(2) requires a consent request to be clearly distinguishable from other matters. Illinois BIPA §15(b) requires written notice of purpose and retention term plus a written release, which P.A. 103-0769 confirms can be an electronic signature. One row per purpose lets each be granted and withdrawn on its own.

### Lawful basis note **[LEGAL]**
The product principle is "explicit consent for audio" (section brief). Under GDPR, scoring a learner's audio could also rest on contract (Art. 6(1)(b)). Consent that is a condition of the service raises Art. 7(4) "freely given" questions. Counsel should decide whether `audio_processing` is the lawful basis or a transparency and BIPA-style release on top of contract. The engineering model works either way: the row is still required before recording.

## 2. Table shape (contract with P0-BE-1)

```sql
CREATE TYPE consent_type AS ENUM (
  'terms_of_service', 'privacy_policy', 'audio_processing',
  'audio_storage', 'model_training', 'analytics'
);

CREATE TABLE consents (
  id             uuid PRIMARY KEY,
  user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  consent_type   consent_type NOT NULL,
  policy_version text NOT NULL,
  granted_at     timestamptz NOT NULL DEFAULT now(),
  revoked_at     timestamptz NULL,
  CHECK (revoked_at IS NULL OR revoked_at >= granted_at)
);

-- at most one active consent per user per type
CREATE UNIQUE INDEX consents_one_active
  ON consents (user_id, consent_type) WHERE revoked_at IS NULL;
-- export filter and compliance queries
CREATE INDEX consents_type_active ON consents (consent_type, revoked_at);
```

(Illustrative DDL. The backend lead owns the real migration. An equivalent `text` plus `CHECK` instead of an enum is acceptable.)

### Semantics
- **Append-only history.** A grant inserts a row. A revocation sets `revoked_at` on the active row, exactly once. A re-grant inserts a **new** row. `granted_at` and `policy_version` are never updated, and rows are never deleted except by account erasure (cascade). This history is how we prove consent (GDPR Art. 7(1)) and is what the training filter reads.
- **Active consent** means a row exists with `revoked_at IS NULL` and its `policy_version` is in the set currently accepted for that type (section 3).
- **Time zone:** all timestamps are `timestamptz`, written by the server (never client-supplied).

### Schema requirements checklist for P0-BE-1
This is what reviewers check when the branches are reviewed together. **R** = required in schema v1, **Rec** = recommended, **Later** = needed before the named phase.

| # | Field / constraint | Level |
|---|---|---|
| 1 | `consents.id uuid PK` | R |
| 2 | `consents.user_id uuid NOT NULL` FK → `users.id` `ON DELETE CASCADE` | R |
| 3 | `consents.consent_type NOT NULL`, restricted to exactly the six values above | R |
| 4 | `consents.policy_version text NOT NULL` | R |
| 5 | `consents.granted_at timestamptz NOT NULL` | R |
| 6 | `consents.revoked_at timestamptz NULL` | R |
| 7 | `CHECK (revoked_at IS NULL OR revoked_at >= granted_at)` | R |
| 8 | Partial unique index `(user_id, consent_type) WHERE revoked_at IS NULL` | R |
| 9 | `attempts.audio_deleted_at timestamptz NULL`, set when both raw and normalised objects for the attempt are deleted | R |
| 10 | `attempts.audio_key` holds only an opaque path of UUIDs (no email, name or L1) | R |
| 11 | `users.deleted_at timestamptz NULL` (erasure requested; account disabled) | R |
| 12 | `users.age_confirmed_at timestamptz NULL` (18+ attestation; attempts refused while NULL) | R |
| 13 | `users.country_code char(2) NULL` (ISO 3166-1 alpha-2, used for regional rules and the export exclusion list) | R |
| 14 | Index `(consent_type, revoked_at)` on `consents` | Rec |
| 15 | `attempts.audio_retain_until timestamptz NULL` (set at creation from the consents held then; extended or shortened when `audio_storage` changes) | Rec |
| 16 | `users.subdivision_code text NULL` (ISO 3166-2, e.g. `US-IL`) for state-level rules | Rec |
| 16a | `users.last_active_at timestamptz NULL` (drives the 3-year audio hard cap and the inactivity job) | Rec |
| 17 | `training_exports`, `training_export_items` tables ([training-data-filter.md](training-data-filter.md) §5) | Later (before the first export, P2-ML-2) |
| 18 | `dsar_requests` table ([retention-policy.md](retention-policy.md) §5) | Later (P3-SEC-1) |
| 19 | Staff audio-access audit log | Later (before any production audio exists, P1) |

The API (`GET/PATCH /v1/me` with `consents`) should take grants and revocations as separate actions per type, and return the active state per type plus `policy_version`.

## 3. Policy versions and re-consent

- `policy_version` is a date-stamped identifier per document, e.g. `tos-2026-12-01`, `privacy-2026-12-01`, `audio-2026-12-01`, `training-2026-12-01`, `analytics-2026-12-01`. The exact text shown for each version is kept in the repo (or a CMS) for the life of any row that references it.
- Each type has a configured **accepted set** of versions. A **material change** (new purpose, longer retention, new recipient, new region) removes the old version from the set. Users then see a re-consent prompt, and their old row is treated as not active. For `model_training`, the export filter checks the accepted set ([training-data-filter.md](training-data-filter.md) §2), so a material change to the training notice automatically stops exports until users re-consent.
- Non-material edits (typos, clarifications) may keep the old version in the accepted set.

## 4. Granting consent (UX requirements for P1-FE-1)

- Each consent is its own control: no pre-ticked boxes, and no "accept all" that bundles `model_training` or `analytics`.
- `audio_processing` is requested at the mic-check step, before any recording, with a short plain-language notice: purpose, the 30-day retention, no voice identification, and a link to the full text. This doubles as the BIPA-style written notice and electronic release. **[LEGAL]** confirm the wording satisfies 740 ILCS 14/15(b).
- `model_training` is offered after the learner has used the product (not during signup), with an equally prominent "No thanks".
- The consent notice is shown in the learner's UI language. **[LEGAL]** several regimes (PIPL, PIPA, DPDP) expect notice in a language the person understands.

## 5. Revocation

- **Where:** account settings → Privacy shows every consent type, its state, the date granted and the version. One tap revokes it. Under GDPR Art. 7(3), withdrawal must be as easy as giving consent.
- **What happens synchronously:** set `revoked_at = now()` on the active row, and publish a `consent.revoked { user_id, consent_type, consent_id, ts }` event (NATS) for downstream jobs.
- **Downstream deadlines** (target, then hard limit):

| Revoked type | Action | Target | Hard limit |
|---|---|---|---|
| `audio_processing` | Block new attempts immediately; delete all audio objects; set `audio_deleted_at` | 24 h | 7 days |
| `audio_storage` | Re-compute `audio_retain_until` as created_at + 30 d; delete anything already past that | 24 h | 7 days |
| `model_training` | Stop future exports immediately (the filter reads live state); delete the user's items from `training-corpus` | 7 days | 30 days |
| `analytics` | Stop emitting events with the analytics ID; delete the analytics ID mapping so older events can no longer be linked | 24 h | 30 days |
| `terms_of_service` / `privacy_policy` | Account closure → full erasure workflow | see retention policy | 30 days |

- **Models already trained** are not retrained or "unlearned" on revocation by default. The training consent text must say so plainly. **[LEGAL]** confirm this is acceptable in each market. The EU position on personal data inside trained models is still developing.

## 6. Minors and age gating

**Policy: adults only (18+) at launch, in every market.** 18 is the highest threshold among our markets: India's DPDP Act treats anyone under 18 as a child and needs verifiable parental consent. Other thresholds: GDPR Art. 8 information-society consent at 16 by default, member states may lower to 13; UK 13 (DPA 2018 s.9); China PIPL under 14 is sensitive and needs guardian consent (Art. 28, 31); Korea PIPA under 14 needs legal-representative consent (Art. 22-2); US COPPA under 13. A single 18+ rule avoids running parental-consent flows before we have a children's-privacy plan.

Mechanism:
1. **Neutral age screen at signup.** Ask for date of birth (or month and year) without hinting at the required answer and without pre-filling. Compute ≥ 18 server-side. **Store only `users.age_confirmed_at`**, not the date of birth (data minimisation). **[LEGAL]** confirm self-declaration is enough for the launch markets. DPDP Rule 10 and similar rules may expect more for platforms aimed at children; we are not aimed at children.
2. If under 18: block account creation and do not store the date of birth or email. Show a neutral message. Rate-limit to discourage retrying with a different date.
3. If we later learn a user is under 18 (support report, own statement): suspend the account, delete all audio immediately, remove the user from training-corpus exports, and start erasure unless counsel advises otherwise.
4. B2B schools (later) need a separate children's-privacy design before any learner under 18 is onboarded.

## 7. Regional notes affecting consent **[LEGAL]**

- **Mainland China:** PIPL Art. 38 to 39 require a transfer mechanism (security assessment, standard contract or certification) **and separate consent** naming the overseas recipient before personal information leaves China. The CAC's 2024 Provisions on Promoting and Regulating Cross-Border Data Flows changed when each mechanism applies. The six consent types do **not** include `cross_border_transfer`. Options: (a) do not serve mainland China until P3-SEC-1's cross-border plan, (b) host in-region, or (c) add a seventh consent type through a coordinated schema change. **Recommendation:** (a) for launch. `users.country_code = 'CN'` stays excluded from training exports in every case until counsel clears it.
- **Korea:** PIPA Art. 28-8 restricts cross-border transfer and storage, with separate consent as one route. Hosting outside Korea needs the notice and consent wording checked.
- **Japan:** APPI Art. 28 restricts providing personal data to third parties in foreign countries; prior consent is the general route, with other routes in the Act. Check our processors' locations.
- **India:** DPDP Act s.6 consent and withdrawal, and the consent-manager framework (Rule 4, effective one year after notification) apply. Response deadlines in [retention-policy.md](retention-policy.md).
- **Illinois / US:** BIPA notice and release as in §4. The CCPA right to limit use of sensitive personal information may apply (see the data classification open items).

## Sources

- GDPR Art. 6, 7, 8, 13: https://eur-lex.europa.eu/eli/reg/2016/679/oj
- UK Data Protection Act 2018 s.9: https://www.legislation.gov.uk/ukpga/2018/12/section/9
- Illinois BIPA 740 ILCS 14/15 (text via FindLaw, official at ilga.gov): https://codes.findlaw.com/il/chapter-740-civil-liabilities/il-st-sect-740-14-15/ ; P.A. 103-0769: https://ilga.gov/ftp/Public%20Acts/103/103-0769.htm
- CCPA §1798.120(c), §1798.121, §1798.125(b) (financial incentives): https://cppa.ca.gov/regulations/pdf/cppa_act.pdf
- PIPL Art. 28, 29, 31, 38, 39: https://subsites.chinadaily.com.cn/spp/2021-12/29/c_948419_2.htm
- Korea PIPA Art. 22-2, 23, 28-8: https://elaw.klri.re.kr/eng_service/lawViewContent.do?hseq=75275
- Japan APPI (Japanese Law Translation): https://www.japaneselawtranslation.go.jp/en/laws/view/4241
- India DPDP Rules 2025, PIB release 14 Nov 2025: https://www.pib.gov.in/PressReleasePage.aspx?PRID=2190014
- US COPPA Rule, 16 CFR Part 312: https://www.ecfr.gov/current/title-16/chapter-I/subchapter-C/part-312
