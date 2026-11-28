# P3-ML-2: intelligibility score model

Fits the model behind `clearspeak_intelligibility::IntelligibilityModel` and exports it to JSON; `crates/intelligibility`
evaluates that file in pure Rust. Results and caveats: [`ml/reports/p3-intelligibility.md`](../reports/p3-intelligibility.md).

| File | What it does |
|---|---|
| `fit.py` | Loads the Rust features, fits a sign-constrained ridge with hinge terms (5 speaker folds on so762 train), isotonic calibration on out-of-fold scores, exports `model/intel-v0.1.0-so762.json`, the Rust parity fixture (`crates/intelligibility/tests/fixtures/parity.json`), the test summary (`qa/benchmark/intelligibility/so762_test.json`) and `out/py_pred_test.jsonl`. |
| `experiments.py` | Monotone GBDT on the same inputs, and ridge/GBDT on an extended feature set read from the full `ScoringResult` (not shippable without new `IntelligibilityFeatures` fields). |
| `model/intel-v0.1.0-so762.json` | **Shipped model** (`calibration: so762_proxy`), embedded by the crate. |

Features are never computed in Python: the Rust examples `so762_dump` (ScoringResult per clip, production `Scorer`) and
`so762_features` (`features_from_read`, plus the model's score with `--model`) produce them, so training and serving
share one definition. `out/` (dumps, features, predictions) is gitignored. Venv:
`/Users/richardlan/languageapp-phase0-speech-ai/ml/.venv312` (numpy, scipy, scikit-learn). Commands: see "Reproduce" in
the report.

Model JSON: `version`, `calibration`, `weights` (`intercept`, one coefficient per scaled input, `hinges`
`[{feature, knot, sign, weight}]` = `weight * max(0, sign * (x - knot))`, `imputation` for missing optional features,
`input_range` clamps in input order), `calibration_knots` (`[raw, calibrated]`, linear interpolation, clamped at the
ends, then clamped to 0-100), `residual_sd` (80% interval = +/-1.2816 sd / sqrt(scored_ratio)), `min_scored_ratio`.
Inputs, in order: `phone_accuracy`, `weighted_error_load`, `word_accuracy`, `stress_accuracy` (missing ->
imputation, else phone accuracy), `prosody_0_100/100`, `speech_rate_wpm/100`, `pause_ratio`, `snr_db/10`.
