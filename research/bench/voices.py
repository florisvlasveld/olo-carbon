#!/usr/bin/env python3
"""How well a voice learnt on a headset is found again at a table.

FOLDER holds MEETING.Headset-N.wav and MEETING.Array1-01.wav (16 kHz) of the
AMI corpus, WORDS its MEETING.rttm (ami.py makes them).

voices.py models FOLDER WORDS MODEL.onnx…
    Compares models, on the turns of the reference.
voices.py check MODEL.onnx OUT
    Writes OUT/bands.txt and OUT/voice.txt, which the engine's tests compare
    with (engine/src/voice.rs): a sound that is made up, through Kaldi's bands
    and the model in ONNX Runtime.
voices.py across EMIME MODEL.onnx
    Whether a voice learnt in one language is found in another, and with
    another microphone. EMIME is the folder of the EMIME Bilingual Database
    (emime.org, ODbL): 14 Germans and 14 Finns who also read
    English, at a headset (0) and at a studio microphone (1).
voices.py cut FOLDER WORDS OUT [SECONDS]
    Writes OUT/learn-PERSON.wav, what one person says alone at their headset,
    and OUT/room-MEETING.wav, ten minutes at the table.
voices.py read WORDS RESULT.jsonl…
    What Carbon itself made of those (core/examples/voices.rs): how much of
    what somebody says becomes "Me", and how much of "Me" is another's.
"""
import sys, glob, os, json
import numpy as np

RATE = 16000
how = sys.argv[1] if len(sys.argv) > 1 else ""
words = sys.argv[2] if how == "read" else sys.argv[3] if len(sys.argv) > 3 else ""
folder = sys.argv[2] if len(sys.argv) > 2 else ""
LEARN = ["ES2004a", "IS1009b", "EN2002a", "TS3003b"]
TEST = ["ES2004c", "ES2004d", "IS1009c", "IS1009d", "EN2002c", "EN2002d", "TS3003c", "TS3003d"]

def turns(m):
    out = {}
    for l in open(f"{words}/{m}.rttm"):
        f = l.split(); out.setdefault(f[7], []).append((float(f[3]), float(f[3]) + float(f[4])))
    return out

def alone(t, who, least=1.0):
    """Stretches where only this person speaks."""
    others = sorted(x for w, v in t.items() if w != who for x in v)
    out = []
    for a, b in t[who]:
        parts = [(a, b)]
        for c, d in others:
            parts = [q for p in parts for q in ((p[0], min(p[1], c)), (max(p[0], d), p[1])) if q[1] - q[0] > 0]
        out += [p for p in parts if p[1] - p[0] >= least]
    return out

def sound(path):
    import soundfile as sf
    x, r = sf.read(path, dtype="float32"); assert r == RATE
    return x if x.ndim == 1 else x[:, 0]

def take(x, spans, seconds, skip=0.0):
    got, n = [], 0
    for a, b in spans:
        s = x[int(a * RATE):int(b * RATE)]
        if skip > 0:
            cut = min(len(s), int(skip * RATE)); s = s[cut:]; skip -= cut / RATE
        if len(s) == 0: continue
        got.append(s[:int(seconds * RATE) - n]); n += len(got[-1])
        if n >= seconds * RATE: break
    return np.concatenate(got) if got else np.zeros(0, "float32")

def fbank(x, window="hamming", scale=32768.0):
    import kaldi_native_fbank as knf
    o = knf.FbankOptions(); o.frame_opts.samp_freq = RATE; o.frame_opts.dither = 0; o.frame_opts.window_type = window
    o.frame_opts.snip_edges = True; o.mel_opts.num_bins = 80; o.energy_floor = 0; o.use_energy = False
    f = knf.OnlineFbank(o); f.accept_waveform(RATE, (x * scale).tolist()); f.input_finished()
    m = np.stack([f.get_frame(i) for i in range(f.num_frames_ready)])
    return m - m.mean(0)

