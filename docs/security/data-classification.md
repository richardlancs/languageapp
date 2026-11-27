# Data classification

**Component:** P0-SEC-1 · **Status:** draft, not approved. Needs approval from Richard and review by qualified privacy counsel before public beta.
**Related:** [consent-model.md](consent-model.md) · [retention-policy.md](retention-policy.md) · [training-data-filter.md](training-data-filter.md) · `sections/security-privacy.md`

> This document is an engineering policy draft. It is not legal advice. Items marked **[LEGAL]** need counsel's review before they are relied on.

## 1. Why voice is treated as our most sensitive data

A recording of a learner's voice is personal data in every launch market. The open question is whether it is also *biometric* data, and the answer depends on the law:

| Law | Rule (paraphrased, see sources) | What it means for us |
|---|---|---|
| EU GDPR Art. 4(14), Art. 9 | "Biometric data" is data from specific technical processing of physical, physiological or behavioural characteristics that **allow or confirm unique identification**. It is special-category data when processed to uniquely identify a person. | A recording used only for pronunciation scoring is personal data. It is probably not Art. 9 biometric data, **as long as we never build speaker templates or identify people by voice**. **[LEGAL]** confirm. |
| UK GDPR (ICO guidance) | The ICO says an audio recording is not biometric data just because a person can be recognised in it. It becomes biometric data once features are extracted into a template for voice recognition. | Same conclusion as the GDPR row. This is why the no-voiceprint rule is a hard engineering constraint (section 5). |
| California CCPA/CPRA, Civ. Code §1798.140(c), (ae) | "Biometric information" explicitly includes **voice recordings from which an identifier template such as a voiceprint can be extracted**. "Sensitive personal information" includes biometric information processed to uniquely identify a consumer. | The raw audio is likely "biometric information" under the CCPA definition even though we never extract a template. **[LEGAL]** confirm whether we trigger the sensitive personal information "right to limit" (§1798.121). |
| Illinois BIPA, 740 ILCS 14/10, /15 | "Biometric identifier" includes a **voiceprint**. Before collection, a private entity must give written notice of purpose and retention term and obtain a written release. It must publish a retention schedule and destroy data once the purpose is met, or within 3 years of the person's last interaction, whichever is first. A private right of action applies (§20). P.A. 103-0769 (2024) added electronic signature to "written release" and limits repeated collections to a single violation. | Whether recordings with no voiceprint extraction fall under BIPA is a litigation question. **[LEGAL]** We adopt BIPA-grade controls anyway: written notice, an explicit release recorded in `consents`, a public retention schedule, and a 3-year hard cap. |
| China PIPL Art. 28, 29 | Sensitive personal information includes biometrics and **all personal information of minors under 14**. Processing sensitive personal information needs **separate consent**. | Each audio consent is a separate, unbundled consent record. |
| Korea PIPA Art. 23, Enforcement Decree Art. 18(3) | Sensitive information includes data from technical processing of physical, physiological or behavioural characteristics **for the purpose of uniquely identifying** a person. Processing it needs consent separate from other consents. | Same reasoning as GDPR: we do not identify people, but consents stay unbundled. |
| Japan APPI + Cabinet Order Art. 1(i)(d) | Features of vocal-cord vibration, the glottis and the vocal tract, converted for computer use to meet the PPC's standards, can be an "individual identification code". That makes the data personal information on its own. | Normalised audio and any acoustic features stay classified as personal data, never as anonymous data. |
| Vietnam Law No. 91/2025/QH15 on Personal Data Protection (in force 1 Jan 2026) | Biometric data is listed as sensitive personal data. | **[LEGAL]** confirm the consent and notice formalities under Decree 356/2025/ND-CP before we serve Vietnam. |
| India DPDP Act 2023 + DPDP Rules 2025 | Consent-based processing, with verifiable parental consent for anyone under 18. Erasure and withdrawal rights. The Rules were notified 14 Nov 2025 and phase in over 18 months. | Fits our adults-only launch. See [consent-model.md](consent-model.md). |

**Policy decision:** in every region, raw and normalised audio are classed **R4 Restricted (biometric-capable)**. This applies even where the law would likely allow a lower class, so that one set of controls covers every market.

## 2. Classification levels

| Level | Name | Meaning | Default handling |
|---|---|---|---|
| R4 | Restricted, biometric-capable | Voice audio and anything an identity could be re-derived from acoustically | Separate bucket and KMS key; no default human access; access logged; shortest retention; never sent to third parties (including LLMs) |
| R3 | Confidential personal | Identifies a person directly or is linked to an account | Encrypted at rest, least-privilege service access, staff access only via audited admin tooling |
| R2 | Internal pseudonymous | Linked to a pseudonymous ID rather than to contact details; still personal data in law | Consent-gated (analytics), access to the analytics role only, time-limited retention |
| R1 | Public / non-personal | Content we publish, or aggregates that cannot be linked to a person | Normal engineering controls |

