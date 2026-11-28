# Regional compliance notes (draft)

> **Not legal advice. Needs counsel.** This is an engineering summary of obligations as the author understands them, written to give lawyers a starting list. Every statement may be wrong or out of date; every **[COUNSEL]** item must be decided by a qualified lawyer in that jurisdiction before public beta. Laws change; dates and article numbers must be re-verified.

**Product facts that drive the analysis:** adults only (18+ self-attestation); we record learner speech and process it with on-device-class models running on our own infrastructure; no speaker identification or voiceprints; optional `model_training` consent; raw audio 30 days by default (365 with `audio_storage`); LLM calls carry no audio, names or emails; billing through Stripe with only a user id sent; data stored in one region today (local). Rights tooling: `crates/dsar` ([dsar-runbook.md](dsar-runbook.md)); consent and retention: [consent-model.md](consent-model.md), [retention-policy.md](retention-policy.md).

## Summary matrix

| Regime | Voice data treated as | Legal basis we rely on | Cross-border rule | DSAR rights we support | Biggest open question |
|---|---|---|---|---|---|
| EU GDPR / UK GDPR | Personal data; biometric (special category) only if used to identify a person, which we do not | Contract (feedback) + explicit consent for `model_training`; legitimate interest for security | Transfers need SCCs / UK IDTA or adequacy | Access, portability, erasure, rectification, objection, withdraw consent | **[COUNSEL]** DPIA, representative, whether training use needs explicit consent per purpose |
| China PIPL | Personal information; voice may be sensitive PI if it identifies individuals, requiring separate consent | Separate consent for sensitive PI and for cross-border transfer | Security assessment, standard contract or certification for transfers out of China; localisation duties for large processors | Access, copy, correction, deletion, explanation | **[COUNSEL]** whether to serve mainland China at all (see section 7) |
| Korea PIPA | Personal information; biometric data is sensitive information | Separate consent for sensitive information and for overseas transfer | Notice and consent (or exceptions) for overseas transfer | Access, correction, deletion, suspension, withdrawal | **[COUNSEL]** whether voice for pronunciation scoring counts as sensitive biometric data |
| Japan APPI | Personal information; "special care-required" excludes ordinary voice unless identifying | Purpose notification, consent for third-party and overseas provision | Consent with information on destination country's regime, or equivalent measures | Disclosure, correction, cessation of use, deletion in limited cases | **[COUNSEL]** wording of purpose of use for model improvement |
| India DPDP Act 2023 and Rules | Digital personal data | Consent (clear, specific, withdrawable); legitimate uses are narrow | Allowed except to countries the Government restricts | Access to summary, correction, erasure, grievance redressal, nominate a person | **[COUNSEL]** notice in English plus Scheduled Languages, consent manager, children's rule (we are 18+) |
| Vietnam PDPD (Decree 13/2023) | Personal data; "sensitive" list includes biometric data | Consent (explicit, per purpose); impact assessment dossier | Transfer abroad needs an impact assessment dossier filed with the authority (MPS) | Access, correction, deletion, restriction, objection, withdrawal | **[COUNSEL]** filing duty and timing; local law developments (a Data Law and PDP Law were being enacted) |
| US (reminder) | Illinois BIPA, Texas, Washington biometric laws if voiceprints | Written release for voiceprints; we create none | n/a | CCPA/CPRA rights | **[COUNSEL]** confirm our "no voiceprint" design and wording in the notice |

## 1. EU and UK GDPR

- Role: controller for learner data; Stripe, hosting and any LLM host are processors (DPAs needed). **[COUNSEL]** EU/UK representative (Art. 27) if no establishment.
- Lawful basis: contract for the core feedback loop (`audio_processing` consent is required to use the product, which is a product rule, not Art. 7 consent); explicit consent for `model_training` and `analytics`; consent is granular, withdrawable and logged (`consents`). **[COUNSEL]** whether a pronunciation model qualifies as biometric (Art. 9) if it can implicitly identify speakers; we state that we do not identify.
- DPIA (Art. 35): recommended before launch (large-scale voice, learning profiles). Draft inputs: data inventory (data-classification), retention, risks (this folder).
- Rights: Art. 15, 17, 20 via DSAR export and delete; Art. 7(3) via consent withdrawal (audio purge, corpus purge). Response within one month (policy: 30 days).
- Transfers: if data leaves EU/UK, SCCs or IDTA plus transfer impact assessment. Local hosting today means none.
- Breach notification: 72 hours to the authority; needs an incident runbook (ops).
- Minors: 18+ only; **[COUNSEL]** age-gate sufficiency.
- UK: DUAA 2025 changes (see retention-policy.md) to be re-verified.

## 2. China PIPL

