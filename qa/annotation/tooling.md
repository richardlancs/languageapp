# Annotation tooling

Component: P0-QA-1. Decision for benchmark-v0: **Praat TextGrids**, converted to a flat **label TSV** for agreement and metrics. Revisit Label Studio for v1 scale.

## 1. Options considered

| | Praat + TextGrid | Label Studio (self-hosted, open-source edition) | Custom web UI |
|---|---|---|---|
| Phone-level segment editing on a spectrogram | Excellent: purpose-built, spectrogram, formants, zoom, play selection | Audio region labelling works, but fine phone-length regions (30–100 ms) on a waveform are awkward; no proper spectrogram analysis | Whatever we build |
| Familiar to phonetics annotators | Yes, standard in phonetics training | Rarely | No |
| Matches public corpora | L2-ARCTIC ships Praat TextGrids, so our conventions and converters work on both | No | No |
| Task queues, assignment, progress tracking, blind double annotation | None built in; we manage files | Built in (projects, users, review) | Build it |
| Setup cost | Free desktop app, no server | Needs a server (we may not run services in Phase 0) | Weeks of engineering |
| Export | `.TextGrid` text files | JSON/CSV | Any |

**Choice for v0:** Praat. Annotation quality per phone matters most at 200 utterances, and our annotators already know Praat. Queueing for 4–6 people is done with a shared folder per annotator and a tracking sheet (a simple CSV in the release workspace). Praat is free software (GPL), from <https://www.fon.hum.uva.nl/praat/>; TextGrid file formats: <https://www.fon.hum.uva.nl/praat/manual/TextGrid_file_formats.html>.

**For v1 (1,000+ utterances per L1, ratings at scale):** pilot Label Studio for utterance-level tasks (intelligibility rating, stress yes/no, triage), keeping Praat for phone labels, or build the custom UI only if the product's own review tooling needs it anyway.

## 2. TextGrid conventions

One TextGrid per utterance, file name `<benchmark_id>.TextGrid` (the manifest `id`), UTF-8, Praat "long" text format.

Pre-filled tiers (generated from forced alignment, annotators edit `phones` labels and add to `comments`):

| Tier (name exact) | Type | Content |
|---|---|---|
| `words` | interval | Orthographic words of the target text; silence intervals empty |
| `phones` | interval | One interval per canonical phone, label = ARPAbet phone without stress digit. Annotators rewrite labels per the table below |
| `stress` | interval (aligned to `words`) | Optional: `ok`, `wrong:<n>`, `unsure` |
| `comments` | point | Free text: `unsure`, `guess:<PHONE>`, `variant`, `unjudgeable`, `misread`, `reject`, `ins2`, `nonnative_quality`, IPA notes |

Labels on the `phones` tier extend the L2-ARCTIC convention (so one parser handles both), adding `x` for distortion:

| Our label | Written on the `phones` tier |
|---|---|
| `C` | `T` (canonical phone unchanged) |
| `S` | `TH,S,s` (canonical, realized, `s`) |
| `D` | `T,sil,d` |
| `X` | `R,err,x` |
| `I` | a new interval labelled `sil,AH,a` (inserted between canonical phones) |

Only the 39 ARPAbet symbols, `sil` and `err` may appear in the label fields. IPA only in `comments`.

## 3. Label file format (export)

TextGrids are converted to a **label TSV**, the single format used by `kappa.py`, metrics code and the release. UTF-8, tab-separated, one header line:

```
utt_id	position	expected	label	realized
cs-v0-000123	0	TH	S	S
cs-v0-000123	1	IH	C	-
cs-v0-000123	2	NG	C	-
cs-v0-000123	3	K	D	-
cs-v0-000123	i4	-	I	AH
```

(Synthetic example, not real data.)

| Column | Values |
|---|---|
| `utt_id` | manifest `id` |
| `position` | `0`..`N-1` for canonical phones in order; `i<k>` for an insertion before canonical position k (`i<N>` = after the last phone) |
| `expected` | canonical phone (39 set), `-` on insertion rows |
| `label` | `C`, `S`, `D`, `X`, `U` (unjudgeable/misread, excluded) on canonical rows; `I` on insertion rows |
| `realized` | phone (39 set) for `S` and `I`; `-` otherwise |

Phones carrying an `unjudgeable` comment, and phones of `misread` words, are written with label `U` (realized `-`). `kappa.py` drops an item from agreement when **any** annotator marked it `U` and reports how many it dropped; metrics code drops them too. One file per annotator per release: `labels/<annotator_id>/<stratum>.tsv` (or one file per annotator; utterance IDs make files concatenable).

The converter `textgrid_to_labels.py` (TextGrid → TSV, stdlib only) is **not written yet**; it is the next tooling task once the first TextGrids exist, with tests on an L2-ARCTIC annotation file and on synthetic TextGrids.

## 4. `kappa.py`

`qa/annotation/kappa.py` computes Cohen's kappa (2 files) or Fleiss' kappa (`--fleiss`, 2+ files) from label TSVs. Standard library only.

```
python3 qa/annotation/kappa.py A.tsv B.tsv                    # binary, Cohen
python3 qa/annotation/kappa.py A.tsv B.tsv --mode type --confusion
python3 qa/annotation/kappa.py A.tsv B.tsv C.tsv --fleiss --mode detail
```

It validates every row (phone set, label set, realized-phone rules, duplicate rows) and refuses files that cover different canonical phones, so it doubles as the format validator. Pairing rules: `recruitment.md` §5.1.

Tests (synthetic data only):

```
python3 -m unittest discover -s qa/annotation/tests -v
```

They check a hand-computed 2×2 Cohen example (κ = 0.40), perfect agreement, the undefined case, insertion-slot pairing, `U` exclusion, the `detail` mode, input validation, and Fleiss' kappa against the worked example in the Wikipedia article "Fleiss' kappa" (κ = 0.210).

## 5. Storage

Audio and TextGrids live in project object storage next to the benchmark audio (never in git). Git holds the guidelines, schema, scripts and, at release, the label TSVs and `manifest.jsonl` (no audio, no learner personal data; corpus speakers appear only by corpus ID or anonymised ID).
