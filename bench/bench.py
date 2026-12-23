#!/usr/bin/env python3
"""Measures the window process alone (Claude Code is a separate program and is not counted).

  bench.py <rusel binary> [--quick]

Linux: starts the program on private X screens (needs Xvfb and xdotool) and reads /proc.
Memory is in MB (1024*1024 bytes), time in milliseconds.
"""
import json, os, shutil, statistics, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

sys.dont_write_bytecode = True
import fixtures

SIZE = "1160x780x24"

class Window:
    """One program on its own screen, always cleaned up."""
    SETTLE = 6  # the program gives memory back 2 to 3 seconds after the last new character
    def __init__(self, binary, view="code"):
        self.binary, self.view = binary, view

    def __enter__(self):
        self.dir = tempfile.mkdtemp(prefix="rusel-bench-")
        self.x = self.p = None
        try:
            r, w = os.pipe()
            self.x = subprocess.Popen(["Xvfb", "-displayfd", str(w), "-screen", "0", SIZE, "-nolisten", "tcp", "-noreset"], pass_fds=[w], stderr=subprocess.DEVNULL)
            os.close(w)
            with os.fdopen(r) as f:
                n = f.readline().strip()
            if not n:
                raise RuntimeError("Xvfb did not start")
            self.project = fixtures.home(self.dir + "/h", self.view)
            self.env = fixtures.env(self.dir + "/h")
            self.log = self.dir + "/turns"
            self.env.update(DISPLAY=":" + n, BENCH_LOG=self.log, RUSEL_TIMING="1")
            return self
        except BaseException:
            self.__exit__()
            raise

    def __exit__(self, *_):
        for p in (self.p, self.x):
            if p and p.poll() is None:
                p.terminate()
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
        shutil.rmtree(self.dir, ignore_errors=True)

    def start(self):
        """Milliseconds from starting the process until its first picture is on screen."""
        t = time.perf_counter()
        self.p = subprocess.Popen([self.binary], env=self.env, cwd=self.project, stderr=subprocess.PIPE, text=True)
        said = []
        for line in self.p.stderr:
            if line.startswith("first-frame"):
                return (time.perf_counter() - t) * 1000
            said.append(line.strip())
        raise RuntimeError("no first picture, exit code %s: %s" % (self.p.wait(), " ".join(said[-3:])))

    def stop(self):
        self.p.terminate()
        self.p.wait(5)

    def ready(self):
        """Signed in and showing the conversation, with the keyboard in the message box."""
        time.sleep(1.5)
        w = self.x_do("search", "--name", "Rusel").split()[-1]
        self.x_do("windowfocus", w)
        time.sleep(0.3)

    def x_do(self, *a):
        return subprocess.run(["xdotool", *a], env=self.env, capture_output=True, text=True, check=True, timeout=30).stdout

    def type(self, t, enter=False):
        self.x_do("type", "--delay", "30", t)
        if enter:
            time.sleep(0.15)
            self.x_do("key", "Return")

    def turns(self, n, limit=40):
        end = time.time() + limit
        while time.time() < end:
            if os.path.exists(self.log) and len(open(self.log).readlines()) >= n:
                time.sleep(self.SETTLE)
                return
            time.sleep(0.05)
        raise RuntimeError("after %d s, answer %d was not finished" % (limit, n))

    def memory(self):
        pid = self.p.pid
        v = {}
        for l in open("/proc/%d/smaps_rollup" % pid):
            k = l.split()
            if k[0] in ("Rss:", "Pss:", "Private_Dirty:"):
                v[k[0][:-1].lower()] = int(k[1]) / 1024
        for l in open("/proc/%d/status" % pid):
            if l.startswith("VmHWM:"):
                v["peak"] = int(l.split()[1]) / 1024
        return v

    def cpu(self):
        t = open("/proc/%d/stat" % self.p.pid).read().rsplit(")", 1)[1].split()
        return (int(t[11]) + int(t[12])) * 1000 / os.sysconf("SC_CLK_TCK")

def idle(binary, secs):
    with Window(binary) as w:
        w.start()
        w.ready()
        time.sleep(max(0, secs - 11.8))
        c = w.cpu()
        time.sleep(10)
        return {**w.memory(), "cpu": w.cpu() - c}

def index(binary):
    with Window(binary) as w:
        w.start()
        w.ready()
        w.type("@service_00")
        time.sleep(w.SETTLE)
        return w.memory()

def chat(binary, turns=8):
    with Window(binary) as w:
        w.start()
        w.ready()
        for i in range(turns):
            w.type("turn", enter=True)
            w.turns(i + 1)
        return {**w.memory(), "cpu": w.cpu()}

def long(binary):
    with Window(binary) as w:
        w.start()
        w.ready()
        w.type("long", enter=True)
        w.turns(1)
        return w.memory()

def start_time(binary, runs):
    with Window(binary) as w:
        all = []
        for i in range(runs + 1):
            all.append(w.start())
            w.stop()
        return statistics.median(all[1:])  # the first run fills the file cache

def measure(binary, idle_secs=30, repeat=2, starts=15):
    """Every number is a median, so one odd run does not decide a round."""
    binary = os.path.abspath(binary)
    # Pages of a file that was just linked and not yet written to disk count as "private dirty".
    with open(binary, "rb") as f:
        os.fsync(f.fileno())
    start = start_time(binary, starts)  # alone, because the machine must be quiet
    # PSS splits shared pages between running copies, so the idle window is also measured alone.
    got = {"idle": [idle(binary, idle_secs)]}
    jobs = [j for j in (("index", lambda: index(binary)), ("chat", lambda: chat(binary)), ("long", lambda: long(binary))) for _ in range(repeat)]
    with ThreadPoolExecutor(max(1, min(4, os.cpu_count() or 1))) as p:
        for name, v in p.map(lambda j: (j[0], j[1]()), jobs):
            got.setdefault(name, []).append(v)
    med = {n: {k: statistics.median(x[k] for x in v) for k in v[0]} for n, v in got.items()}
    m = {"idle_rss": med["idle"]["rss"], "idle_pss": med["idle"]["pss"], "idle_private": med["idle"]["private_dirty"],
         "index_rss": med["index"]["rss"], "chat_rss": med["chat"]["rss"], "long_rss": med["long"]["rss"],
         "peak_rss": max(v["peak"] for v in med.values()), "binary": os.path.getsize(binary) / 2**20,
         "start_ms": start, "idle_cpu_ms": med["idle"]["cpu"], "chat_cpu_ms": med["chat"]["cpu"]}
    return {k: round(v, 2) for k, v in m.items()}, med

if __name__ == "__main__":
    quick = "--quick" in sys.argv
    m, med = measure(sys.argv[1], *((12, 1, 7) if quick else ()))
    print(json.dumps({"metrics": m, "scenes": med}, ensure_ascii=False, indent=1))
