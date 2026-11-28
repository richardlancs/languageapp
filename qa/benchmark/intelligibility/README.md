# Intelligibility benchmark (P3-ML-2)

`so762_test.json` is the summary written by `ml/intelligibility/fit.py` for the shipped model on the speechocean762
test split (never trained on): Pearson/Spearman with bootstrap CIs vs `total` and `accuracy`, MAE, r vs fluency and
prosodic, 80% interval coverage, bias by speaker level and age, single-input baselines and the exported weights.
This is the **so762 proxy** benchmark; the listener-panel benchmark is defined in `qa/listener-panel/` and has not
been run. Report: `ml/reports/p3-intelligibility.md`.