class Voice:
    def __init__(self, path):
        import onnxruntime as ort
        o = ort.SessionOptions(); o.intra_op_num_threads = 6
        self.s = ort.InferenceSession(path, o); self.i = self.s.get_inputs()
        self.window = "povey" if "3dspeaker" in path else "hamming"
    def of(self, x):
        f = fbank(x, self.window)[None].astype("float32")
        e = self.s.run(None, {self.i[0].name: f})[0].reshape(-1)
        return e / np.linalg.norm(e)

FROM, LONG = 60.0, 600.0

def wearers():
    T = {m: turns(m) for m in LEARN + TEST}
    LIMIT = 880.0
    clip = lambda sp: [(a, b) for a, b in sp if b < LIMIT]
    heads = {}
    for m in LEARN:
        hs = [sound(f"{folder}/{m}.Headset-{h}.wav") for h in range(4)]
        for who in T[m]:
            sp = clip(alone(T[m], who))
            if sum(b - a for a, b in sp) < 12: print("too little of", who, "in", m); continue
            # (Against each headset's own level: some are set louder.)
            loud = [float(np.sqrt(np.mean(take(h, sp, 60) ** 2)) / np.sqrt(np.mean(h ** 2))) for h in hs]
            heads[who] = (m, hs[int(np.argmax(loud))], sp, sorted(loud)[-1] / sorted(loud)[-2])
    print("people", len(heads), sorted(round(h[3], 1) for h in heads.values()), "a headset's owner is louder than the next by at least", round(min(h[3] for h in heads.values()), 1))
    return T, heads, clip

def models(paths):
    T, heads, clip = wearers()
    tables = {m: sound(f"{folder}/{m}.Array1-01.wav") for m in LEARN + TEST}
    for path in paths:
        v = Voice(path); name = os.path.basename(path)[:-5]
        for how, seconds in (("headset", 10), ("headset", 30), ("headset", 60), ("table", 30)):
            known = {w: v.of(take(h if how == "headset" else tables[m], sp, seconds)) for w, (m, h, sp, _) in heads.items()}
            for test in (3, 8, 30):
                same, other, first, wrong = [], [], 0, 0
                margins = []
                for m in TEST:
                    here = {w: take(tables[m], clip(alone(T[m], w)), test, skip=5) for w in T[m]}
                    here = {w: v.of(x) for w, x in here.items() if len(x) >= test * RATE * 0.6}
                    for me, k in known.items():
                        s = {w: float(k @ e) for w, e in here.items()}
                        if me in s:
                            same.append(s[me]); rest = [x for w, x in s.items() if w != me]; other += rest
                            first += s[me] > max(rest); margins.append(s[me] - max(rest))
                        elif me not in T[m]:
                            other += list(s.values())
                same, other = np.array(same), np.array(other)
                cuts = np.sort(np.concatenate([same, other]))
                eer = min((max((same < c).mean(), (other >= c).mean()), c) for c in cuts)
                strict = other.max()
                print(f"{name:52s} {how:7s} {seconds:2d}s test {test:2d}s  EER {eer[0]*100:4.1f}%  same {same.min():.2f}..{np.median(same):.2f}  others max {strict:.2f} 99% {np.quantile(other,.99):.2f}  found with no mistake {(same > strict).mean()*100:3.0f}%  first of the room {first}/{len(same)}")
        sys.stdout.flush()

def check(path, out):
    t = np.arange(6 * RATE, dtype=np.float32) / RATE; tau = np.float32(2 * np.pi)
    x = (0.2 * np.sin(tau * (180 + 20 * np.sin(3 * t)) * t) + 0.1 * np.sin(tau * 700 * t) * np.cos(2 * t) + 0.05 * np.sin(tau * 2300 * t)).astype("float32")
    f, e = fbank(x), Voice(path).of(x)
    some = [(a, b) for a in (0, 1, 150, 300, 597) for b in (0, 3, 12, 25, 40, 60, 79)]
    open(f"{out}/bands.txt", "w").write("[" + ", ".join(f"({a}, {b}, {f[a, b]:.4f}f32)" for a, b in some) + "]\n")
    open(f"{out}/voice.txt", "w").write("[" + ", ".join(f"{v:.5f}" for v in e[:8]) + "]\n")

