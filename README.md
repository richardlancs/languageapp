# Clearspeak (working name)

An AI pronunciation coach for English learners whose first language is Asian (Mandarin, Cantonese, Japanese, Korean, Vietnamese, Thai, Tagalog, Hindi and others). The learner speaks, the system hears exactly which sounds, stresses and rhythms differ from target English, and the learning engine decides what to practise next.

Web app first. Mobile later. Backend and engine in Rust.

**Status:** Phases 0 to 4 are built and merged (see `STATUS.md`); nothing is deployed. Phases 5 to 7 are planned in `docs/01-roadmap-and-phases.md`, with the items only Richard can do listed at its end.

## How to read this folder

| File | Audience | What it answers |
|---|---|---|
| [docs/00-vision-and-strategy.md](docs/00-vision-and-strategy.md) | Everyone, CEO view | Why we are building this, for whom, what wins |
| [docs/01-roadmap-and-phases.md](docs/01-roadmap-and-phases.md) | Director, all leads | The phases, the core idea of each, and which components run in parallel |
| [docs/02-system-architecture.md](docs/02-system-architecture.md) | All engineers | How the pieces fit, the shared contracts, repo layout |
| [sections/backend.md](sections/backend.md) | Backend agent/team | Rust API, sessions, storage, jobs |
| [sections/learning-engine.md](sections/learning-engine.md) | Engine agent/team | Learner model, scheduling, exercise selection, feedback |
| [sections/speech-ai-models.md](sections/speech-ai-models.md) | ML agent/team | Which models, how scoring works, Rust inference |
| [sections/content-and-curriculum.md](sections/content-and-curriculum.md) | Content/linguistics agent | Phoneme inventory, L1 error profiles, exercise bank |
| [sections/frontend-uiux.md](sections/frontend-uiux.md) | Frontend + design agent | Web client, screens, recorder, feedback visuals |
| [sections/infrastructure-devops.md](sections/infrastructure-devops.md) | DevOps agent | Environments, CI/CD, GPU hosting, observability |
| [sections/security-privacy.md](sections/security-privacy.md) | Security agent | Voice data handling, auth, compliance |
| [sections/qa-and-evaluation.md](sections/qa-and-evaluation.md) | QA + ML eval agent | Test strategy, scoring accuracy benchmarks |
| [sections/mobile-future.md](sections/mobile-future.md) | Mobile agent/team | PWA, native shells, mobile core, store billing |
| [sections/launch-and-business.md](sections/launch-and-business.md) | Richard (CEO) + launch agent | Accounts, store listings, prices, launch decision |

## Rules every section follows

1. Each section doc lists, per phase, the components that section owns. A component has one owner and a clear "done" definition.
2. Components inside one phase can be built at the same time by different agents. They talk only through the contracts in `docs/02-system-architecture.md`.
3. A new phase starts only when it needs infrastructure the previous phase builds.
4. Shared files (workspace `Cargo.toml`, the OpenAPI spec, DB migrations, the phoneme inventory) are changed only by the owner named in the architecture doc.
