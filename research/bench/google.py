# usage: GOOGLE_CLOUD_PROJECT=... google.py out.json audio.wav '{config}'   (reads the access token from stdin; never prints it)
import base64,json,os,sys,time,urllib.request,urllib.error
out,wav,cfg=sys.argv[1:4];tok=sys.stdin.read().strip();P=os.environ["GOOGLE_CLOUD_PROJECT"]
u=f"https://aiplatform.eu.rep.googleapis.com/v1/projects/{P}/locations/eu/publishers/google/models/gemini-transcribe-1:generateContent"
b=json.dumps({"contents":[{"role":"user","parts":[{"inlineData":{"mimeType":"audio/wav","data":base64.b64encode(open(wav,"rb").read()).decode()}}]}],"generationConfig":{"audioTranscriptionConfig":json.loads(cfg)}}).encode()
t=time.time()
try: r=json.load(urllib.request.urlopen(urllib.request.Request(u,b,{"Authorization":"Bearer "+tok,"Content-Type":"application/json","x-goog-user-project":P}),timeout=240))
except urllib.error.HTTPError as e: print(out,"HTTP",e.code,e.read().decode()[:700]);sys.exit(1)
json.dump(r,open(out,"w"),ensure_ascii=False)
c=r["candidates"][0];ps=c.get("content",{}).get("parts",[])
tr=[p["audioTranscription"] for p in ps if "audioTranscription" in p]
open(out[:-5]+".txt","w").write(" ".join(x.get("text","") for x in tr) or " ".join(p.get("text","") for p in ps))
open(out[:-5]+".spk","w").write("".join(f"[ {w['startOffset'][:-1]} -> {w['endOffset'][:-1]} ] S{ {l:i+1 for i,l in enumerate(sorted({y.get('speakerLabel','') for y in tr}))}[x.get('speakerLabel','')] }\n" for x in tr for w in x.get("words",[]) if "startOffset" in w and "endOffset" in w))
print(out,f"{time.time()-t:.0f}s, finish {c.get('finishReason')}, {len(ps)} parts, {len(tr)} transcription parts, languages",sorted({x.get('languageCode','-') for x in tr}),"speakers",sorted({x.get('speakerLabel','-') for x in tr}),"\n   ",json.dumps(r.get("usageMetadata"))[:400])
