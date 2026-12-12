# Today dashboard: moderated learner study (plan item P2-12)

A ready-to-run guide for 5-8 remote moderated sessions of 40 minutes each. It checks whether the
new Today (PR 73) is understood and trusted by the learners ClearSpeak is built for. Nothing here has
been run yet. Plan and evidence:
[ClearSpeak dashboard update plan](https://claude.ai/artifact/Q9x7nCv32XMNPrrAEFLyDe).

## What we need to learn

| # | Question | Plan item | We are wrong if... |
|---|---|---|---|
| Q1 | Do learners know what to do first on Today, and do they start it? | P0-1 | More than 2 of 8 hesitate for over 10 s or pick something other than the session or a review |
| Q2 | Do focus-sound tiles make sense: what the status words mean, and what Practice does? | P0-2 | More than 2 of 8 cannot say what "getting there" or "still measuring" means |
| Q3 | Is "N sounds improving" believed? Do learners prefer it to a score? | P0-4 | Most ask for a single score, or say the count feels made up |
| Q4 | Does a weekly goal motivate more than a daily streak for this audience? | P0-3, P1-8 | Learners from streak-heavy study cultures reject the weekly goal (open question 7 in `docs/redesign/02-competitor-research.md`) |
| Q5 | Does the noisy-recording note read as help, not blame? | P1-7 | Learners read it as "you did something wrong" |
| Q6 | Do recent takes get used to go back to a result? | P2-10 | Nobody opens one when asked "how did your last practice go?" |

## Participants

- 8 adult learners, at least 3 L1 groups (for example 3 Mandarin or Cantonese, 3 Japanese or
  Korean, 2 Vietnamese or Hindi). Mixed levels, A2 to B2.
- At least 4 who have used a language or pronunciation app with streaks for a month or more.
- Screener: L1, level (self-rated), app history, device they practice on (phone or desktop),
  whether they practice in a quiet room.
- Exclude anyone who works on language-learning products.
- Incentive per local norms. Sessions in English with an interpreter available, or in the
  learner's language with a bilingual moderator.

## Setup

- A staging build of PR 73 on the device they normally use (phone for at least 5 of 8).
- Two seeded accounts: a returning learner (placement done, 3 focus sounds with mixed status,
  2 reviews due, a 4-day weekly goal at 2 of 4, 3 recent takes, 2 noisy takes of the last 5), and
  a new learner (just signed up). The mock in `web/app/mock` can produce both (log in for the
  returning learner, register for the new one).
- Recording: screen and audio, with written consent. Delete raw recordings after analysis
  (within 30 days). Notes use participant codes only.

## Session script (40 min)

1. **Warm-up, 5 min.** How do you practice pronunciation now? What tells you that you are getting
   better?
2. **First look, 5 min (returning account).** Show Today for 10 seconds, then hide it. "What do you
   remember? What would you do first?" Then show it again and ask them to think aloud.
3. **Tasks, 15 min.** Ask without naming UI labels:
   1. "Start the practice the app thinks you should do today." (Q1. Time to first tap, and what they tapped.)
   2. "Which sound do you most need to work on? Practice just that one." (Q2)
   3. "Is your pronunciation getting better? How do you know?" (Q3)
   4. "How is your week going?" Then: "Would you rather see days in a row or a weekly goal?" (Q4)
   5. Point to the noisy-recording note: "What is this telling you? How does it make you feel?" (Q5)
   6. "How did your last practice go?" (Q6)
4. **New learner, 5 min.** Switch to the new account. "What is this page asking you to do?"
   "How far along are you?" (first steps 1 of 5)
5. **Trust, 5 min.** Show one tile at "getting there" and the line "Measured across many
   recordings, not from one score." "Do you believe this? What would make you believe it more?"
6. **Wrap-up, 5 min.** One thing to keep, one thing to change. SUS-style single question: "How
   easy was this page to understand?" (1-7).

## What to record per participant

| Measure | How |
|---|---|
| Time to first tap on task 3.1, and the target | Video timestamp |
| Correct explanation of 2 status words (yes, partly, no) | Moderator notes |
| Preference: weekly goal / daily streak / both / neither, and why | Verbatim quote |
| Noisy note read as help / neutral / blame | Code from quote |
| Opened a recent take unprompted on task 3.6 | Yes / no |
| Ease rating | 1-7 |

## Analysis

- Affinity-map quotes by question Q1-Q6, split by L1 group and by streak-app history.
- Report counts ("5 of 8"), never percentages, with 2-3 quotes per finding.
- For each "we are wrong if" line, say held or failed, and name the change it implies.
- Combine with the consent-gated events from P1-5 (`today_primary_start`,
  `focus_tile_practice`, `goal_set`, `noisy_hint_seen`, `recent_take_open`) after 4 weeks of beta.
  The success measures and targets are in the plan doc.
