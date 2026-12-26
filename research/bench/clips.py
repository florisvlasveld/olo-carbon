import json,sys
d=sys.argv[1]; idx=json.load(open(d+"/fleurs/index.json"))
nl=[r for r in idx if r["lang"]=="nl"][:15]; en=[r for r in idx if r["lang"]=="en"][:15]
open(d+"/clips.list","w").write("".join(r["path"]+"\n" for p in zip(nl,en) for r in p))
