#!/usr/bin/env python3
"""Many hard tasks at once, in the real window. Usage: stress.py <rusel binary> [part…]; parts: tasks, flood, waves, long, past, junk.
Memory is the window's alone in MB, frames are in milliseconds, cpu in percent of one core."""
import json, os, re, sys, threading, time

sys.dont_write_bytecode = True
import bench, fixtures

class Load(bench.Window):
    def __enter__(self):
        super().__enter__()
        self.env["RUSEL_TIMING"] = "frames"
        self.frames, self.seen = [], []
        return self

    def go(self):
        ms = self.start()
        def read():
            for l in self.p.stderr:
                if l.startswith("frame "): self.frames.append((time.time(), int(l.split()[1]) / 1000))
                else: self.seen.append(l.strip())
        threading.Thread(target=read, daemon=True).start()
        self.ready()
        return ms

    def ask(self, text, new=True):
        if new:
            self.x_do("key", "ctrl+n")
            time.sleep(0.25)
        self.x_do("type", "--delay", "4", text)
        time.sleep(0.1)
        self.x_do("key", "Return")
        time.sleep(0.15)

    def done(self):
        return len(open(self.log).readlines()) if os.path.exists(self.log) else 0

    def watch(self, want, limit, poke=True):
        """Until so many answers are done: the highest memory, the load and how long pictures take, with someone typing."""
        top, c, t, n = 0, self.cpu(), time.time(), 0
        while self.done() < want:
            if time.time() - t > limit: raise RuntimeError("%d of %d after %d s; %s" % (self.done(), want, limit, self.seen[-3:]))
            if self.p.poll() is not None: raise RuntimeError("ended with %s: %s" % (self.p.returncode, self.seen[-5:]))
            top = max(top, self.memory()["rss"])
            n += 1
            if poke and n % 4 == 0: self.x_do("key", "a" if n % 8 else "BackSpace")
            time.sleep(0.2)
        s = time.time() - t
        f = sorted(x[1] for x in self.frames if x[0] >= t) or [0]
        return {"seconds": round(s, 1), "rss": round(top, 1), "cpu": round((self.cpu() - c) / s / 10), "fps": round(len(f) / s), "frame": round(f[len(f) // 2], 1), "frame95": round(f[int(len(f) * .95)], 1), "worst": round(f[-1], 1)}

    def rest(self, secs=7):
        time.sleep(secs)
        c, t, n = self.cpu(), time.time(), len(self.frames)
        time.sleep(3)
        return {"rss_after": round(self.memory()["rss"], 1), "cpu_after": round((self.cpu() - c) / 30, 1), "frames_after": len(self.frames) - n}

def tasks(binary, n, rounds=12, pace=16):
    with Load(binary) as w:
        w.go()
        for i in range(n): w.ask("storm %d %d %d" % (rounds, i + 1, pace))
        return {**w.watch(n, 200), **w.rest()}

def flood(binary):
    """Text faster than any model gives it."""
    return tasks(binary, 8, 50, 3)

def waves(binary, n=6, times=5):
    """The same again and again: memory has to stop growing."""
    with Load(binary) as w:
        w.go()
        rss = []
        for k in range(times):
            for i in range(n): w.ask("storm 3 %d" % (k * n + i + 1))
            w.watch(n * (k + 1), 150)
            rss.append(w.rest(4)["rss_after"])
        return {"rss_after_each": rss}

def long(binary, rounds=150):
    """One conversation that never ends."""
    with Load(binary) as w:
        w.go()
        w.ask("storm %d 1" % rounds)
        return {**w.watch(1, 400), **w.rest()}

def past(binary, folders=40, each=50):
    """Years of use: thousands of conversations, one of them huge."""
    with Load(binary) as w:
        s = json.load(open(w.dir + "/h/.rusel/state.json"))
        src = [json.loads(l) for l in open([os.path.join(d, f) for d, _, fs in os.walk(w.dir + "/h/.claude/projects") for f in fs if f.endswith(".jsonl")][0])]
        for i in range(folders):
            d = w.dir + "/h/p%02d" % i
            os.makedirs(d)
            s["folders"].append(d)
            h = w.dir + "/h/.claude/projects/" + re.sub(r"[^A-Za-z0-9]", "-", d)
            os.makedirs(h)
            for k in range(each):
                name = "%08d-0000-4000-8000-%012d" % (i, k)
                with open(h + "/" + name + ".jsonl", "w") as f:
                    for r in src: f.write(json.dumps({**r, "sessionId": name}) + "\n")
        big = w.dir + "/h/.claude/projects/" + re.sub(r"[^A-Za-z0-9]", "-", w.project) + "/" + fixtures.SESSION + ".jsonl"
        with open(big, "w") as f:
            for k in range(1500):
                for r in src[1:4]:
                    r = json.loads(json.dumps(r))
                    r.update(uuid="%s-%d" % (r["uuid"], k), parentUuid=None)
                    if r["type"] == "user" and isinstance(r["message"]["content"], list): r["message"]["content"][0]["content"] = "line of a file\n" * 2600
                    f.write(json.dumps(r) + "\n")
        json.dump(s, open(w.dir + "/h/.rusel/state.json", "w"))
        first = w.go()
        a = w.memory()["rss"]
        time.sleep(3)
        w.x_do("mousemove", "100", "268", "click", "1")
        time.sleep(4)
        f = sorted(x[1] for x in w.frames)
        return {"first_ms": round(first), "rss": round(a, 1), "record_mb": round(os.path.getsize(big) / 2**20), "worst": round(f[-1], 1), "top": round(w.memory()["peak"], 1), **w.rest()}

def junk(binary):
    with Load(binary) as w:
        w.go()
        w.ask("junk")
        r = w.watch(1, 60)
        w.ask("die")
        time.sleep(1)
        w.ask("turn", new=False)
        w.watch(2, 20)
        return {**r, **w.rest()}

if __name__ == "__main__":
    b, parts = os.path.abspath(sys.argv[1]), sys.argv[2:] or ["tasks", "flood", "waves", "long", "past", "junk"]
    for p in parts:
        for n in ([1, 4, 8, 16] if p == "tasks" else [None]):
            try: r = tasks(b, n) if n else globals()[p](b)
            except Exception as e: r = {"failed": str(e)}
            print(p, n or "", json.dumps(r), flush=True)
