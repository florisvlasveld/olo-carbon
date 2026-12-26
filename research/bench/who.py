# for every word Google timed: is its speaker right, by Google's label and by the local diarizer's (nearest turn when none covers it)?
import json,re,itertools
R=[(float(p[3]),float(p[3])+float(p[4]),p[7]) for p in map(str.split,open("data/ami/m2.rttm"))]
D=[(float(a),float(b),s) for a,b,s in re.findall(r"\[\s*([\d.]+)\s*->\s*([\d.]+)\s*\]\s*(S\d+)",open("out/diar2.txt").read())]
W=[]
for p in json.load(open("out/g-ami.json"))["candidates"][0]["content"]["parts"]:
    t=p["audioTranscription"]
    for w in t.get("words",[]):
        a=float(w.get("startOffset","0s")[:-1]);b=float(w.get("endOffset","0s")[:-1]);W.append(((a+b)/2,t.get("speakerLabel"),b-a))
def at(S,t): return {s for a,b,s in S if a<=t<b}
def near(S,t): return min(S,key=lambda x:max(x[0]-t,t-x[1],0))[2]
rows=[(at(R,t),g,at(D,t),near(D,t)) for t,g,_ in W]
known=[r for r in rows if r[0]]
one=[r for r in known if len(r[0])==1]
def best(lab,L):
    rs=sorted({s for *_,s in R});hs=sorted({lab(r) for r in L});hs+=[None]*max(0,len(rs)-len(hs))
    return max(sum(dict(zip(p,rs)).get(lab(r)) in r[0] for r in L) for p in itertools.permutations(hs,len(rs)))
print(len(W),"words;",len(known),"at a time the reference has a speaker;",len(one),"with exactly one")
for n,l in(("Google's labels",lambda r:r[1]),("local diarizer",lambda r:r[3])):
    print(f"{n:16s} right for {100*best(l,known)/len(known):.1f}% of words; where one person speaks {100*best(l,one)/len(one):.1f}%")
print("words with no local turn covering them:",sum(not r[2] for r in rows))
print("last word at",round(max(t for t,*_ in W)),"s of 840; longest word",round(max(x for *_,x in W),1),"s")
