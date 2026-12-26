# diarization error rate, 10 ms frames, no collar, overlap scored, best one-to-one speaker mapping
import re,sys,itertools
ref,hyp=sys.argv[1:3]
def frames(segs):
    f={}
    for a,b,s in segs:
        for i in range(int(a*100),int(b*100)):f.setdefault(i,set()).add(s)
    return f
R=[(float(p[3]),float(p[3])+float(p[4]),p[7]) for p in map(str.split,open(ref)) if p and p[0]=="SPEAKER"]
H=[(float(a),float(b),s) for a,b,s in re.findall(r"\[\s*([\d.]+)\s*->\s*([\d.]+)\s*\]\s*(S\d+)",open(hyp).read())]
r,h=frames(R),frames(H);rs=sorted({s for *_,s in R});hs=sorted({s for *_,s in H})
both={}
for i,x in r.items():
    for y in h.get(i,()):
        for s in x:both[s,y]=both.get((s,y),0)+1
pad=hs+[None]*len(rs)
best=max(itertools.permutations(pad,len(rs)) if len(pad)<=9 else [],key=lambda p:sum(both.get((s,y),0) for s,y in zip(rs,p)))
m=dict(zip(rs,best));tot=miss=fa=conf=0
for i in set(r)|set(h):
    a,b=r.get(i,set()),h.get(i,set());ok=sum(m[s] in b for s in a)
    tot+=len(a);miss+=max(0,len(a)-len(b));fa+=max(0,len(b)-len(a));conf+=min(len(a),len(b))-ok
print(f"speakers {len(rs)} real, {len(hs)} found; DER {100*(miss+fa+conf)/tot:.1f}% = missed {100*miss/tot:.1f} + false {100*fa/tot:.1f} + wrong person {100*conf/tot:.1f}")
