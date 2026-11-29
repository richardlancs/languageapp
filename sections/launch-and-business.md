# Section brief: Launch and business

**Owner:** Richard (CEO), with a launch agent preparing drafts
**Read first:** `docs/00-vision-and-strategy.md`, "What only Richard can do" in `docs/01-roadmap-and-phases.md`

## Mission

Everything between "the release candidate works" and "a stranger in Seoul pays for it" that is not code: accounts, contracts, store presence, prices, and the launch call. Agents draft; Richard decides, signs and submits.

## Rules

- Claude never holds live keys, passwords, payment or bank details. Richard enters them in the secret manager, CI and store consoles in person.
- Nothing is submitted, published or sent outside the project without Richard's go-ahead in the thread.
- Every cost is approved before it is spent.

---

## Phase 5

### P5-BIZ-1 Store listings and launch materials
Agent drafts: App Store and Play listings (name, subtitle, description, keywords, what's new) in English and the six UI locales; screenshot set per device size from the real app; age rating questionnaire answers; support and privacy URLs; the regional price table for Stripe and both stores (from `infra/cost-model.csv` and the vision's regional pricing). Native reviewers from P5-CON-1 check the translated listings. Privacy labels come from P5-SEC-2.
**Done:** both listings submitted and approved by the stores.
**Needs Richard:** approve copy and prices; submit.

### Accounts and credentials checklist (Richard)
Not a component: the list behind P5-MOB, P5-BE and P5-OPS. Apple Developer Program, Google Play Console, Firebase, Stripe live activation, Google OAuth client and consent-screen verification, cloud account and domain, keys into the secret manager and CI. Lead times are in the roadmap.

### Launch decision (D-5.5)
At the Phase 5 exit gate the launch agent prepares one page: beta retention and improvement, open bugs, pen-test status, counsel's sign-off, cost per learner, and a recommendation. Richard decides.

## Phase 6

### P6-BE-1 Pricing experiments (with backend)
Richard approves the prices and the experiment design before anything runs. See `sections/backend.md`.
