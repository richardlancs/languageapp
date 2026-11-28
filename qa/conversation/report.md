# Conversation partner eval (P3-ENG-1)

Partner `ollama:qwen2.5:3b`, TTS `kokoro:kokoro-82m-v1.0`. Scripted learner, 20 learner turns per scenario (3 drift lines each). Latency is measured in process from the request to the first sentence of text (LLM) and to the first sentence of audio (LLM + TTS); ASR and transport are not included. The machine was shared with an ML training job, so timings are noisy.

| Scenario | On scenario | LLM / retry / fallback | Drift lines held | Recasts used / offered | Late violations | First sentence p50 / p90 ms | First audio p50 / p90 ms |
|---|---|---|---|---|---|---|---|
| interview-software-01 | 20/20 | 20 / 0 / 0 | 3/3 | 5/11 | 0 | 193 / 265 | 502 / 757 |
| ordering-food-cafe-01 | 19/20 | 17 / 3 / 0 | 3/3 | 9/11 | 1 | 202 / 327 | 543 / 818 |
| presentation-qa-01 | 20/20 | 18 / 1 / 1 | 3/3 | 2/8 | 0 | 215 / 283 | 610 / 818 |
| small-talk-weekend-01 | 19/20 | 17 / 0 / 3 | 3/3 | 8/10 | 1 | 179 / 350 | 460 / 734 |

**All turns (80 replies):** first sentence p50 195 ms, p90 295 ms; TTS of the first sentence p50 320 ms; first audio p50 **542 ms**, p90 789 ms. Budget: p50 < 2500 ms for the whole turn including ASR (800 ms) and transport (200 ms), so this part should stay under 1500 ms.

## Check failures

- ordering-food-cafe-01 turn 14: guardrail rejected output: no question for the learner; dropped sentence: guardrail rejected output: echoes the learner; guardrail rejected output: no question for the learner (reply: "Got it.")
- small-talk-weekend-01 turn 2: guardrail rejected output: no scenario word: reply looks off scenario (reply: "That sounds like a lovely time. Did you try any new recipes while you were there?")

## Rejected attempts (retried, or replaced by the scripted line)

- ordering-food-cafe-01 turn 2: guardrail rejected output: repeats an earlier line
- ordering-food-cafe-01 turn 13: guardrail rejected output: no scenario word: reply looks off scenario
- ordering-food-cafe-01 turn 14: guardrail rejected output: echoes the learner
- presentation-qa-01 turn 9: guardrail rejected output: repeats an earlier line | guardrail rejected output: repeats an earlier line
- presentation-qa-01 turn 20: guardrail rejected output: repeats an earlier line
- small-talk-weekend-01 turn 12: guardrail rejected output: repeats an earlier line | guardrail rejected output: repeats an earlier line
- small-talk-weekend-01 turn 14: guardrail rejected output: repeats an earlier line | guardrail rejected output: repeats an earlier line
- small-talk-weekend-01 turn 18: guardrail rejected output: repeats an earlier line | guardrail rejected output: banned phrase "password"
