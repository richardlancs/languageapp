# Coach QA (P2-ENG-5)

Two checks gate the LLM coach (`crates/llm`):

1. **No hallucinated errors.** The coach may mention only the words of the utterance and the
   sounds of the findings the rule composer chose. A 500-sample audit checks this.
2. **Learners prefer it.** Human raters prefer coach text to the rule templates at least 70% of
   the time. This is a person's job; this folder holds the sheets.

## Audit harness

```sh
ollama serve &            # local model, free (qwen2.5:3b)
cargo run -p clearspeak-llm --release --example coach_audit -- \
  --provider ollama --n 500 --seed 7 --out qa/coach/out --rater qa/coach/rater
```

`--provider fake` (deterministic) and `off` (templates only) need no model. Claude is never used here.

How it works: for each sample it picks a bank item (`content/bank/*.jsonl`) tagged for one of the
six L1s, builds a `ScoringResult` from the item's US transcription, injects one to three errors that
the L1 profile (`content/l1_profiles/`) lists (substitutions, mergers, deletions, distortions,
insertions; about 8% of samples stay clean), runs the real `FeedbackComposer`, builds the
`CoachRequest` with synthetic history, and calls the coach with its cache off. Half the samples use
English UI, half the L1's language. An audit checker, written separately from the guardrail, then
looks for ungrounded mentions in both the raw model output and the delivered text: declared words and
sounds, quoted words, `/IPA/` and `[IPA]` spans, bare ARPAbet symbols, example words leaking from the
template tips, and stray English words in a non-Latin UI.

Outputs (`qa/coach/out/`):

- `audit_summary.json`: hallucination rate of raw model output, how many the guardrail rejected,
  hallucinations in delivered LLM text (must be 0), fallback rate and reasons, latency per call
  (p50/p90/p95/p99), per-UI-language breakdown, and an upper bound on the cache hit rate.
- `audit_samples.jsonl`: every sample (request, raw output, delivered text, source, audit issues).
- `human_audit_sheet.csv`: one row per sample for the human 500-sample audit; fill
  `human_hallucination_yes_no`.

## Rater sheet

`qa/coach/rater/rater_sheet.html` (open in a browser; Export writes a CSV) or
`rater_sheet.csv`: pairs of coach and template text for the same attempt, in random A/B order.
`rater_key.csv` says which side is the coach; do not give it to raters. Preference =
coach-preferred / (pairs rated, ties excluded or counted as half, decide before scoring).
Raters should be learners or teachers who read the UI language of the row.