def across(root, model):
    from concurrent.futures import ThreadPoolExecutor
    from scipy.signal import resample_poly
    import soundfile as sf
    v = Voice(model)
    people = {os.path.basename(d): d for d in sorted(glob.glob(f"{root}/downsampled_22kHz/*/*/*"))}
    # (Everybody reads the same sentences in a language, so each person gets
    # others to learn from and to be found in.)
    def said(who, language, mic, seconds, first):
        got, n = [], 0
        for f in sorted(glob.glob(f"{people[who]}/{language}/*_{mic}.wav"))[first:]:
            x, r = sf.read(f, dtype="float32"); assert r == 22050
            x = resample_poly(x, 320, 441); loud = np.abs(x) > 0.02 * np.abs(x).max()
            x = x[loud.argmax():len(x) - loud[::-1].argmax()]
            got.append(x); n += len(x)
            if n >= seconds * RATE: break
        return np.concatenate(got)[:int(seconds * RATE)] if n >= 0.8 * seconds * RATE else None
    own = {w: next((os.path.basename(l) for l in glob.glob(f"{d}/*") if not l.endswith("Eng")), None) for w, d in people.items()}
    two = [w for w in people if own[w]]
    ask = {}
    for w in people:
        for l in {"Eng", own[w]} - {None}:
            for mic in (0, 1):
                ask[w, l, mic, "learn"] = (w, l, mic, 30, 0); ask[w, l, mic, "half"] = (w, l, mic, 15, 0)
                for t in (30, 8): ask[w, l, mic, t] = (w, l, mic, t, 60)
    with ThreadPoolExecutor(4) as pool:
        x = dict(zip(ask, pool.map(lambda a: said(*a), ask.values())))
        e = dict(zip(x, pool.map(lambda y: None if y is None else v.of(y), x.values())))
    print("people", len(people), "of whom with two languages", len(two))
    for t in (30, 8):
        for learnt in ("Eng", "own", "both"):
            for heard in ("Eng", "own"):
                for mic in (0, 1):
                    same, other, found, wrong, rooms = [], [], 0, 0, 0
                    for w in two:
                        name = lambda l: "Eng" if l == "Eng" else own[w]
                        if learnt == "both":
                            k = e[w, "Eng", 0, "half"] + e[w, own[w], 0, "half"]; k = k / np.linalg.norm(k)
                        else: k = e[w, name(learnt), 0, "learn"]
                        l = name(heard)
                        if e[w, l, mic, t] is None: continue
                        me = float(k @ e[w, l, mic, t])
                        rest = [float(k @ e[o, l, mic, t]) for o in people if o != w and e.get((o, l, mic, t)) is not None]
                        same.append(me); other += rest; rooms += 1
                        # Carbon's rule (core/src/voice.rs), with everybody in one room.
                        best = max(rest)
                        found += me >= 0.60 or (me >= 0.50 and me - best >= 0.10); wrong += best >= 0.60 or (best >= 0.50 and best - me >= 0.10)
                    same, other = np.array(same), np.array(other)
                    print(f"learnt {learnt:4s} heard {heard:3s} microphone {mic} {t:2d} s: likeness {same.min():.2f}..{np.median(same):.2f}..{same.max():.2f}  others at most {other.max():.2f}  99% {np.quantile(other,.99):.2f}  found {found}/{rooms}  another taken for them {wrong}/{rooms}")
    sys.stdout.flush()

