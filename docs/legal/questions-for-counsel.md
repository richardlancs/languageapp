# Questions for counsel

> Draft for legal review, not yet in force.

Clearspeak is an English pronunciation coach for adults (18+). It records learners' voices. Learners' first languages are Mandarin, Cantonese, Japanese, Korean, Vietnamese and Hindi, so users may be in China, Hong Kong, Japan, South Korea, Vietnam, India, and among diaspora in the UK, EU, US and elsewhere. We do not know yet where the company and servers will be.

We have not decided that any law applies. These are questions. The facts are in `data-inventory.md`.

## A. Which laws apply, and what do they require of us?

For each, does it apply, and if so what changes in the policy, the consent screen or the product?

1. GDPR (EU) and UK GDPR: do we target users there? Do we need an EU/UK representative? Lawful basis for audio processing, for keeping transcripts, for analytics.
2. CCPA / CPRA (California) and other US state laws, including biometric laws (Illinois BIPA, Texas, Washington). Is a voice recording used for pronunciation scoring a "biometric identifier"? We do not identify people by voice, but the law may still reach the recordings.
3. China PIPL: sensitive personal information, separate consent, local storage or transfer rules, if we serve users in mainland China.
4. Japan APPI, South Korea PIPA, Vietnam Personal Data Protection Decree (PDPD) and law, India DPDP Act: applicability, consent form, cross-border rules, local representative, breach notification.
5. Hong Kong PDPO (Cantonese speakers).
6. Is voice data "special category" or "sensitive" anywhere on this list?

## B. Facts in the code that do not match the consent screen

7. **Model training.** The "Help improve the scoring" consent is recorded, but no code uses it. Recordings are deleted after scoring unless "Keep my recordings" is on. What should the policy say? Is the consent text acceptable if no training happens? If training is planned, what extra rules apply (purpose, separate consent, withdrawal effect on already-trained models)?
8. **Analytics withdrawal.** Turning analytics off stops new copies but old rows stay until account deletion. Is that acceptable?
9. **Transcripts and conversation text** are kept until account deletion. They are personal data about what the learner said. Do they need a retention limit?
10. **No timed expiry** for scores, history and some technical rows (sessions, idempotency keys, outbox). What limits do we set?
11. **Offline recordings** stay in the browser's IndexedDB after sign-out. Is a policy statement enough, or must sign-out clear them?

## C. Consent and choices

12. Are our six consents the right design? Should "audio processing" be a separate consent or part of the contract? Is bundling terms and privacy policy consents acceptable?
13. Do we need a re-consent flow when the policy changes? **The code stores the policy version string with each consent. If we change that string (currently 2026-11-01), do all users have to consent again? Please say when a new version must be shown and accepted.**
14. Do we need a cookie banner? We set only a session cookie and a CSRF cookie, both strictly necessary, and no third-party scripts.
15. How should we handle withdrawal of "audio processing" for a person who can no longer use the product?

## D. Age

16. Is a tick box enough to confirm 18+? What if a minor signs up? Which regions need stronger age assurance?

## E. Rights and requests

17. Do the export (24-hour download link, JSON) and deletion (7-day grace, then erasure) meet the rights we must offer? What response times must we state?
18. We keep, after deletion: a pseudonymised consent record (no end date), a deletion job record with a salted hash of the user id, Stripe webhook ledger rows, and event messages up to 30 days. Is each lawful, and for how long may we keep them?
19. The email address cannot be changed in the app. Is that a problem for the right to correct data?
20. Objection, restriction, automated decision-making: scores and AI tips are automated. Do any of these rights apply, and how do we offer them?

## F. Processors and transfers

21. Which providers will we use (hosting, object storage, database, payments, email, push)? What contracts (data processing agreements) are needed with each?
22. Cross-border transfers: where will data be stored, and what transfer tool is needed for each region?
23. The AI coach and conversation partner run locally by default. The software can be switched to a paid outside provider (Anthropic Claude). If that is ever done, what must change in the policy, the consent, and any contract with the provider?
24. Stripe is wired for test mode only today. When live, are we a controller, and what must we say about Stripe's own use of data?

## G. Business and contract terms

25. Governing law, courts or arbitration, and consumer-protection rules in each region.
26. Limitation of liability and warranty disclaimers that stand up for consumers.
27. Refunds, cooling-off and auto-renewal rules (EU, UK, Japan, Korea, California and others).
28. Is the "practice aid, not a certification or clinical tool" wording enough? Any rules about claims of accuracy, or about AI-generated feedback?
29. Ownership of recordings, licence to us, and feedback licence.
30. Do we need a breach-notification plan and a named data protection officer (or equivalent) anywhere?
31. Language: the documents are in English only for now. The app is in seven languages. Are English-only legal documents acceptable to users whose first language is not English, in each region? Do we need official translations?
