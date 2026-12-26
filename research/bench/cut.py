# cuts mixed.wav at the pauses the voice detector found; pieces under MIN s are joined to the next across short gaps
import re,sys,wave,os
src,vad,out=sys.argv[1:4]; MAX=20.0; GAP=0.35
seg=[(float(a),float(b)) for a,b in re.findall(r"t0=([\d.]+) t1=([\d.]+)",open(vad).read())]
j=[]
for a,b in seg:
    if j and a-j[-1][1]<GAP and b-j[-1][0]<MAX: j[-1][1]=b
    else: j.append([a,b])
w=wave.open(src);n=w.getnframes();x=w.readframes(n);os.makedirs(out,exist_ok=True)
with open(out+".list","w") as l:
    for i,(a,b) in enumerate(j):
        s=max(0,int((a-.15)*16000));e=min(n,int((b+.15)*16000));p=f"{out}/{i:03d}.wav"
        o=wave.open(p,"wb");o.setnchannels(1);o.setsampwidth(2);o.setframerate(16000);o.writeframes(x[2*s:2*e]);o.close();l.write(p+"\n")
print(len(seg),"speech stretches ->",len(j),"pieces, median",sorted(b-a for a,b in j)[len(j)//2],"s")
