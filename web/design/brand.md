# Clearspeak brand guide (P5-UX-11)

The short rules every screen is built and reviewed against. The plan behind them is `docs/04-ui-ux-overhaul.md`; values live in `tokens.json`.

## Direction: "Calm coach"

- **Product:** a pronunciation coach for adult English learners whose first language is Asian.
- **Character:** calm, exact, encouraging.
- **World:** a quiet practice room: warm paper, teal ink, one orange "on air" light.
- **Moment:** the result: each sound gets its verdict, and changes since the last take are seen.
- **Signature:** one line-icon set (24 px grid, 2 px round strokes) used for every verdict.
- **Concept:** every screen feels like a coach sitting next to you, never like a test being marked.

## Rules

1. **One primary action per screen.** One `.btn.primary` at most; everything else is secondary or a link.
2. **Colour.** Warm page (`bg`), cool accent (`brand`). The record button is the only warm accent. No gradients, glows, glass or coloured card borders. Meaning is never colour alone: every verdict has an icon and a word.
3. **Type.** Be Vietnam Pro for Latin and Vietnamese, Noto and system faces for CJK, Thai and Devanagari. Two weights (400, 600); hierarchy comes from size. No all-caps labels, no italic accent words.
4. **Icons.** Only `components/Icon.tsx`. No emoji, no text glyphs as icons (a unit test enforces this).
5. **Shape.** Buttons are full pills, at least 44 px tall, and press to 0.97 on pointer-down. Inner radius = outer radius − padding (`radius-inset-*`). Cards have a shadow, not a border.
6. **Motion.** Durations come from the motion tokens only (a unit test enforces this). The more often something is seen, the less it moves; only rare moments celebrate. Reduced motion turns movement off.
7. **Loading.** Nothing for waits under 300 ms; a page skeleton, never a spinner, for whole pages; a sentence saying what is happening for anything over a second.
8. **Language.** Tag every span in another language with `lang`. Target sentences are `lang="en"`. US spelling ("practice"; CI enforces it).
9. **Copy.** Plain, specific, kind. Lead with what went well. "Continue", not "Register".

## Review loop

Every UI PR attaches before and after screenshots (CI uploads them as the `screens` artifact) and ticks the three reviews in the PR template: design critique against this guide, accessibility review, and copy review.
