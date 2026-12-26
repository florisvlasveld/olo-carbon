import re
def fr(s):
    f={}
    for a,b,k in s:
        for i in range(int(a*100),int(b*100)):f.setdefault(i,set()).add(k)
    return f
for m in range(3):
    R=fr([(float(p[3]),float(p[3])+float(p[4]),p[7]) for p in map(str.split,open(f"data/ami/m{m}.rttm"))])
    H=fr([(float(a),float(b),s) for a,b,s in re.findall(r"\[\s*([\d.]+)\s*->\s*([\d.]+)\s*\]\s*(S\d+)",open(f"out/diar{m}.txt").read())])
    V=fr([(float(a),float(b),1) for a,b in re.findall(r"t0=([\d.]+) t1=([\d.]+)",open(f"out/vadm{m}.txt").read())])
    tot=sum(map(len,R.values()))
    none=[i for i in R if i not in H]; over=sum(len(R[i])-len(H[i]) for i in R if i in H and len(R[i])>len(H[i]))
    q=sum(len(R[i]) for i in none if i not in V); s=sum(len(R[i]) for i in none if i in V)
    sp=[i for i in V if i in R]
    print(f"m{m}: missed because nobody was marked: {100*(q+s)/tot:.1f}% (voice detector hears nothing either: {100*q/tot:.1f}, hears speech: {100*s/tot:.1f}); second voice missed in overlap: {100*over/tot:.1f}%; of detected speech, no speaker marked: {100*sum(i not in H for i in V)/len(V):.1f}%")
