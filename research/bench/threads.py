#!/usr/bin/python3
"""How long the engine takes with 3, 4, 5… threads, while nothing else disturbs it.

  python3 -I research/bench/threads.py TRY ENGINE MODELS SOUND.wav LOG.jsonl MODEL.gguf 3,4,5,6,7 [RUNS]

TRY is core/examples/try.rs, MODELS the folder with the models and SOUND a WAV that
it takes. A run starts only when other programs use less than 0.8 of a core and
there is memory to spare, and is stopped when memory runs short. What others used
during a run is written down with it, and only runs with less than one core of that
count as quiet. Every run is in LOG at once, so a second call goes on where the first
one stopped. It gives up after an hour.
"""
import json, os, resource, statistics, subprocess, sys, tempfile, time
from pathlib import Path

HZ = os.sysconf("SC_CLK_TCK")
tried, engine, models, sound, log, model, counts = sys.argv[1:8]
want = int(sys.argv[8]) if len(sys.argv) > 8 else 5
models, log, counts = Path(models), Path(log), [int(n) for n in counts.split(",")]
# (What a run needs, and enough for the others.)
room = (models / model).stat().st_size / 2**30 + 5


def used():
    user, nice, system, _, _, irq, softirq = map(int, Path("/proc/stat").read_text().split()[1:8])
    return (user + nice + system + irq + softirq) / HZ


def mine():
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return r.ru_utime + r.ru_stime


def free():
    return next(int(l.split()[1]) for l in Path("/proc/meminfo").read_text().splitlines() if l.startswith("MemAvailable")) / 2**20


def others():
    a, t = used(), time.monotonic()
    time.sleep(2)
    return (used() - a) / (time.monotonic() - t)


def runs(n):
    return [r for r in map(json.loads, log.read_text().splitlines() if log.exists() else []) if (r["model"], r["n"]) == (model, n)]


def quiet(n):
    return [r["s"] for r in runs(n) if r["others"] < 1]


end = time.monotonic() + 3600
with tempfile.TemporaryDirectory(dir="/var/tmp") as folder:
    while min(len(quiet(n)) for n in counts) < want and time.monotonic() < end:
        if free() < room or others() > 0.8:
            time.sleep(10)
            continue
        n = min(counts, key=lambda n: (len(quiet(n)), len(runs(n))))
        a, c, t = used(), mine(), time.monotonic()
        p = subprocess.Popen([tried, engine, models / "silero-vad-v6.2-F32.gguf", models / model, models / "Nemotron-3-Diarization-Q8_0.gguf", sound, f"{folder}/out"], env={**os.environ, "CARBON_THREADS": str(n)}, stdout=subprocess.DEVNULL)
        while p.poll() is None and free() > 3 and time.monotonic() - t < 300:
            time.sleep(0.05)
        if p.poll() is None:
            p.kill()
            p.wait()
            continue
        took = time.monotonic() - t
        assert p.returncode == 0, "the engine failed"
        cpu = mine() - c
        with log.open("a") as f:
            f.write(json.dumps({"model": model, "n": n, "s": round(took, 2), "others": round((used() - a - cpu) / took, 2), "cpu": round(cpu, 1)}) + "\n")
for n in counts:
    q = quiet(n)
    print(f"{n} threads: " + (f"{statistics.median(q):.1f} s ({min(q):.1f} to {max(q):.1f}, {len(q)} quiet runs)" if q else "no quiet run") + "".join(f", {r['s']:.1f} s while others used {r['others']:.1f} cores" for r in runs(n) if r["others"] >= 1))
