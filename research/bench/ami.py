import pyarrow.parquet as pq,subprocess,sys
d=sys.argv[1];f=pq.ParquetFile(d+"/sdm0.parquet");print(f.schema_arrow.names,f.metadata.num_rows,"meetings")
for i,b in enumerate(f.iter_batches(batch_size=1)):
    r=b.to_pylist()[0]
    p=f"{d}/m{i}"
    subprocess.run(["ffmpeg","-v","error","-y","-i","pipe:0","-ar","16000","-ac","1",p+".wav"],input=r["audio"]["bytes"],check=True)
    open(p+".rttm","w").write("".join(f"SPEAKER m 1 {a} {e-a} <NA> <NA> {s} <NA> <NA>\n" for a,e,s in zip(r["timestamps_start"],r["timestamps_end"],r["speakers"])))
    print(p[-2:],round(max(r["timestamps_end"])/60,1),"min",len(set(r["speakers"])),"speakers")
    if i==2:break
