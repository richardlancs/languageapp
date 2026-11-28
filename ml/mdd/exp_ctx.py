import numpy as np, lightgbm as lgb, json
from sklearn.metrics import average_precision_score
from sklearn.model_selection import GroupKFold
import phones as P
from mddmetrics import best_threshold, build_x
from train import REPO, params
d=dict(np.load('out/feat_train.npz')); s=np.load('out/seg_train.npz')
subs=P.l1_substitutions(REPO/'content/l1_profiles')['zh']
x1=build_x(d,subs); seg=s['seg']; y=d['label'].astype(bool)
F=P.FEATURE_NAMES.index
lpe=x1[:,F('lp_expected')]; mar=x1[:,F('margin')]; gop=x1[:,F('gop')]
utt=d['utt']; pos=d['pos']
# neighbour features (within utterance)
def shift(v,k,fill):
    out=np.full_like(v,fill)
    if k>0: out[k:]=v[:-k]; same=np.r_[np.zeros(k,bool), utt[k:]==utt[:-k]]
    else: out[:k]=v[-k:]; same=np.r_[utt[:k]==utt[-k:], np.zeros(-k,bool)]
    out[~same]=fill; return out
nb=np.stack([shift(lpe,1,0),shift(lpe,-1,0),shift(mar,1,0),shift(mar,-1,0)],1)
# word id: index_in_word resets
word=np.cumsum((d['index_in_word']==0)|np.r_[True,utt[1:]!=utt[:-1]])
def grp(v,g,fn):
    out=np.zeros_like(v); 
    for gid in np.unique(g):
        m=g==gid; out[m]=fn(v[m])
    return out
_,ui=np.unique(utt,return_inverse=True)
import pandas as pd
df=pd.DataFrame({'u':ui,'w':word,'lpe':lpe,'mar':mar})
wmin=df.groupby('w')['lpe'].transform('min').values; wmean=df.groupby('w')['lpe'].transform('mean').values
umean=df.groupby('u')['lpe'].transform('mean').values; umar=df.groupby('u')['mar'].transform('mean').values
ctx_w=np.stack([wmin,wmean],1); ctx_u=np.stack([umean,umar],1)
folds=list(GroupKFold(5).split(x1,y,d['spk'])); cfg={"num_leaves":63,"min_child_samples":100}
def run(x,names,cat):
    oof=np.zeros(len(y))
    for tr,va in folds:
        dtr=lgb.Dataset(x[tr],y[tr],feature_name=names,categorical_feature=cat); dva=lgb.Dataset(x[va],y[va],reference=dtr)
        b=lgb.train(params(cfg),dtr,3000,valid_sets=[dva],callbacks=[lgb.early_stopping(100,verbose=False)])
        oof[va]=b.predict(x[va],num_iteration=b.best_iteration)
    fs=[best_threshold(y[va],oof[va])[1] for _,va in folds]
    return average_precision_score(y,oof), best_threshold(y,oof)[1], np.round(fs,3)
N=list(P.FEATURE_NAMES); C=list(P.CATEGORICAL); SN=list(s['names'])
xs=np.concatenate([x1,seg],1)
for name,x,nm in [('v1',x1,N),('v1+seg',xs,N+SN),('v1+seg+nb',np.c_[xs,nb],N+SN+['lpe_p','lpe_n','mar_p','mar_n']),
  ('v1+seg+nb+word',np.c_[xs,nb,ctx_w],N+SN+['lpe_p','lpe_n','mar_p','mar_n','w_min','w_mean']),
  ('v1+seg+nb+word+utt',np.c_[xs,nb,ctx_w,ctx_u],N+SN+['lpe_p','lpe_n','mar_p','mar_n','w_min','w_mean','u_mean','u_mar'])]:
    print(name, run(x,nm,[c for c in C+['sub_best'] if c in nm]), flush=True)
