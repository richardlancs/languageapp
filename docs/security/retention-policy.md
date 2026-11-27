# Retention policy

**Component:** P0-SEC-1 · **Status:** draft, not approved. Needs Richard's approval and counsel review. Once approved, a public version of the audio retention schedule must be published with the privacy policy (Illinois BIPA 740 ILCS 14/15(a) requires a publicly available written retention schedule for biometric data).
**Related:** [data-classification.md](data-classification.md) · [consent-model.md](consent-model.md) · [training-data-filter.md](training-data-filter.md)

> Engineering policy draft, not legal advice. **[LEGAL]** marks points for counsel.

## 1. Principles

- Keep data only as long as its purpose needs (GDPR Art. 5(1)(e); PIPL Art. 47; Korea PIPA Art. 21 "destroy without delay").
- Audio has the shortest default retention of any personal data we hold.
- Every period below is a **maximum**. Jobs may delete earlier.
- **Hard cap for any voice audio:** 3 years from the learner's last interaction, whatever their consents say. This mirrors the outer limit in 740 ILCS 14/15(a), applied everywhere.
- Backups expire on their own schedule (≤ 35 days), so deleted data is gone from backups within 35 days of deletion from the live system. Restores from backup must re-apply the deletion log before the data is served again.

## 2. Retention schedule

| Data class | Default retention | Extended by | Deleted on account erasure | Mechanism |
|---|---|---|---|---|
| Raw audio (original upload) | **30 days** from `attempts.created_at` | `audio_storage` → up to **12 months** from creation, while consent stays active | Yes, within 7 days | Daily retention job (§3) plus object-storage lifecycle rule as a backstop |
| Normalised audio | **30 days** | `audio_storage` → 12 months | Yes, within 7 days | Same |
| Audio in failed or abandoned attempts (`created`, `uploaded`, `failed`) | **24 hours** | none | Yes | Retention job |
| Training corpus copies | Until the `model_training` consent is revoked, the account is erased, or **3 years from last interaction**, whichever is first | none | Yes, within 30 days | Corpus purge job ([training-data-filter.md](training-data-filter.md) §4) |
| Derived scores (`attempt_results`, `phone_results`, mastery) | Life of the account | n/a | Yes | Cascade delete. **[DECISION]** whether to keep fully anonymised aggregates; that is allowed only if they cannot be linked back to a person. |
| Account data (`users`, `user_profiles`) | Life of the account | n/a | Yes (30-day hard limit) | Erasure workflow (§4) |
| Inactive accounts | Accounts with no login for **24 months** get an email warning; erased 60 days later if still inactive | n/a | n/a | Inactivity job. **[LEGAL]** confirm the period. India's DPDP Rules set inactivity-based erasure for certain classes of large platforms; check whether any apply to us. |
| Consent records | Life of the account + **3 years** after erasure, reduced to `consent_type`, `policy_version`, `granted_at`, `revoked_at` and a salted hash of the user ID | n/a | Kept as proof of consent (GDPR Art. 7(1)) | Erasure workflow moves them to a `consent_evidence` archive. **[LEGAL]** confirm the period against limitation periods in each market (BIPA claims in particular). |
| Sessions / auth tokens | Session lifetime (rotation per P1-BE-1); revoked tokens deleted from Redis on expiry | n/a | Yes, immediately | Redis TTL |
| Analytics events (opt-in) | **13 months**, then aggregated or deleted | n/a | The analytics ID mapping is deleted, so remaining events become unlinkable | Analytics TTL (ClickHouse `TTL` clause, Phase 2) |
| Operational logs and traces | **30 days** | Security-incident hold | Not linked; they age out | Log backend retention |
| Staff audio-access audit log | **3 years** | Legal hold | Not deleted (it records actions, not audio) | Append-only store |
| Training export manifests | Life of any model trained on them | n/a | User IDs in manifests replaced with a tombstone on erasure | [training-data-filter.md](training-data-filter.md) §5 |
| DSAR records | 3 years after closure | n/a | Not deleted (proof we handled the request) | `dsar_requests` |
| Billing records (Phase 3) | As tax law requires, per jurisdiction **[LEGAL]** | n/a | Kept for the legal period, minimised | Billing module |

### How `audio_retain_until` is computed (recommended field)
```
base        = attempts.created_at
if attempt.status in (created, uploaded, failed) after 24 h  -> base + 24 h
elif active audio_storage consent                             -> base + 12 months
else                                                          -> base + 30 days
always clamp to: users.last_active_at + 3 years
```
The rule is re-computed when `audio_storage` is granted or revoked. A grant can only extend audio that still exists; it does not bring back deleted audio.

An active `model_training` consent does **not** extend production retention. The weekly export copies eligible audio into the training corpus before the 30-day deletion ([training-data-filter.md](training-data-filter.md) §3).

## 3. Deletion jobs

All jobs are idempotent, run in the backend (Rust, `core` crate scheduled tasks or a separate worker), emit metrics and alert on failure. They delete through the object-storage API, never by trusting lifecycle rules alone. Lifecycle rules are a backstop, set 7 days longer than the policy.