- Mainland learners are the highest-risk market. Voice used for scoring is personal information; if counsel treats it as sensitive PI, **separate consent**, necessity and impact assessment are required.
- Cross-border: sending data of people in China to servers elsewhere needs a mechanism (security assessment, standard contract filing or certification) depending on volumes and categories. `E7` in the training filter already excludes `country_code = CN` from training export.
- Local representative or dedicated entity, a China-region deployment and ICP/licensing for hosting are likely needed to serve the market. **[COUNSEL]** decide: block China sign-up at launch, or build the China data plan below.
- Draft **China data plan** (decision for Richard, not implemented): (a) launch without mainland China (country gate at registration, document in terms); or (b) separate China region (own database, bucket, KMS keys, no cross-border replication, no training export), local entity, standard contract filed, separate consent screens in Simplified Chinese, local LLM/ASR only. Our architecture (everything self-hosted, no third-party speech APIs) makes (b) technically feasible: the DSAR and retention workers are per-deployment.
- Rights: access, copy, correction, deletion, explanation of automated decisions (our scores are advisory; **[COUNSEL]**).

## 3. Korea PIPA

- Biometric information is sensitive information requiring separate consent. **[COUNSEL]** whether pronunciation features derived from voice count; conservative stance: obtain separate explicit consent in Korean at registration for `audio_processing`.
- Overseas transfer needs notice (items, destination, purpose, retention) and consent unless an exception applies; local representative may be required for foreign operators above thresholds.
- Rights: access, correction, deletion, suspension of processing, withdrawal; short statutory deadlines (days, not a month). **[COUNSEL]** confirm; our 30-day standard may be too slow for Korea.
- Breach notice to individuals and the authority promptly (counsel to confirm the hours).

## 4. Japan APPI

- Notify purpose of use at collection; for model improvement name it explicitly. Third-party and overseas provision need consent with prescribed information (destination country, its regime, measures). Processors (Stripe, hosting) are entrusted parties; supervise.
- Rights: disclosure (including electronic), correction, cessation, deletion on specified grounds. Respond without delay; counsel to confirm fees and timelines.
- Breach reporting to the PPC and individuals for defined incidents.

## 5. India DPDP Act and Rules

- Notice and consent before processing, in clear language, available in English and the Scheduled Languages (Hindi UI is a launch locale; Tamil, Telugu etc. not covered). Consent must be as easy to withdraw as to give (our consent screen supports this).
- Data Fiduciary duties: reasonable security safeguards, breach intimation to the Board and individuals, erasure when purpose is served or consent withdrawn, grievance officer contact. Significant Data Fiduciary duties (DPIA, audit, DPO in India) apply only if designated.
- Cross-border: permitted unless the Government restricts a country. Check the notified list at launch.
- Children: not applicable (18+), but verifiable parental consent rules exist if we ever lower the age.

## 6. Vietnam PDPD

- Sensitive data includes biometric data; consent must be explicit, specific, and recorded. A **personal data processing impact assessment dossier** must be prepared and filed with the Ministry of Public Security (A05) within 60 days of starting processing; a **cross-border transfer impact dossier** is required before transferring data of Vietnamese citizens abroad. **[COUNSEL]** confirm filing, data-protection department/officer duties and the new laws replacing Decree 13.
- Rights: knowledge, consent/withdrawal, access, correction, deletion, restriction, objection, complaint; deadlines of days (counsel to confirm). Our DSAR standard (30 days) may exceed them.

## 7. Cross-region implementation notes

| Need | Status | Owner |
|---|---|---|
| Country-aware consent copy and separate sensitive/transfer consents (CN, KR, VN) | Not built; `users.country_code` and consent `policy_version` support it | web/backend |
| Country gate or region routing | Not built | backend/ops |
| Excluding countries from training export | Designed (`E7`, initially CN); add KR, VN, EU pending counsel | ml/backend |
| DSAR per region, 30-day (or shorter) deadlines | Built (single deployment); deadline tracking table `dsar_requests` from the retention policy is replaced by `dsar_jobs` | security |
| Breach runbook (72 h GDPR, others shorter) | Not written | ops |
| Records of processing, DPA with Stripe/hosting, privacy policy and terms in six languages | Not written; legal review required | person/counsel |
| DPIA, China and Vietnam filings | Not started | counsel |

## Sources to verify (not exhaustive)

GDPR https://eur-lex.europa.eu/eli/reg/2016/679/oj · PIPL (2021) and CAC cross-border measures · PIPA (Korea) and Enforcement Decree · APPI (Japan, PPC guidelines) · DPDP Act 2023 and DPDP Rules · Decree 13/2023/ND-CP (Vietnam) · Illinois BIPA 740 ILCS 14. Links and current versions to be supplied by counsel.
