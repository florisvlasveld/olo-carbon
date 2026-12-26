# writes core/src/models.json: catalogue.py path/to/transcribe.cpp/catalog > core/src/models.json
import json,sys
cat=lambda n:json.load(open(f"{sys.argv[1]}/{n}.json"))
fleurs=lambda c:{b["language"]:round(b["err_pct"],1) for b in c["accuracy_benchmarks"] if b["quant"]=="Q8_0" and b["dataset"]=="fleurs"}
def file(n,quant,rev,sha):
    c=cat(n);d=next(x for x in c["downloads"] if x["quant"]==quant)
    return {"url":f"https://huggingface.co/{c['published_repo']}/resolve/{rev}/{d['filename']}","file":d["filename"],"bytes":d["size_bytes"],"sha256":sha}
def local(n,rev,sha,memory,names,about):
    c=cat(n)
    return {"id":n,"name":c["display_name"],"licence":c["license"].get("display"),"languages":fleurs(c),"source":"transcribe.cpp, FLEURS test, December 2026","names":names,"about":about,"local":{**file(n,"Q8_0",rev,sha),"memory_mb":memory}}
# Wrong words in a hundred on FLEURS, so that they can be compared. Where each
# figure comes from is in docs/MEASURED.md ("Quality of the cloud models").
google={"ar":3.46,"bn":12.71,"zh":6.80,"de":2.99,"en":2.71,"es":1.97,"fr":3.79,"hi":6.09,"id":2.43,"it":1.35,"ja":3.02,"ko":4.33,"mr":11.98,"nl":4.16,"pl":3.11,"pt":2.66,"ro":3.64,"ru":3.64,"ta":17.79,"te":14.90,"th":3.49,"tr":3.56,"uk":3.41,"vi":2.79}
order=["es","fr","de","it","pt","nl","da","sv","fi","ru","tr","ar",None,"hi","vi","ja","zh","ko"]
def compared(row,english): return {k:v for k,v in [*zip(order,row),("en",english)] if k}
assemblyai=compared([4.0,4.8,4.8,3.6,5.3,5.6,11.4,6.2,9.9,7.0,8.0,11.2,18.0,7.4,11.3,3.8,7.3,2.9],3.8)
elevenlabs=compared([3.9,5.8,5.5,3.6,5.5,5.1,9.0,7.7,7.8,7.3,5.9,7.6,20.7,9.3,5.9,3.4,5.5,2.4],4.5)
deepgram=compared([6.7,10.9,12.1,8.3,11.9,11.8,27.0,18.3,20.0,10.6,15.5,22.9,30.2,20.4,15.2,10.7,10.7,6.3],6.8)
azure={"en":2.7,"de":1.8,"fr":5.1,"es":2.0,"it":0.8,"nl":3.6,"tr":2.1,"ar":4.0}
def cloud(id,name,languages,source,names,about,provider,per_hour,where,more=0):
    c={"provider":provider,"per_hour":per_hour,"where":where,"longest_min":10}
    if more: c["names_per_hour"]=more
    return {"id":id,"name":name,"languages":{k:round(v,1) for k,v in languages.items()},"source":source,"names":names,"about":about,"cloud":c}
live="FLEURS test by AssemblyAI, November 2026, of the version for live sound; English by Techsy, of the version before"
out={"prices_of":"2026-12-26","models":[
 cloud("google-transcribe-1","Google Transcribe 1",google,"Google, FLEURS test, December 2026",1000,"Needs a Google Cloud project of your own","google",0.19,"EU"),
 cloud("mai-transcribe-2.5","Azure MAI-Transcribe 2.5",azure,"FLEURS test by Techsy, December 2026, with only 12 sentences for each language",1000,"Microsoft calls it a preview, and its price may go up","azure",0.10,"Your region"),
 cloud("assemblyai-stt-3-7","AssemblyAI STT 3.7",assemblyai,live,1000,"Costs a little more when you have a list of names","assemblyai",0.21,"EU",0.05),
 cloud("elevenlabs-scribe-v3","ElevenLabs Scribe v3",elevenlabs,live,1000,"Costs a little more when you have a list of names","elevenlabs",0.20,"US",0.05),
 cloud("deepgram-nova-3","Deepgram Nova-3",deepgram,live.replace("of the version for live sound; ","for live sound; ").replace(", of the version before",""),40,"Takes about the first 40 of your names, and costs a little more then","deepgram",0.312,"EU",0.078),
 local("cohere-transcribe-2.0","c5ee570b152bafdede71a08da15a10526d889209","5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",2600,0,"The best on this computer"),
 local("cohere-transcribe-2.0-nano","e964315c3683c5c767418452ccce0819f455ac11","2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",800,0,"Small and fast"),
 local("parakeet-ultra","a1539be1b849ea7463b88343e5277b373d0c4ea9","007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",1200,200,"Takes your list of names")],
 "helpers":{"detector":file("silero-vad-v6.2","F32","a9b2d61c20ae4ddf3644edb34969e8185a485448","0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6"),
 "diarizer":file("Nemotron-3-Diarization","Q8_0","dfb4385f5adcd8a108821404b787dbf3835b4590","8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028"),
 # Which voice is the person's own (research/bench/voices.py). CC BY 4.0.
 "voice":{"url":"https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM/resolve/f0c48c298fd835726c27956a5d617bad7115627e/voxceleb_resnet34_LM.onnx",
  "file":"voxceleb_resnet34_LM.onnx","bytes":26530309,"sha256":"7bb2f06e9df17cdf1ef14ee8a15ab08ed28e8d0ef5054ee135741560df2ec068"}}}
print(json.dumps(out,indent=1,ensure_ascii=False))