| Job | Schedule | Selects | Does | Success signal |
|---|---|---|---|---|
| `audio-retention` | Daily | `attempts WHERE audio_deleted_at IS NULL AND audio_retain_until < now()` (or the formula above) | Delete raw and normalised objects, then set `audio_deleted_at = now()` | Count of overdue undeleted audio = 0; alert if any object is > 24 h past its date |
| `consent-revocation` | Event-driven on `consent.revoked`, plus an hourly sweep | Revocations not yet processed | Apply the actions in [consent-model.md](consent-model.md) §5 | Revocation lag p99 < 24 h |
| `account-erasure` | Hourly | `users WHERE deleted_at IS NOT NULL` and not yet purged | §4 | Erasure within 30 days of the request; target 7 days |
| `corpus-purge` | Daily | Training corpus items whose user has no active `model_training` consent, is erased, or is past the 3-year cap | Delete objects, write a deletion record, mark manifest items purged | Reconciliation check ([training-data-filter.md](training-data-filter.md) §6) passes |
| `inactivity` | Weekly | No login for 24 months | Send warning; erase after 60 days | n/a |
| Lifecycle backstop | Object-storage rule | Objects in `audio/` older than 12 months + 7 days | Provider deletes | Should never fire for live data; investigate if it does |

## 4. Account erasure workflow

1. The learner requests deletion in settings (re-authentication required) or via a DSAR. Set `users.deleted_at`, revoke all sessions, block login, and revoke all active consents with `revoked_at = now()`.
2. Within 7 days (hard limit 30): delete all audio objects for the user (`audio/{user_id}/` prefix), training corpus items, and analytics ID mappings. Delete rows in `attempts`, `attempt_results`, `phone_results`, mastery state, `user_profiles` and `users`. Move consent evidence to the archive (§2). Replace the user ID with a tombstone in training manifests.
3. Write a completion record to `dsar_requests` (or an erasure log) holding no personal data beyond a salted hash.
4. Confirm by email (the address is erased after the confirmation is sent).
5. Backups age out within 35 days.

Exceptions where we may keep data: legal hold, fraud or abuse investigation, tax records. Each exception is logged with its reason. **[LEGAL]**

## 5. DSAR outline (export and delete)

Full tooling is P3-SEC-1. This section fixes the shape now so the Phase 1 schema supports it.

| Right | GDPR / UK GDPR | CCPA/CPRA | PIPL | Korea PIPA | Japan APPI | India DPDP |
|---|---|---|---|---|---|---|
| Access / copy | Art. 15 | §1798.110 / .115 | Art. 45 | Art. 35 | Art. 33 | s.11 |
| Portability | Art. 20 | §1798.130(a)(2) (portable format) | Art. 45 | Art. 35-2 **[LEGAL]** applicability | n/a | n/a |
| Erasure | Art. 17 | §1798.105 | Art. 47 | Art. 36 | Art. 35 (limited) | s.12 |
| Withdraw consent | Art. 7(3) | n/a (opt-out / limit) | Art. 15 | Art. 37 | n/a | s.6(4) |
| Response deadline | One month, extendable by two more (Art. 12(3)). UK: the DUAA 2025 adds "reasonable and proportionate search" and a stop-the-clock for clarification. | 45 days, extendable by 45 (§1798.130) | **[LEGAL]** | **[LEGAL]** Enforcement Decree sets short deadlines | **[LEGAL]** | Up to 90 days under the DPDP Rules (PIB summary) |

**Our single standard: complete in 30 days or fewer for everyone**, with the shortest applicable statutory deadline taking precedence where counsel identifies one. Target self-serve: export ready within 48 hours.

**Export** (self-serve in settings, Phase 1 MVP acceptable):
- `profile.json`: account and profile fields
- `consents.json`: full consent history with policy versions
- `attempts.json`: attempts with ScoringResult and phone results
- `audio/`: every recording still retained (original format)
- `training.json`: whether, and in which dataset versions, their audio was used for training
- Delivered as a ZIP through a presigned URL valid for 24 hours and available only to the authenticated user. The export object itself is deleted after 7 days.

**Identity verification:** an authenticated session plus recent re-authentication. Requests by email are routed to the in-app flow. We do not ask for extra identity documents. **[LEGAL]** confirm for authorised agents under the CCPA.

**Schema needed (Later, P3-SEC-1):** `dsar_requests (id, user_id NULL, user_id_hash, kind {export, erase, access, correct}, received_at, due_at, completed_at, channel, notes)`.

## 6. Open items

- **[LEGAL]** All the [LEGAL] cells above: deadlines in PIPL, PIPA and APPI; the consent-evidence period; billing retention.
- **[DECISION]** Whether the 30-day raw audio default can be shortened. Keeping only normalised audio and deleting the original right after normalisation is better minimisation, if support and debugging do not need the original.
- **[DECISION]** The 12-month cap for `audio_storage`.
- **[OPS]** Backup retention ≤ 35 days and lifecycle rules in IaC (P0-OPS-1 / infrastructure-devops.md).

## Sources

- GDPR Art. 5(1)(e), 7, 12(3), 15, 17, 20: https://eur-lex.europa.eu/eli/reg/2016/679/oj
- UK Data (Use and Access) Act 2025, GOV.UK summary of data protection changes: https://www.gov.uk/guidance/data-use-and-access-act-2025-data-protection-and-privacy-changes ; ICO, A guide to subject access: https://ico.org.uk/for-organisations/uk-gdpr-guidance-and-resources/subject-access-requests/a-guide-to-subject-access/
- CCPA §1798.105, .110, .115, .130: https://cppa.ca.gov/regulations/pdf/cppa_act.pdf
- Illinois BIPA 740 ILCS 14/15(a): https://codes.findlaw.com/il/chapter-740-civil-liabilities/il-st-sect-740-14-15/
- PIPL Art. 15, 45, 47: https://subsites.chinadaily.com.cn/spp/2021-12/29/c_948419_2.htm
- Korea PIPA Art. 21, 35 to 37: https://elaw.klri.re.kr/eng_service/lawViewContent.do?hseq=75275
- Japan APPI: https://www.japaneselawtranslation.go.jp/en/laws/view/4241
- India DPDP Rules 2025 (90-day response, phased timeline): https://www.pib.gov.in/PressReleasePage.aspx?PRID=2190014
