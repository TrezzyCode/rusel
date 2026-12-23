#!/usr/bin/env python3
"""Stand-in for Claude Code in the pictures for the README: a made-up person and made-up projects."""
import json, os, sys, time

EN = os.environ.get("FAKE_LANG") == "en"
say = lambda zh, en: en if EN else zh
arg = lambda k: sys.argv[sys.argv.index(k) + 1] if k in sys.argv else None

if sys.argv[1:2] == ["--version"]:
    print("2.1.357 (Claude Code)")
    sys.exit()
if sys.argv[1:3] == ["auth", "status"]:
    print('{"loggedIn": true, "email": "alex@example.com"}')
    sys.exit()
if sys.argv[1:2] == ["plugin"]:
    if os.environ.get("CLAUDE_CONFIG_DIR") or sys.argv[2] != "list":
        other = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake_claude.py")
        os.execv(sys.executable, [sys.executable, other] + sys.argv[1:])
    print(json.dumps({"installed": [], "available": []} if "--available" in sys.argv else []))
    sys.exit()

def out(v):
    sys.stdout.write(json.dumps(v, ensure_ascii=False) + "\n")
    sys.stdout.flush()

def msg(role, content):
    out({"type": role, "parent_tool_use_id": None, "message": {"role": role, "content": content}})

def tell(text):
    msg("assistant", [{"type": "text", "text": text}])

def use(name, inp, result):
    i = "t%d" % time.time_ns()
    msg("assistant", [{"type": "tool_use", "id": i, "name": name, "input": inp}])
    if result is not None:
        msg("user", [{"type": "tool_result", "tool_use_id": i, "content": result}])

def done(read, written):
    out({"type": "result", "subtype": "success", "is_error": False, "result": "", "total_cost_usd": 0.01, "usage": {"input_tokens": 900, "cache_read_input_tokens": read, "output_tokens": written}})

def ask(name, inp):
    msg("assistant", [{"type": "tool_use", "id": "ask", "name": name, "input": inp}])
    out({"type": "control_request", "request_id": "q1", "request": {"subtype": "can_use_tool", "tool_name": name, "input": inp, "permission_suggestions": [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]}})

here = lambda p: os.path.join(os.getcwd(), p)
TRIP = say("""带五岁的孩子，两天一个地方最舒服，别赶路。

| | 上午 | 下午 |
|---|---|---|
| **周六** | 开车，中午到 | 浅滩玩沙，四点后不晒 |
| **周日** | 木栈道走到灯塔 | 早点回，避开堵车 |

- **住哪里**：离沙滩走路十分钟以内，中午能回去睡一觉
- **下雨**：换成海洋馆，周日上午人最少
- **别忘了**：防晒、小铲子、一套干衣服

要我按这个列一张打包清单吗？""", """With a five-year-old, one place for both days works best. No rushing.

| | Morning | Afternoon |
|---|---|---|
| **Saturday** | Drive, arrive by noon | Shallow beach, milder sun after four |
| **Sunday** | Boardwalk to the lighthouse | Leave early, before the traffic |

- **Where to stay**: ten minutes on foot from the beach, so a midday nap is possible
- **If it rains**: the aquarium, quietest on Sunday morning
- **Don't forget**: sunscreen, a small spade, one dry set of clothes

Shall I turn this into a packing list?""")

for line in sys.stdin:
    v = json.loads(line)
    if v["type"] == "control_request":
        kind, body = v["request"]["subtype"], {}
        if kind == "initialize":
            body = {"commands": [], "account": {"email": "alex@example.com"}, "models": [{"value": a, "resolvedModel": r, "displayName": n, "description": d, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]} for a, r, n, d in [
                ("default", "claude-opus-5-6", "Default (recommended)", "Use the default model"), ("opus", "claude-opus-5-6", "Opus", "Opus 5.6"), ("fable", "claude-fable-5-2", "Fable", "Fable 5.2"),
                ("sonnet", "claude-sonnet-5-6", "Sonnet", "Sonnet 5.6"), ("haiku", "claude-haiku-5-5", "Haiku", "Haiku 5.5")]]}
        elif kind == "get_context_usage":
            body = {"totalTokens": 42000, "maxTokens": 200000, "categories": []}
        elif kind == "get_usage":
            body = {"rate_limits": {"five_hour": {"utilization": 34}, "seven_day": {"utilization": 61}}}
        elif kind == "mcp_status":
            body = {"mcpServers": []}
        out({"type": "control_response", "response": {"subtype": "success", "request_id": v["request_id"], "response": body}})
    elif v["type"] == "user":
        text = " ".join(b.get("text", "") for b in v["message"]["content"])
        out({"type": "system", "subtype": "init", "session_id": arg("--resume") or "11111111-2222-4333-8444-%012d" % os.getpid(), "permissionMode": arg("--permission-mode") or "default"})
        if say("大文件", "Large files") in text:
            use("Read", {"file_path": here("src/import.rs")}, "x\n" * 84)
            tell(say("导入时先把整个文件读进内存，所以 2 GB 的文件会卡死。改成逐行读取就好，占用的内存不会随文件变大。", "The import loads the whole file into memory first, so a 2 GB file freezes it. Reading line by line fixes that, and memory no longer grows with the file."))
            ask("Edit", {"file_path": here("src/import.rs"), "old_string": "let text = fs::read_to_string(path)?;\nfor line in text.lines() {\n    self.add(line);\n}", "new_string": "let file = BufReader::new(File::open(path)?);\nfor line in file.lines() {\n    self.add(&line?);\n}"})
        elif say("发布", "Publish") in text:
            ask("Bash", {"command": "git push origin main"})
        elif say("海边", "sea") in text:
            tell(TRIP)
            done(38000, 620)
        else:
            use("Bash", {"command": "cargo test"}, None)
