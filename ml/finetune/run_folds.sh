#!/bin/sh
# Chosen config (sweep: drop policy, lr 5e-5): fold B and the full model. Fold A = sweep/drop_5e-5.
set -x
cd "$(dirname "$0")/../.."
PY=${PY:-${CLEARSPEAK_ML_DIR:?set CLEARSPEAK_ML_DIR in .env}/.venv312/bin/python}
export HF_HUB_OFFLINE=1
O=ml/finetune/out
$PY ml/finetune/train_ctc.py --fold B --out $O/ft_B --policy drop --lr 5e-5 --minutes 25 --eval-oof
$PY ml/finetune/train_ctc.py --fold full --out $O/ft_full --policy drop --lr 5e-5 --minutes 25
echo FOLDS_DONE