## 3. Data inventory

| Data class | Examples (table / location) | Level | Storage location | Encryption | Who can access | Consent dependency |
|---|---|---|---|---|---|---|
| **Account data** | `users` (email, password hash, OAuth subject, created_at, deleted_at, age_confirmed_at, country_code), `user_profiles` (L1, target accent, goals, level), `sessions` | R3 | Postgres (primary region); session tokens in Redis | TLS 1.2+ in transit; provider-managed encryption at rest for disk and backups; passwords hashed with Argon2id (never encrypted reversibly) | core service (RW); api-gateway (session lookup); on-call staff through audited admin tooling only | terms_of_service, privacy_policy |
| **L1 / first language** | `user_profiles.l1` | R3 (flagged) | Postgres | as above | core, engine, scoring (as a request parameter) | terms_of_service. **[LEGAL]** first language can act as a proxy for national or ethnic origin (special category under GDPR Art. 9; "racial or ethnic origin" in CCPA sensitive PI). Collect it as "first language" only, never "nationality" or "ethnicity", and never infer ethnicity from it. |
| **Consent records** | `consents` | R3 | Postgres | as above | core (insert / revoke only); export job (read); compliance reporting (read) | n/a (they are the evidence of consent) |
| **Raw audio (original upload)** | WebM/Opus or WAV as uploaded, `audio/{user_id}/{attempt_id}/original.*` | **R4** | Object storage, production audio bucket, primary region | TLS in transit; SSE with a customer-managed KMS key dedicated to the audio bucket; object keys are random UUIDs; no public access; read and write only via short-lived presigned URLs (≤ 5 min) | ingest (write), scoring (read), the learner themselves (playback via presigned URL); **staff: break-glass only, logged** | audio_processing (required to create an attempt); audio_storage extends retention |
| **Normalised audio** | 16 kHz mono, `audio/{user_id}/{attempt_id}/normalised.wav` | **R4** | Same bucket as raw | Same as raw | Same as raw | Same as raw |
| **Derived scores** | `attempts` metadata, `attempt_results` (ScoringResult JSON), `phone_results`, mastery state | R3 | Postgres | as account data | core, engine; learner via API | terms_of_service. These hold no audio and no acoustic embeddings. Only phone labels, timings and scores. |
| **Learner content to LLM** (Phase 2) | scores, target words, L1, level | R3 in transit | Not stored by us beyond request logs; the LLM vendor's retention is governed by its contract | TLS | llm crate only | terms_of_service. **No raw audio, names or emails** (section-brief rule). **[LEGAL]** a DPA with the vendor and a transfer assessment are needed. |
| **Analytics events** | product events (screen viewed, drill completed) keyed by a pseudonymous analytics ID, ClickHouse in Phase 2+ | R2 | Analytics store | TLS; at-rest encryption from the provider | analytics role (read); event sink (write) | **analytics (opt-in)**. With no consent, only strictly necessary operational metrics are emitted, with no user ID. |
| **Operational logs and traces** | request logs, traces, error reports | R2 | Observability stack | TLS; at rest from the provider | engineers on rotation | None. Logs must not contain audio, email, password, tokens or the free-text body of learner requests. User IDs only. |
| **Model-training exports** | copies of eligible normalised audio plus labels, in a training corpus bucket, referenced by an export manifest | **R4** | Separate object storage bucket (`training-corpus`) with its own KMS key; never the git repo; never laptops except on approved encrypted research machines **[decision needed]** | SSE-KMS (separate key from production audio) | ml training jobs (read); export job (write); named ML researchers (read, logged) | **model_training (opt-in, off by default)** plus audio_processing; see [training-data-filter.md](training-data-filter.md) |
| **Aggregated metrics / benchmark results** | F1 by L1, latency histograms with no user IDs | R1 | Anywhere | n/a | anyone internal | none |
| **Reference audio (TTS / voice actors)** | `item_audio` | R1 for TTS; R3 for **voice-actor recordings** (the actor's personal data, governed by their contract) | Object storage, public CDN for playback | standard | public read | n/a for learners. **[LEGAL]** voice-actor contracts must grant publishing and model use. |
| **Billing** (Phase 3) | Stripe customer ID, plan, invoices | R3 | Postgres (IDs only); card data stays with Stripe | as account | billing module | terms_of_service |
| **Staff audio-access audit log** | who accessed which attempt's audio, when, why | R3 | Append-only store separate from the application DB **[decision: OPS]** | at rest | security lead (read); nobody can delete | n/a |

## 4. Encryption and key management (baseline)

- **In transit:** TLS 1.2+ (prefer 1.3) on every external and internal hop, including api to scoring gRPC (mTLS inside the cluster when it splits). HSTS on the web origin.
- **At rest:** provider-managed encryption for Postgres, Redis persistence and backups. The **production audio** and **training corpus** buckets each get their own customer-managed KMS key, so access to one does not give access to the other, and destroying the training key is a last-resort way to remove the whole corpus.
- **Object keys:** `audio/{user_id}/{attempt_id}/…` uses random UUIDs only. No email, name or L1 in paths or object metadata.
- **Secrets:** in a secret manager (P0-OPS-1). Never in git, `.env` files or images.

## 5. Hard rules (apply in all phases)

1. **No speaker identification.** We never compute, store or train speaker embeddings, x-vectors, d-vectors, voiceprints or any template meant to recognise who is speaking, and we never use voice for authentication. A model or library that emits speaker embeddings as a side output must have that output discarded in memory and never persisted. Changing this rule needs a new DPIA and legal sign-off.
2. **Audio never leaves our R4 stores** except to the learner who recorded it (playback or DSAR export). No LLM, no third-party ASR API and no analytics tool receives audio unless this policy is amended. **[LEGAL]** any future processor would need a DPA and a transfer assessment.
3. **No user audio in git.** `ml/` code reads training data only through export manifests from the `training-corpus` bucket. CI should block audio files (`*.wav`, `*.webm`, `*.opus`, `*.flac`, `*.mp3`) outside approved fixture paths that contain only licensed or synthetic audio (request to P0-OPS-1).
4. **Human access to learner audio is break-glass.** It is allowed only for a support case the learner opened or for a legal requirement, logged in the staff audio-access audit log with a reason. The target is near zero accesses per month, reported monthly.
5. **Benchmark and annotation audio** (P0-QA-1) comes from licensed corpora or from participants who signed a research consent, never from production learners unless they hold an active `model_training` consent and are routed through the training-data filter.

## 6. Open items

- **[LEGAL]** Is our raw audio a "biometric identifier" or "biometric information" under BIPA, and "biometric information" or "sensitive personal information" under CCPA, given that we never extract a voiceprint? This decides whether the controls above are required by law or only best practice.
- **[LEGAL]** Can L1 be treated as ordinary personal data, or does it need special-category handling in the EU and UK?
- **[DECISION]** Primary hosting region, and whether learners in mainland China are served at launch (PIPL Art. 38 to 39 cross-border rules; see [consent-model.md](consent-model.md) §7).
- **[DECISION: OPS]** Where the append-only staff audit log lives.
- A DPIA (GDPR Art. 35) is likely required for voice processing at scale. Schedule it before public beta (P3-SEC-1).

## Sources

- GDPR Art. 4(14), Art. 9: https://eur-lex.europa.eu/eli/reg/2016/679/oj (consolidated text also at https://gdpr-info.eu/art-4-gdpr/)
- ICO, Biometric data guidance, key data protection concepts: https://ico.org.uk/for-organisations/uk-gdpr-guidance-and-resources/lawful-basis/biometric-data-guidance-biometric-recognition/key-data-protection-concepts/
- EDPB Guidelines 02/2021 on virtual voice assistants (voice model / voiceprint discussion): https://www.edpb.europa.eu/system/files/2021-07/edpb_guidelines_202102_on_vva_v2.0_adopted_en.pdf
- CCPA as amended, Civ. Code §1798.140(c), (ae) (CPPA consolidated text, AB 3286 update): https://cppa.ca.gov/regulations/pdf/cppa_act.pdf
- Illinois BIPA, 740 ILCS 14: https://www.ilga.gov/legislation/ilcs/ilcs3.asp?ActID=3004&ChapterID=57 ; Public Act 103-0769: https://ilga.gov/ftp/Public%20Acts/103/103-0769.htm
- PIPL (official English translation hosted by the Supreme People's Procuratorate / China Daily): https://subsites.chinadaily.com.cn/spp/2021-12/29/c_948419_2.htm
- Korea PIPA (KLRI official English): https://elaw.klri.re.kr/eng_service/lawViewContent.do?hseq=75275 ; Enforcement Decree Art. 18: https://elaw.klri.re.kr/eng_service/lawViewTitle.do?hseq=60635
- Japan, Cabinet Order to Enforce the APPI, Art. 1 (Japanese Law Translation): https://www.japaneselawtranslation.go.jp/en/laws/view/5224
- Vietnam Law No. 91/2025/QH15 (summary; official Vietnamese text to be obtained by counsel): https://fpf.org/wp-content/uploads/2026/01/January-2026-FPF-Issue-Brief-Making-Sense-of-Vietnams-Latest-Data-Protection-and-Governance-Regime-1.pdf
- India DPDP Rules 2025, PIB release, 14 Nov 2025: https://www.pib.gov.in/PressReleasePage.aspx?PRID=2190014
