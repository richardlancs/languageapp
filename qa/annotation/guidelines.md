# Phone-level annotation guidelines

Guideline version: **v0.1 (draft, 2026-11-27)**. Recorded per utterance in the manifest as `annotation.guideline_version`. Changes after the calibration round bump the minor version; a change that alters how a label is chosen bumps the major version and invalidates agreement figures from earlier versions.

Audience: trained annotators (phonetics students, ESL/pronunciation teachers). Read once fully, then keep §4 (decision procedure) and §6 (ambiguity rules) open while labelling.

Status: **audio examples pending.** §5 describes each example and, where verified, names a public corpus utterance. A curated audio example pack (`qa/annotation/examples/`, not in git: audio is stored with the benchmark audio) is assembled during the calibration round (`recruitment.md` §3).

---

## 1. What you are judging

For each utterance you get: audio, the target text, and a Praat TextGrid (`tooling.md`) whose `phones` tier already holds the **canonical** (expected) ARPAbet phones from the lexicon, aligned to the audio.

For **every canonical phone** you decide one label. Between phones you may add **insertions**. Optionally you mark word stress and an overall intelligibility rating.

You judge **acceptability as English**, not nativeness. The question is: *would a trained listener of US or UK English hear the intended phoneme?* A foreign accent that still delivers the right phoneme is `C`.

## 2. Phone set

Exactly the 39 CMU ARPAbet phones below. No other symbols on the label tier (comments may use IPA). Stress digits (0/1/2) on vowels are ignored for phone labels; stress is a separate tier.

| Vowels | IPA (US / UK where different) | Example | Consonants | IPA | Example |
|---|---|---|---|---|---|
| AA | ɑ (UK LOT: ɒ also → AA) | f**a**ther, h**o**t (US) | B | b | **b**e |
| AE | æ | c**a**t | CH | tʃ | **ch**eese |
| AH | ʌ, ə | c**u**t, **a**bout | D | d | **d**ee |
| AO | ɔ (UK ɔː) | th**ou**ght | DH | ð | **th**ee |
| AW | aʊ | c**ow** | F | f | **f**ee |
| AY | aɪ | h**i**de | G | ɡ | **g**reen |
| EH | ɛ (UK e) | r**e**d | HH | h | **h**e |
| ER | ɝ, ɚ (UK ɜː, ə) | h**ur**t | JH | dʒ | **g**ee |
| EY | eɪ | **a**te | K | k | **k**ey |
| IH | ɪ | **i**t | L | l (clear or dark) | **l**ee |
| IY | i | **ea**t | M | m | **m**e |
| OW | oʊ (UK əʊ) | **oa**t | N | n | **kn**ee |
| OY | ɔɪ | t**oy** | NG | ŋ | pi**ng** |
| UH | ʊ | h**oo**d | P | p | **p**ee |
| UW | u | t**wo** | R | ɹ | **r**ead |
| | | | S | s | **s**ea |
| | | | SH | ʃ | **sh**e |
| | | | T | t | **t**ea |
| | | | TH | θ | **th**eta |
| | | | V | v | **v**ee |
| | | | W | w | **w**e |
| | | | Y | j | **y**ield |
| | | | Z | z | **z**ee |
| | | | ZH | ʒ | sei**z**ure |

The authoritative inventory with IPA mapping is `content/phonemes.json` (P0-CON-1). If it differs from this table, `phonemes.json` wins and this table is fixed.

## 3. Labels

| Label | Name | Use when | Realized phone | `ScoringResult` mapping |
|---|---|---|---|---|
| `C` | Correct | The intended phoneme is heard, including accepted US/UK variants (§6.4) and accented but clearly identifiable realisations | — | `error: None` |
| `S` | Substitution | A **different English phoneme from the 39** is clearly heard in its place | required, one of the 39, ≠ expected | `Substitution`, `recognized` = realized |
| `D` | Deletion | Nothing is heard for this phone (no acoustic trace, or fully absorbed into a neighbour) | — | `Deletion`, `recognized` = None |
| `X` | Distortion | Something is produced for this phone but it is **neither** an acceptable realisation **nor** clearly another English phoneme (e.g. a non-English sound, a sound halfway between two phonemes) | — | `Distortion` |
| `I` | Insertion | An extra phone is heard that has no canonical counterpart (e.g. epenthetic vowel) | required, the closest of the 39 | `Insertion` |

Rules that keep labels consistent:

1. **One label per canonical phone.** Never leave a canonical phone unlabelled; `C` is a positive decision.
2. **Substitution needs an English target.** If you cannot name which of the 39 you heard, it is `X`, not `S`.
3. **Insertion phone must be nameable.** Use the closest of the 39 (an epenthetic schwa is `AH`). Mark at most one insertion between two canonical phones; if two extra phones are heard (rare), add a comment `ins2` and label the more salient one.
4. **Do not move boundaries unless they are clearly wrong** (> about 30 ms off, or covering the wrong segment). Boundaries are not scored in v0; the labels are.
5. **Judge the phone, not the word.** A wrong word (reading error, e.g. "the" read as "a") is marked in the comments tier `misread` and the whole word is excluded from scoring; do not label its phones as errors.

