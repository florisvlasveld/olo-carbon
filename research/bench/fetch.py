import csv,io,json,os,subprocess,sys,tarfile,urllib.request,concurrent.futures as cf
out,N=sys.argv[1],30
B="https://huggingface.co/datasets/google/fleurs/resolve/main/data/"
def lang(cfg):
    tsv=urllib.request.urlopen(B+cfg+"/test.tsv",timeout=40).read().decode()
    meta={r[1]:r for r in csv.reader(io.StringIO(tsv),delimiter="\t",quoting=csv.QUOTE_NONE)}
    res=[]
    # read as a stream; members are only read into memory, never extracted by their own names
    with tarfile.open(fileobj=urllib.request.urlopen(B+cfg+"/audio/test.tar.gz",timeout=60),mode="r|gz") as t:
        for m in t:
            n=os.path.basename(m.name)
            if not m.isfile() or n not in meta: continue
            p=f"{out}/{cfg}_{len(res):03d}.wav"
            subprocess.run(["ffmpeg","-v","error","-y","-i","pipe:0","-ar","16000","-ac","1",p],input=t.extractfile(m).read(),check=True)
            r=meta[n]; res.append(dict(path=p,lang=cfg[:2],id=r[0],text=r[2],gender=r[-1]))
            if len(res)==N: break
    return res
with cf.ThreadPoolExecutor(2) as ex: res=sum(ex.map(lang,["nl_nl","en_us"]),[])
json.dump(res,open(f"{out}/index.json","w"),ensure_ascii=False,indent=1); print(len(res),"clips")
