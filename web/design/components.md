# Component inventory (P0-UX-1)

Every verdict uses a colour **and** an icon **and** a text label, so colour is never the only signal (WCAG 1.4.1).

| Component | States | Notes |
|---|---|---|
| **Record button** | idle · requesting-permission · recording (with live level ring and timer) · auto-stopping (silence detected) · uploading · disabled (no mic) · error | 88 px circle, lime `--color-accent` fill with ink `--color-on-accent` icon and label and a 2 px ink (`--color-text`) ring; ink fill, white stop icon and "Stop" while recording (in the dark theme `--color-text` and `--color-surface` swap, so the ring and the recording fill are light and the icon dark). Space or Enter toggles it. `aria-pressed` while recording. Max 30 s in Phase 1. Stops automatically after 1.2 s of silence |
| **Level meter** | silent · good · too loud (clipping) | A ring around the record button, plus a bar on the mic check screen. The "too quiet" and "too loud" hints are text |
| **Phone chip** | good (✓) · close (≈) · miss (✗, shows "you said X") · missing (– "not heard") · unsure (no verdict, grey) | Shows the ARPAbet symbol with an IPA tooltip. Tapping plays that slice of yours next to the reference |
| **Word card** | collapsed (score ring + word) · expanded (row of phone chips) · has-stress (Phase 2) | Words in the results sentence are tappable buttons |
| **Correction card** | top-error · second-error | "You said **S**, target **TH**". Contains an L1-aware tip, a mouth-diagram link, and play buttons for reference, yours and slow |
| **Audio compare player** | reference · yours · slow (0.75×) · playing · loading | Two waveforms stacked; the active phone segment is highlighted |
| **Prompt** | sentence · word · minimal pair (two targets) · with phonetic hint | Uses the prompt font size. The hint toggle shows ARPAbet or IPA |
| **L1 picker** | list with search · selected | Each L1's name is written in its own script, with the English name next to it |
| **Consent row** | required (locked on, links to policy) · optional off · optional on | Optional rows are off by default, and the plain-language text says what changes |
| **Mic check** | waiting · permission denied (with browser-specific fix steps) · silent · noisy · pass | |
| **Toast / inline error** | info · retry (scoring timeout) · audio_too_short · audio_silent · audio_clipped · audio_too_long | Errors map one-to-one to the API error codes |
| **Progress bar** (Phase 2) | session progress | |
| **"Why this exercise" chip** (Phase 2) | | Engine-supplied reason text |
| **Skill row** (Phase 2) | mastery bar · trend arrow · uncertain | |