def cut(out, seconds):
    import soundfile as sf
    _, heads, _ = wearers()
    os.makedirs(out, exist_ok=True)
    for who, (m, h, spans, _) in heads.items():
        x = take(h, spans, seconds)
        print(who, m, f"{len(x) / RATE:.0f} s")
        sf.write(f"{out}/learn-{who}.wav", x, RATE, subtype="PCM_16")
    for m in TEST:
        x = sound(f"{folder}/{m}.Array1-01.wav")
        sf.write(f"{out}/room-{m}.wav", x[int(FROM * RATE):int((FROM + LONG) * RATE)], RATE, subtype="PCM_16")

def read(paths):
    """In steps of 10 ms. Where people talk at once, "Me" is right when the
    person is one of them."""
    lines = [json.loads(l) for p in paths for l in open(p)]
    rooms = {l["in"][5:]: l["turns"] for l in lines if "turns" in l}
    n = int(LONG * 100)
    said, voices = {}, {}
    for m, ts in rooms.items():
        for who, v in turns(m).items():
            said[m, who] = a = np.zeros(n, bool)
            for f, t in v: a[max(0, int((f - FROM) * 100)):max(0, int((t - FROM) * 100))] = True
        for t in ts:
            voices.setdefault((m, t["who"]), np.zeros(n, bool))[t["from"] // 10:t["to"] // 10] = True
    found, wrong, away, best, other = [], 0, 0, [], []
    for l in lines:
        if "scores" not in l: continue
        who, m = l["learnt"][6:], l["in"][5:]
        mine = said.get((m, who))
        me = np.zeros(n, bool)
        for v in l["me"]: me |= voices[m, v]
        if mine is None or mine.sum() < 600:
            if mine is None:
                away += 1; wrong += bool(l["me"]); other += [s for _, s in l["scores"]]
            continue
        # (The voice in which most of what they say ended up.)
        parts = {v: (voices[m, v] & mine).sum() for v, _ in l["scores"]}
        home = max(parts, key=parts.get) if parts else None
        best += [s for v, s in l["scores"] if v == home]; other += [s for v, s in l["scores"] if v != home]
        others = np.zeros(n, bool)
        for (r, w), a in said.items():
            if r == m and w != who: others |= a
        heard = np.zeros(n, bool)
        for (r, _), a in voices.items():
            if r == m: heard |= a
        found.append((who, m, (me & mine).sum() / mine.sum(), (heard & ~me & mine & ~others).sum() / mine.sum(), (~heard & mine).sum() / mine.sum(), (me & others & ~mine).sum() / max(1, me.sum()), mine.sum() / 100, l["me"], home, dict(map(tuple, l["scores"]))))
    for who, m, part, lost, quiet, bad, long, me, home, s in sorted(found, key=lambda f: f[2]):
        print(f"{who} in {m}: says {long:4.0f} s, {part * 100:3.0f}% of it is Me, {lost * 100:2.0f}% (alone) somebody else's, {quiet * 100:2.0f}% nobody's, {bad * 100:3.0f}% of Me is another's; voices {me}, theirs is {home}, " + " ".join(f"{v}:{x:.2f}" for v, x in s.items()))
    print(f"found {sum(bool(f[7]) for f in found)} of {len(found)}, somebody else named Me in {sum(bool(f[7]) and f[8] not in f[7] for f in found)}; wrongly in {wrong} of {away} rooms without them")
    there = [f for f in found if f[7]]
    print("of those found, on average: " + ", ".join(f"{np.mean([f[i] for f in there]) * 100:.0f}% {w}" for i, w in ((2, "Me"), (3, "somebody else's while they speak alone"), (4, "heard by nobody"), (5, "of Me another's"))))
    print(f"likeness: theirs {min(best):.2f} to {max(best):.2f}, others at most {max(other):.2f}")

if __name__ == "__main__":
    {"models": lambda: models(sys.argv[4:]), "check": lambda: check(sys.argv[2], sys.argv[3]), "across": lambda: across(sys.argv[2], sys.argv[3]), "cut": lambda: cut(sys.argv[4], float(sys.argv[5]) if len(sys.argv) > 5 else 30.0), "read": lambda: read(sys.argv[3:])}.get(how, lambda: print(__doc__))()