## 4. Decision procedure (per canonical phone)

```
Is anything produced in this phone's slot?
├─ no  → D
└─ yes → Is it an acceptable realisation of the expected phoneme
         (for US or UK English, including §6.4 variants)?
         ├─ yes → C
         └─ no  → Is it clearly one specific other phoneme of the 39?
                  ├─ yes → S + realized phone
                  └─ no  → X
Then: between this phone and the next, is there an extra sound? → add I row
```

Listen at normal speed first, then as often as needed. Look at the spectrogram to confirm (e.g. frication for S vs TH, a vowel formant for an epenthetic vowel), but **the label is a perceptual judgement**: if you clearly hear it and the spectrogram is ambiguous, trust your ear and add a comment.

## 5. Worked examples

Examples marked **[corpus, verified]** name material whose existence and label were checked on the corpus's public documentation. Examples marked **[illustrative]** describe a typical case; the matching audio clip is selected or recorded for the example pack during calibration (pending). No example below is an annotation we produced.

### 5.1 Substitution, clearly another phoneme

**[corpus, verified]** speechocean762 README, word "LISA", canonical `L IY S AH`; the corpus's `mispronunciations` block records canonical `L` → pronounced `D` (phone accuracy 0.4 of 2). If we hear a clear [d] at word onset: `L` → `S`, realized `D`; `IY S AH` judged on their own.

**[illustrative, Mandarin/Cantonese/Vietnamese]** "think" `TH IH NG K` said as [sɪŋk]. Audio: strong sibilant hiss at onset, no dental friction. `TH` → `S` realized `S`. If it sounds like [f] (common in Cantonese-L1 speech): realized `F`. If it is a dental stop [t̪] that you hear as T: realized `T`.

**[illustrative, Japanese/Korean]** "light" said with an onset closer to [ɾ] or [ɹ]: if a clear English R is heard, `L` → `S` realized `R`. If it is a tap that is neither L nor R to your ear, `X` (see §6.1).

**[illustrative, Korean]** "coffee" `K AO F IY` with [p] for F: `F` → `S` realized `P`.

**[illustrative, Hindi]** "vine" `V AY N` with a labiodental approximant [ʋ]: this is the classic V/W ambiguity. If you hear W: `S` realized `W`. If you hear something between V and W, `X`. If it sounds like an acceptable V (light friction), `C`.

### 5.2 Deletion

**[illustrative, Vietnamese/Cantonese/Mandarin]** "fact" `F AE K T` said as [fæk]: no release, no closure for the final T in the waveform. `T` → `D`. Contrast: an **unreleased** final stop [t̚] with a clear closure and vowel transition is acceptable in English, `C`.

**[illustrative, any L1]** "asked" `AE S K T` said as [æst]: `K` → `D`, `T` → `C`.

### 5.3 Insertion

**[illustrative, Japanese]** "street" `S T R IY T` said as [sɯtoɾiːto]. Vowels after S, after T and after the final T. Rows: `I` after S (realized `UW` or `UH`, closest heard), `I` after the first T (realized `OW` or `AH`), `R` judged separately (likely `X` if tapped), `I` after final T (realized `OW`). Each insertion goes in its own slot.

**[illustrative, Hindi/Korean]** "school" `S K UW L` said with a prothetic vowel [ɪskuːl]: `I` before S, realized `IH`.

### 5.4 Distortion

**[corpus, verified]** speechocean762 README describes pronounced-phone `R*` for canonical `R`: "mostly like R but not exactly". In our scheme, if the realisation is not acceptable but not another phoneme, `X`; if a listener would accept it as R, `C`.

**[corpus, verified]** L2-ARCTIC docs give the label `AH,AO*,s`: AH realised as an accented AO. In our scheme: if you hear an acceptable English AO, `S` realized `AO`; if it is a non-English vowel between the two, `X`. (Mapping of corpus labels is in §7.)

**[corpus, verified]** speechocean762 utterance `000010011`, text "WE CALL IT BEAR": the README shows word BEAR `B EH R` with phone accuracies `[2.0, 1.0, 1.0]` (1 = heavy accent). This is a good calibration item: each annotator decides whether the EH and R are `C` (accented but acceptable) or `X` (not acceptable), and the discussion sets the group's threshold. We have not listened to it; whatever our annotators decide is the label.

**[illustrative, Hindi]** retroflex [ʈ] for T in "time": usually heard as T by English listeners → `C`. Only `X` if it impairs identification.

### 5.5 Correct despite accent

**[illustrative, any L1]** "water" `W AO T ER` said with a US flap [ɾ] for T: `C` (accepted variant). Said with a UK non-rhotic final [ə] for ER: `C`.

**[illustrative, any L1]** Vowel slightly too long or slightly fronted but still identifiable: `C`. Length and quality differences that do not change the phoneme are accent, not error.

### 5.6 Native controls

**[illustrative]** CMU ARCTIC native utterances should be almost all `C`. A native reduced form ("and" as [n̩]) follows §6.3. Label native controls blind (annotators are not told which items are native), so they also measure annotator over-flagging.

