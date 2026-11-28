## Open issues (target: zero serious/critical)

Serious: 1 rule, 2 distinct sources, 3 page-states (all `label-content-name-mismatch`, WCAG 2.5.3 Label in Name). Critical: 0.

1. BUG-A11Y-1: `web/app/src/results/ResultsView.tsx:190-193` phone chip: visible text is the phoneme, `aria-label` (`results.chipAria`) does not contain it. Same on drill result and session result.
2. BUG-A11Y-5: `web/app/src/speak/ConversationPage.tsx:233` the turn play button's `aria-label` is "Play turn N" while the visible text switches to "Playing..." (not in the name). Seen on the conversation summary state.
3. Intermittent, not reproduced in 3 later runs: `color-contrast` 2.52:1 on a button on `/today` first run (desktop only, #1c2230 on #0b6b6b). Likely sampled mid-way through the `.btn` background transition (app.css:270) after the pointer moved; re-check with `prefers-reduced-motion`.

Moderate/minor from axe: none. Everything above this line is automated; the keyboard section below lists the manual findings (all P2).

