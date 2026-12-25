"""Same questions, other numbers: how many answers change against the trial's own run."""
import sys,json,numpy as np;sys.path.insert(0,'/tmp/trial/benchmarks/search-by-meaning')
import candidate as c
B='/tmp/work/base/'
P=c.Passages(B+'passages.jsonl'); Q=json.load(open('/tmp/work/questions.json'))
word=[json.loads(l) for l in open(B+'word-answers.jsonl')];hits=[json.loads(l)['hits'] for l in open(B+'word-hits.jsonl')]
def load(f): return np.load(f) if f.endswith('.npy') else np.fromfile(f,np.float32).reshape(-1,384)
def sides(pv,qv): return [c.answers(P,w,h,q['q'],pv@v)['candidate'] for w,h,q,v in zip(word,hits,Q,qv)]
def right(q,side):
    t=[(P.all[a]['page'],' > '.join(P.all[a]['title'])) for a in side[1]]
    return any(p in q['pages'] for p,_ in t) if 'pages' in q else any(h in p or h in ti for h in q['has'] for p,ti in t)
def table(name,R,base):
    print('==',name)
    for s in('typed','searched','practice','names'):
        I=[i for i,q in enumerate(Q) if q['set']==s]
        A=[i for i in I if Q[i].get('pages') or Q[i].get('has')]; N=[i for i in I if i not in A]
        W=[(w['status'],[h for h in hh if not P.ours[h]][:len(w.get('passages',[]))]) for w,hh in zip(word,hits)]
        r=[right(Q[i],R[i]) for i in A]; w=[right(Q[i],W[i]) for i in A]
        print(f"{s:9} right {sum(w)} -> {sum(r)} of {len(A)} (gained {sum(a and not b for a,b in zip(r,w))}, lost {sum(b and not a for a,b in zip(r,w))}); nothing_found of {len(N)}: {sum(W[i][0]=='nothing_found' for i in N)} -> {sum(R[i][0]=='nothing_found' for i in N)}; other five than the trial's run: {sum(R[i][1]!=base[i][1] for i in I)} of {len(I)}, as a set {sum(set(R[i][1])!=set(base[i][1]) for i in I)}, status {sum(R[i][0]!=base[i][0] for i in I)}, right changed {sum(right(Q[i],R[i])!=right(Q[i],base[i]) for i in A)}")
if __name__=='__main__':
    m=c.Model('/tmp/model'); q0=np.concatenate([m.vectors([q['q']]) for q in Q]); np.save('/tmp/work/q0.npy',q0)
    base=sides(load(B+'vectors.npy'),q0); table('the trial again',base,base)
    for a in sys.argv[1:]:
        p,q=a.split(','); table(a,sides(load(p),load(q)),base)
