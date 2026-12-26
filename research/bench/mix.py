# mixed.wav: Dutch and English sentences by turns, 0.5 s apart; ref.json: its words, each with its language
import json,wave,re,sys
d=sys.argv[1]; idx=json.load(open(d+"/fleurs/index.json"))
nl=[r for r in idx if r["lang"]=="nl"][:15]; en=[r for r in idx if r["lang"]=="en"][:15]
norm=lambda t:re.sub(r"[^\w\s']"," ",t.lower().replace("’","'")).split()
ref=[];w=wave.open(d+"/mixed.wav","wb");w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000);n=0
for pair in zip(nl,en):
    for r in pair:
        a=wave.open(r["path"]);x=a.readframes(a.getnframes());w.writeframes(x+b"\0\0"*8000);n+=len(x)//2+8000
        ref+=[(t,r["lang"]) for t in norm(r["text"])]
w.close();json.dump(ref,open(d+"/ref.json","w"));print(round(n/16000),"s",len(ref),"words")
