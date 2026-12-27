#!/usr/bin/python3
"""How long the engine takes for a recording, and its memory, beside BUSY busy programs.

  python3 -I research/bench/busy.py TRY MODELS SOUND.wav BUSY ENGINE MODEL.gguf [SECONDS]

TRY is core/examples/try.rs, MODELS the folder with the voice detector and the diarizer.
The engine and the busy programs run in groups of their own, as programs on Olo do. It
starts when other programs use less than one core, or after a minute, and says how many
they used then. After SECONDS (100) it gives up.
"""
import os, subprocess, sys, tempfile, time
from pathlib import Path

HZ = os.sysconf("SC_CLK_TCK")
tried, models, sound, busy, engine, model = sys.argv[1:7]
cap = float(sys.argv[7]) if len(sys.argv) > 7 else 100
units = {k: f"carbon-measure-{k}-{os.getpid()}.scope" for k in ("load", "engine")}
LOOPS = "import os, sys\nfor _ in range(int(sys.argv[1]) - 1):\n if os.fork() == 0: break\nwhile True: pass"


def scope(which, *args, **more):
    return subprocess.Popen(["systemd-run", "--user", "--scope", "-q", "--collect", f"--unit={units[which]}", *args], **more)


def others():
    def used():
        v = [int(n) for n in Path("/proc/stat").read_text().split()[1:9]]
        return (sum(v) - v[3] - v[4]) / HZ
    a, t = used(), time.monotonic()
    time.sleep(1.5)
    return (used() - a) / (time.monotonic() - t)


def memory():
    """All of it in GB, and what isn't shared with the file of the model."""
    out = [0, 0]
    for p in Path("/proc").glob("[0-9]*"):
        try:
            if os.readlink(p / "exe") == os.path.realpath(engine):
                f = dict(l.split(":") for l in (p / "smaps_rollup").read_text().splitlines()[1:])
                out = [a + int(f[k].split()[0]) / 2**20 for a, k in zip(out, ("Pss", "Private_Dirty"))]
        except (OSError, ValueError, KeyError):
            pass
    return out


end = time.monotonic() + 60
while (before := others()) >= 1 and time.monotonic() < end:
    pass
with tempfile.TemporaryDirectory(dir="/var/tmp") as folder:
    try:
        if int(busy):
            scope("load", sys.executable, "-c", LOOPS, busy)
            time.sleep(1)
        begun, top = time.monotonic(), [0, 0]
        p = scope("engine", tried, engine, f"{models}/silero-vad-v6.2-F32.gguf", model, f"{models}/Nemotron-3-Diarization-Q8_0.gguf", sound, f"{folder}/out", stdout=subprocess.PIPE, text=True)
        while p.poll() is None and time.monotonic() - begun < cap:
            time.sleep(0.2)
            top = [max(a, b) for a, b in zip(top, memory())]
        print(f"{busy} busy, others {before:.1f} cores before, {top[0]:.1f} GB, {top[1]:.1f} its own:", "not done" if p.poll() is None else "done", flush=True)
    finally:
        subprocess.run(["systemctl", "--user", "stop", *units.values()], stderr=subprocess.DEVNULL)
    print(p.stdout.read(), end="")
