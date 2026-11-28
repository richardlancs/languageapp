# Exploratory charters (real-local stack, 60-90 min each)

Format: Explore <area> with <setup> to discover <risk>. Record notes in the thread; file bugs with the template at the end.
Mic: use the real microphone once per charter, fake device otherwise. Note noise, accent, device.

## Per L1 (native-speaker tester, one session each)

Common checks for every L1: onboarding in the L1 locale; drill 10 items from the L1's top contrasts; read the coach text aloud for tone; check that "not sure" words are never presented as mistakes; check script rendering (fonts, line breaks, no tofu), number/date formats, pricing currency.

| L1 | Locale | Focus contrasts / risks |
|---|---|---|
| zh (Mandarin) | zh-Hans, zh-Hant | /θ ð/ vs /s z/, /l r/, /n ŋ/, final consonant deletion and epenthesis, tone leakage into stress; Simplified vs Traditional terms (e.g. 麦克风/麥克風), line-break rules, no spaces between words |
| yue (Cantonese) | zh-Hant (no yue locale yet: confirm fallback and that Cantonese-specific tips exist or are absent without error) | /θ/ -> /f/, /n l/ merger, final stops, vowel length; Traditional characters with Hong Kong wording |
| ja | ja | /l r/, /θ s/, /v b/, vowel epenthesis, mora timing vs stress; katakana-English hints; polite register of coach text; ruby/line wrap at 360 px |
| ko | ko | /f p/, /z dʒ/, /r l/, final consonants, tense/lax; honorific level in coach text; Hangul wrapping |
| vi | vi | final consonants, /θ ð/, consonant clusters, tone leakage; diacritics rendering and sorting; long strings overflowing buttons |
| hi | hi | /v w/, /θ t̪/, retroflex substitution, stress-timing; Devanagari rendering, conjuncts, line height clipping, digits |

## Per feature

| Charter | Setup | Risks to probe |
|---|---|---|
| Read speech (drill) | Real scoring, 20 items incl. long and hard ones | Latency stop-to-result, clipping/silence/noise takes, very short take, 30 s limit, double tap Record, tab hidden during recording, mic permission denied or revoked, no mic device, replay of own take, retry |
| Sessions | Fresh learner, then returning learner | Resume after reload and logout, skip, end early, 10-minute clock, empty review queue, offline mid-session, two tabs on one session |
| Placement | Fresh learner | Abandon and resume, 4 vs up to 20 answers, answer after completion (409), top-3 sounds sanity vs what the tester actually struggles with |
| Free speech | Whisper + intelligibility model; both prompt types | 60 s limit, silence, non-English speech, whisper-quiet speech, long pauses, live partial transcript flicker, "not sure" words never shown as errors, privacy wording, answer again |
| Conversation | Ollama qwen2.5:3b + Kokoro | Partner stays on scenario for 20 turns, recasts are correct and kind, TTS audio plays and stops, interrupt while partner speaks, end early, refresh mid-conversation, LLM down (fallback), unsafe/off-topic user speech |
| Reports | Learner with 2+ weeks of synthetic history | Empty state, first week, week boundaries and time zones, narrative grounded in real numbers (no invented stats), locale of narrative vs UI, goals set/edit |
| Billing | stripe-mock / Stripe test mode | Free -> Plus checkout and return, cancel, failed card, webhook retry/duplicate/out-of-order, plan limits (attempts, speech, turns) enforced and messaged, region pricing display, downgrade, receipt/portal links |
| DSAR | Learner with attempts, audio, conversations | Export completeness (audio, scores, reports), link expiry and auth, delete schedule, cancel deletion, deletion actually removes blobs and rows, consent withdrawal stops training use, age gate |
| i18n | All 7 locales | Missing keys and fallbacks, ICU plurals, placeholders, text expansion (de-facto vi/hi), `lang` attribute, locale persistence, RTL not required, currency/date formats, machine-translation errors flagged for review |
| Auth & account | Fresh + existing | Weak password, duplicate email, login rate limit, session expiry, CSRF failure UX, logout everywhere, cookie flags |
| Accessibility (people) | VoiceOver + Safari, NVDA + Firefox | Announcements for results/coach streaming, recording state, meters, charts have text alternatives, 200% zoom, forced colors |

## Bug template
Title; severity (P0-P3); build/commit; environment (browser/OS/device, stack mode); steps; expected; actual; evidence (console, network, screenshot); L1/locale if relevant.
