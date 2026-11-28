#!/bin/sh
# Retrain the Phase 1 v2 GBDT (ml/mdd/train.py, unchanged) on features from the fine-tuned model.
# Train features are out-of-fold: half B from the fold-A model, half A from the fold-B model.
# Test features come from the full model (the one that ships). Nothing under ml/mdd is written.
set -ex
cd "$(dirname "$0")/../.."
REPO=$PWD
PY=${PY:-${CLEARSPEAK_ML_DIR:?set CLEARSPEAK_ML_DIR in .env}/.venv312/bin/python}
G=ml/finetune/out/gbdt
$PY ml/finetune/features.py merge --out $G/out/feat_train.npz $G/out/feat_train_A.npz $G/out/feat_train_B.npz
$PY ml/finetune/features.py merge --out $G/out/seg_train.npz $G/out/seg_train_A.npz $G/out/seg_train_B.npz
OMP=$($PY -c "import sklearn,os;print(os.path.dirname(sklearn.__file__))")/.dylibs
cd $G   # train.py reads out/seg_{split}.npz relative to the working directory
DYLD_LIBRARY_PATH=$OMP $PY $REPO/ml/mdd/train.py --v2 --out run --train out/feat_train.npz --test out/feat_test.npz \
  --model-out mdd-gbdt-ft.json --fixture-out run/parity_ft.json
# Give the candidate its own version string so ScoringResult.model_version tells it apart.
$PY - <<'EOF'
import json
p = "mdd-gbdt-ft.json"
m = json.load(open(p))
m["version"] = "mdd-gbdt-p2-ft1"
m["meta"]["acoustic_model"] = "ml/finetune/out/ft_full/best (model A CTC fine-tuned on so762 train, P2-ML-2)"
m["meta"]["trained_on"] += "; out-of-fold features from two half-speaker fine-tunes"
json.dump(m, open(p, "w"), separators=(",", ":"))
print("version", m["version"])
EOF
