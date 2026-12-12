# Clearspeak brand guide (P5-UX-11)

> **Superseded in part by the 2026 redesign** (`docs/redesign/05-design-system.md`): colour (graphite action + Signal blue instead of Ultramarine), shape (8 px control radius instead of pills; hairlines instead of card shadows), type (JetBrains Mono added for captions, keys and counts; small mono caps captions allowed), and the landing's dark stage. Rules 1 (one primary), 4 (icons), contrast, verdict meaning and the lime record light still apply.

The short rules every screen is built and reviewed against. The plan behind them is `docs/04-ui-ux-overhaul.md`; values live in `tokens.json`.

## Direction: "Clear signal"

- **Product:** a pronunciation coach for adult English learners whose first language is Asian.
- **Character:** calm, exact, encouraging.
- **World:** a bright, cool practice room: cool white paper, deep Ultramarine ink for what you can press, Jade for what is getting better, and one Electric-lime "on air" light: the record button.
- **Moment:** the result: each sound gets its verdict, and changes since the last take are seen.
- **Signature:** one line-icon set (24 px grid, 2 px round strokes) used for every verdict.
- **Concept:** every screen feels like a coach sitting next to you, never like a test being marked.

## Rules

1. **One primary action per screen.** One `.btn.primary` at most; everything else is secondary or a link.
2. **Colour.** Cool page (`bg` #F6F7FB, white `surface`, ink `text` #12142B). Ultramarine `primary` (#2F3BD6) for buttons, links and focus, with white text. Jade `secondary` (#047C54) for progress, improved sounds and success. Electric-lime `accent` (#C8F169) is the record button's fill and the only bright accent: always with ink (`on-accent`) on it and an ink ring around it, never as text and never as the only edge on a light background (it is about 1.2:1 against the page). No orange, teal or cream anywhere; the "close" verdict is a cool ochre, not orange. No gradients, glows, glass or coloured card borders. Meaning is never colour alone: every verdict has an icon and a word. Every text pair passes 4.5:1, every control edge and focus ring 3:1, in the light and the dark theme (`node web/design/tools/check-contrast.mjs`). Dark is a second set of values for the same tokens (see the README), never a second set of components: use semantic tokens, no hex values and no palette steps in CSS.
3. **Type.** Be Vietnam Pro for Latin and Vietnamese, Noto and system faces for CJK, Thai and Devanagari. Two weights (400, 600); hierarchy comes from size. No all-caps labels, no italic accent words.
4. **Icons.** Only `components/Icon.tsx`. No emoji, no text glyphs as icons (a unit test enforces this).
5. **Shape.** Buttons are full pills, at least 44 px tall, and press to 0.97 on pointer-down. Inner radius = outer radius − padding (`radius-inset-*`). Cards have a shadow, not a border.
6. **Motion.** Durations come from the motion tokens only (a unit test enforces this). The more often something is seen, the less it moves; only rare moments celebrate. Reduced motion turns movement off.
7. **Loading.** Nothing for waits under 300 ms; a page skeleton, never a spinner, for whole pages; a sentence saying what is happening for anything over a second.
8. **Language.** Tag every span in another language with `lang`. Target sentences are `lang="en"`. US spelling ("practice"; CI enforces it).
9. **Copy.** Plain, specific, kind. Lead with what went well. "Continue", not "Register".

## Review loop

Every UI PR attaches before and after screenshots (CI uploads them as the `screens` artifact) and ticks the three reviews in the PR template: design critique against this guide, accessibility review, and copy review.
