#!/bin/sh
# Policy / learning-rate sweep on fold A, scored on the held-out half B (train split only).
set -x
cd "$(dirname "$0")/../.."
PY=${PY:-${CLEARSPEAK_ML_DIR:?set CLEARSPEAK_ML_DIR in .env}/.venv312/bin/python}
export HF_HUB_OFFLINE=1
O=ml/finetune/out/sweep
$PY ml/finetune/train_ctc.py --fold A --out $O/base --max-epochs 0 --eval-oof
for cfg in "drop 2e-5" "unk 2e-5" "canonical 2e-5" "drop 5e-5"; do
  set -- $cfg
  $PY ml/finetune/train_ctc.py --fold A --out $O/$1_$2 --policy $1 --lr $2 --minutes 15 --eval-oof
done
echo SWEEP_DONE
