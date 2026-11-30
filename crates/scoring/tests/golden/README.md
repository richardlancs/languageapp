# Golden clips for the startup self-test

Five short utterances from the speechocean762 test split, committed unchanged (16 kHz, mono, 16-bit
WAV, each under 200 KB). The scoring service scores them at start-up and compares the flagged phones
with `expected.json` (`crates/scoring/src/config.rs`,
`self_test`). A model or classifier whose verdicts differ does not start.

| File | Sentence | Why it is here |
|---|---|---|
| `000030145.wav` | Billy lived in New York | every phone rated 2 (fully correct) by all five experts |
| `000240248.wav` | Love is a strong man in the middle | every phone rated 2 by all five experts |
| `069020075.wav` | She must be made to stay | every phone rated 0 (wrong) |
| `014040052.wav` | Jayme likes mountain biking | every phone rated 0 or 0.2 |
| `014040088.wav` | Here is Peter's socks | every phone rated 0 |

All speakers in the corpus are Mandarin-speaking learners. "Native" here means "rated fully correct by the
experts", not a native speaker.

## Licence and attribution

speechocean762 is released under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Source:
https://www.openslr.org/101 and https://github.com/jimbozhang/speechocean762. Citation: Junbo Zhang,
Zhiwen Zhang, Yongqing Wang, Zhiyong Yan, Qiong Song, Yukai Huang, Ke Li, Daniel Povey, Yujun Wang,
"speechocean762: An Open-Source Non-native English Speech Corpus For Pronunciation Assessment",
Interspeech 2021. The clips are unmodified copies; no endorsement by the authors is implied.

## Regenerating `expected.json`

Only when a model, classifier or verdict rule is deliberately changed and its evaluation has been
reviewed. Run the service with `SCORING_SELF_TEST=record`: it prints the entry for the configured model
and classifier instead of checking. Merge it into `expected.json` by hand and commit it in the same
change as the new model.
