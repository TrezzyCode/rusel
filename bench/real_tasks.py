#!/usr/bin/env python3
"""The real Claude Code many times at once: writes a program, runs its tests, sees them fail, fixes it, runs them again.
Only the model is a stand-in. Usage: real_tasks.py <test binary> <claude> [how many…]. Memory in MB."""
import http.server, json, os, re, shutil, subprocess, sys, tempfile, threading, time

sys.dont_write_bytecode = True
import fixtures

LINES = 400  # the size of each program
def steps(k, root):
    d = "%s/task%d" % (root, k)
    code = "\n".join("def step_%d(x):\n    return x + %d\n" % (i, i) for i in range(LINES)) + "\n\ndef total(x):\n    return sum(f(x) for n, f in globals().items() if n.startswith('step_')) + 1  # wrong\n"
    test = "import unittest, app\n\nclass T(unittest.TestCase):\n    def test_total(self):\n        self.assertEqual(app.total(%d), %d)\n    def test_steps(self):\n        for i in range(%d): self.assertEqual(getattr(app, 'step_%%d' %% i)(1), 1 + i)\n\nunittest.main()\n" % (k, sum(k + i for i in range(LINES)), LINES)
    run = "cd %s && python3 test_app.py 2>&1 | tail -5; seq 1 3000" % d
    return [("Write", {"file_path": d + "/app.py", "content": code}), ("Write", {"file_path": d + "/test_app.py", "content": test}), ("Bash", {"command": run, "description": "Run the tests"}),
            ("Read", {"file_path": d + "/app.py"}), ("Edit", {"file_path": d + "/app.py", "old_string": " + 1  # wrong", "new_string": ""}), ("Bash", {"command": run, "description": "Run the tests again"}),
            ("Write", {"file_path": d + "/README.md", "content": "# Task %d\n\n%s" % (k, "What it does.\n" * 200)})]

class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    def handle_error(self, *a): pass  # Claude Code hung up

class Model(http.server.BaseHTTPRequestHandler):
    root, seen, protocol_version = "", {}, "HTTP/1.1"
    def log_message(self, *a): pass
    def answer(self, kind, b):
        self.send_response(200)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def do_GET(self): self.answer("application/json", b'{"data":[]}')
    def do_POST(self):
        b = json.loads(self.rfile.read(int(self.headers["content-length"])))
        if "count_tokens" in self.path: return self.answer("application/json", b'{"input_tokens":10}')
        m = re.search(r"TASK(\d+) write", json.dumps(b["messages"]))
        k, results = int(m[1]) if m else 0, sum(x.get("type") == "tool_result" for m in b["messages"] if isinstance(m["content"], list) for x in m["content"])
        all = steps(k, self.root)
        tool = all[results] if m and b.get("tools") and results < len(all) else None
        text = ("TASK%d step %d. " % (k, results) + "The order of the parts matters here, so this goes first. " * 25) if tool else "TASK%d finished, all tests pass." % k
        out = [("message_start", {"message": {"id": "msg_%d" % time.time_ns(), "type": "message", "role": "assistant", "model": b["model"], "content": [], "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 1000, "cache_read_input_tokens": 9000 * results, "output_tokens": 1}}}), ("content_block_start", {"index": 0, "content_block": {"type": "text", "text": ""}})]
        out += [("content_block_delta", {"index": 0, "delta": {"type": "text_delta", "text": text[i:i + 14]}}) for i in range(0, len(text), 14)] + [("content_block_stop", {"index": 0})]
        if tool:
            j = json.dumps(tool[1])
            out += [("content_block_start", {"index": 1, "content_block": {"type": "tool_use", "id": "toolu_%d" % time.time_ns(), "name": tool[0], "input": {}}})]
            out += [("content_block_delta", {"index": 1, "delta": {"type": "input_json_delta", "partial_json": j[i:i + 300]}}) for i in range(0, len(j), 300)] + [("content_block_stop", {"index": 1})]
        out += [("message_delta", {"delta": {"stop_reason": "tool_use" if tool else "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 500}}), ("message_stop", {})]
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        try: self.tell(out)
        except OSError: pass  # Claude Code no longer wants it
        self.close_connection = True
    def tell(self, out):
        for n, v in out:
            self.wfile.write(("event: %s\ndata: %s\n\n" % (n, json.dumps({"type": n, **v}))).encode())
            self.wfile.flush()
            time.sleep(0.012)

def memory(pid):
    """This process alone, then everything it started; PSS, which counts shared pages once."""
    kids = {}
    for p in filter(str.isdigit, os.listdir("/proc")):
        try: kids.setdefault(int(open("/proc/%s/stat" % p).read().rsplit(")", 1)[1].split()[1]), []).append(int(p))
        except OSError: pass
    def pss(p):
        try: return int(re.search(r"Pss:\s+(\d+)", open("/proc/%d/smaps_rollup" % p).read())[1]) / 1024
        except (OSError, TypeError): return 0
    def below(p): return [x for c in kids.get(p, []) for x in [c, *below(c)]]
    return pss(pid), sum(map(pss, below(pid)))

def main(binary, claude, n):
    with tempfile.TemporaryDirectory(prefix="rusel-real-") as d:
        fixtures.home(d + "/h", "code")
        os.makedirs(d + "/h/Documents")
        srv = Server(("127.0.0.1", 0), Model)
        Model.root = d + "/h/Documents/Rusel/Code"
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        e = fixtures.env(d + "/h")
        for k in ("BUN_OPTIONS", "BUN_FEATURE_FLAG_DISABLE_STANDALONE_MADVISE"): e.pop(k, None)  # as on a user's computer
        e.update(RUSEL_TASKS=str(n), RUSEL_CLAUDE=claude, ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % srv.server_port, ANTHROPIC_API_KEY="x", NO_PROXY="127.0.0.1", no_proxy="127.0.0.1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", IS_SANDBOX="1", RUSEL_UI_OUT=d)
        p = subprocess.Popen([binary, "--exact", "ui_check::real_tasks_at_once", "--nocapture"], env=e, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        said, top = [], (0, 0)
        r = threading.Thread(target=lambda: said.append(p.stdout.read()))
        r.start()
        while p.poll() is None:
            m = memory(p.pid)
            top = max(top[0], m[0]), max(top[1], m[1])
            time.sleep(0.4)
        r.join()
        good = 0
        for k in range(1, n + 1):
            t = subprocess.run([sys.executable, "test_app.py"], cwd="%s/task%d" % (Model.root, k), capture_output=True, text=True) if os.path.isdir("%s/task%d" % (Model.root, k)) else None
            good += t is not None and t.returncode == 0
        line = next((l for l in said[0].splitlines() if l.startswith("tasks ")), said[0][-1500:])
        print(line, "| programs that pass their tests: %d of %d | window %.0f MB, all Claude Code together %.0f MB" % (good, n, *top), "| ok" if p.returncode == 0 else "| FAILED " + said[0][-800:], flush=True)

if __name__ == "__main__":
    for n in sys.argv[3:] or ["1", "4", "8"]: main(os.path.abspath(sys.argv[1]), sys.argv[2], int(n))
