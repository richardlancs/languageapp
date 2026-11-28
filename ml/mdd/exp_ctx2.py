import numpy as np, lightgbm as lgb, pandas as pd
from sklearn.metrics import average_precision_score
from sklearn.model_selection import GroupKFold
import phones as P
from mddmetrics import best_threshold, build_x
from train import REPO, params
d=dict(np.load('out/feat_train.npz')); s=np.load('out/seg_train.npz')
subs=P.l1_substitutions(REPO/'content/l1_profiles')['zh']
x1=build_x(d,subs); seg=s['seg']; y=d['label'].astype(bool); SN=list(s['names'])
F=P.FEATURE_NAMES.index
q=np.stack([x1[:,F('lp_expected')],x1[:,F('margin')],seg[:,SN.index('sub_delta')],seg[:,SN.index('del_delta')]],1)
qn=['lpe','mar','subd','deld']
utt=d['utt']
def shift(v,k):
    out=np.zeros_like(v); n=len(v)
    if k>0: out[k:]=v[:-k]; ok=np.r_[np.zeros(k,bool),utt[k:]==utt[:-k]]
    else: k=-k; out[:-k]=v[k:]; ok=np.r_[utt[:-k]==utt[k:],np.zeros(k,bool)]
    out[~ok]=0; return out
cols=[];names=[]
for k,tag in [(1,'p1'),(-1,'n1'),(2,'p2'),(-2,'n2')]:
    for j,n in enumerate(qn): cols.append(shift(q[:,j],k)); names.append(f'{tag}_{n}')
word=np.cumsum((d['index_in_word']==0)|np.r_[True,utt[1:]!=utt[:-1]])
df=pd.DataFrame({'w':word,'u':utt,'lpe':q[:,0],'mar':q[:,1],'subd':q[:,2]})
for c,fn in [('lpe','min'),('lpe','mean'),('mar','min'),('subd','max')]:
    cols.append(df.groupby('w')[c].transform(fn).values); names.append(f'w_{fn}_{c}')
for c in ['lpe','mar']:
    cols.append(df.groupby('u')[c].transform('mean').values); names.append(f'u_mean_{c}')
ctx=np.stack(cols,1).astype(np.float32)
folds=list(GroupKFold(5).split(x1,y,d['spk'])); cfg={"num_leaves":63,"min_child_samples":100}
def run(x,nm):
    cat=[c for c in P.CATEGORICAL+['sub_best'] if c in nm]; oof=np.zeros(len(y))
    for tr,va in folds:
        dtr=lgb.Dataset(x[tr],y[tr],feature_name=nm,categorical_feature=cat); dva=lgb.Dataset(x[va],y[va],reference=dtr)
        b=lgb.train(params(cfg),dtr,3000,valid_sets=[dva],callbacks=[lgb.early_stopping(100,verbose=False)])
        oof[va]=b.predict(x[va],num_iteration=b.best_iteration)
    return round(average_precision_score(y,oof),4), round(best_threshold(y,oof)[1],4)
N=list(P.FEATURE_NAMES)
X=np.c_[x1,seg,ctx]; NM=N+SN+names
print('full ctx', run(X,NM), flush=True)
nos=[i for i,n in enumerate(NM) if n not in SN and not n.endswith(('subd','deld'))]
print('ctx without seg', run(X[:,nos],[NM[i] for i in nos]), flush=True)
no2=[i for i,n in enumerate(NM) if not n.startswith(('p2_','n2_'))]
print('full minus +-2', run(X[:,no2],[NM[i] for i in no2]), flush=True)