## 6. Ambiguity rules

### 6.1 Between `S` and `X`

`S` only if you would bet on the specific realized phoneme. If two annotators would plausibly name different phonemes, prefer `X`. Put your best guess in the comments tier (`guess:R`) so adjudication can use it.

### 6.2 Between `D` and `X`

A very weak but present segment (some voicing, a short burst) is not a deletion. `D` only when nothing attributable to the phone is there. Coarticulatory merging where the cue still exists (e.g. "hand bag" with assimilated [m]) is `C` if natural in connected native speech (§6.3), else `S`.

### 6.3 Connected speech and reductions

Accept reductions a careful native speaker uses in read speech: schwa in unstressed function words ("to" `T AH`), flapping (US), glottal T before consonants (UK, e.g. "football"), elision of T/D in clusters across word boundaries ("las(t) night"), assimilation across word boundaries. Label the canonical phone `C` in these cases. Do **not** accept these word-internally where natives do not do them (e.g. deleting T in "after").

### 6.4 US and UK variants

Both are correct. The utterance's `item.accent_reference` (`US`/`UK`/`any`) is informational; in v0 annotators accept **either** standard unless the item explicitly targets one (none do in v0).

| Variant | Accept |
|---|---|
| Rhoticity: post-vocalic R ("car", "hurt") | R present (US) or absent (UK). Absent R → `C`. ER as [ɜː]/[ə] → `C` |
| T flapping between vowels ("better") | Flap → `C` |
| Glottal T before consonants / word-finally | `C` in UK-style speech; between vowels word-internally ("water" as [wɔːʔə]) also accept as UK variant |
| BATH words ("bath", "dance", "can't") | AE or AA → `C` |
| LOT words ("hot", "stop") | US AA or UK [ɒ] → `C` (both map to `AA`) |
| CLOTH/THOUGHT ("dog", "caught") | AA or AO → `C` (cot–caught merger) |
| GOAT ("go") | [oʊ] or [əʊ] → `C` (`OW`) |
| Yod after T/D/N ("tune", "new") | With or without Y → `C` for the canonical phones; an extra Y is not an insertion |
| Dark/clear L, vocalised L ("milk") | `C` unless the L is completely absent and replaced by a vowel heard as another phoneme |
| Weak vowels ("roses", "rabbit") | AH or IH → `C` |

If the lexicon lists several pronunciations of a word, the TextGrid uses the first; any listed variant counts as `C` (choose the closest and comment `variant`).

### 6.5 Stress, length and tone

Phone labels ignore lexical stress and vowel length (stress is its own tier). Pitch movement caused by L1 tone transfer is not a phone error.

### 6.6 Audio problems

Clipping, noise, a cough or a cut-off over a phone: label `C`/`S`/`D`/`X` only if you can judge; otherwise add comment `unjudgeable` on that phone (it is excluded from metrics). If more than 20% of an utterance is unjudgeable, flag the utterance `reject` in the comments tier.

### 6.7 When in doubt

Do not guess silently. Pick the label your rules give, then add a comment (`unsure`, `guess:<phone>`). Unsure items are reviewed first in adjudication and fed back into this document.

## 7. Mapping public corpus labels into our scheme

Used only for stratifying selection and for the corpus-vs-us agreement in `design.md` §6.3, never as ground truth.

| Corpus label | Our label |
|---|---|
| L2-ARCTIC phone kept from forced alignment (no tag) | `C` |
| L2-ARCTIC `CPL,PPL,s` (PPL one of the 39, no `*`) | `S`, realized PPL |
| L2-ARCTIC `CPL,PPL*,s` with PPL = CPL | `X` |
| L2-ARCTIC `CPL,PPL*,s` with PPL ≠ CPL | `S`, realized PPL, flag `nonnative_quality` |
| L2-ARCTIC `CPL,err,s` | `X` |
| L2-ARCTIC `CPL,sil,d` | `D` |
| L2-ARCTIC `sil,PPL,a` | `I`, realized PPL |
| speechocean762 phone accuracy ≥ 1.5, no mispronunciation entry | `C` |
| speechocean762 `mispronunciations` with pronounced-phone P (one of the 39, ≠ canonical) | `S`, realized P |
| speechocean762 pronounced-phone `P*` or `<unk>` | `X` |
| speechocean762 phone accuracy < 1.5 without a mispronunciation entry | undetermined (heavy accent or missed): excluded from corpus agreement |

Stress digits are stripped from all corpus phones before mapping. Exact tag spellings in the released files are verified when the data is downloaded; update this table if they differ.

## 8. Word stress and intelligibility (optional in v0)

- **Stress tier:** for each multi-syllable content word, `ok`, `wrong:<n>` (stressed syllable n, 1-based) or `unsure`.
- **Intelligibility (per utterance):** 1 = mostly unintelligible, 2 = hard to understand, 3 = understandable with effort, 4 = easy to understand with noticeable accent, 5 = easy to understand. Judge intelligibility, not accent strength.
