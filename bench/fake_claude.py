#!/usr/bin/env python3
"""Stand-in for Claude Code with fixed answers, so every round measures the same work.
It speaks the same JSON lines and is only used by the checks; the shipped program runs the real one."""
import json, os, shutil, sys, time, uuid

if sys.argv[1:2] == ["--version"]:
    print("2.1.355 (Claude Code)")
    sys.exit()
# An account added in Rusel has a folder of its own; signing in leaves a file there.
OWN = os.path.join(os.environ.get("CLAUDE_CONFIG_DIR", ""), "signed-in") if "accounts" in os.environ.get("CLAUDE_CONFIG_DIR", "") else ""
if sys.argv[1:2] == ["auth"]:
    if sys.argv[2] == "login" and OWN:
        print("Open https://claude.ai/oauth/authorize?code=true", flush=True)
        time.sleep(0.5)
        open(OWN, "w").write(os.environ.get("FAKE_EMAIL", "work@example.com"))
    elif sys.argv[2] == "logout" and OWN:
        os.remove(OWN)
    elif sys.argv[2] == "status":
        who = "me@example.com" if not OWN else open(OWN).read() if os.path.exists(OWN) else ""
        print(json.dumps({"loggedIn": bool(who), "email": who}))
    sys.exit()

if sys.argv[1:2] == ["plugin"]:
    # Keeps what is installed in the settings folder it is given.
    en, a = os.environ.get("FAKE_LANG") == "en", sys.argv[2:]
    base = os.path.join(os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.environ["HOME"], ".claude"), "plugins")
    os.makedirs(base, exist_ok=True)
    p = os.path.join(base, "fake.json")
    have = json.load(open(p)) if os.path.exists(p) else {} if os.environ.get("CLAUDE_CONFIG_DIR") else {"notes@shop": [True, base]}
    known = [("notes", "Takes notes" if en else "记笔记"), ("frontend-design", "Guidance for distinctive, intentional visual design when building new UI or reshaping an existing one, with a description that runs on"), ("playwright", "Browser automation and end-to-end testing"), ("broken", "Never installs")]
    known += [("a-plugin-with-a-rather-long-name-%d" % i, "Number %d" % i) for i in range(60)]
    if a[0] == "list":
        mine = [{"id": k, "version": "1.2.0", "scope": "user", "enabled": v[0], "installPath": v[1]} for k, v in have.items()]
        print(json.dumps({"installed": mine, "available": [{"pluginId": n + "@shop", "name": n, "description": d, "marketplaceName": "shop", "source": {"source": "url", "url": "https://github.com/example/%s.git" % n}} for n, d in known]} if "--available" in a else mine))
        sys.exit()
    if a[1].startswith("broken"):
        print(json.dumps({"command": a[0], "outcome": "failed", "message": "Failed to clone repository: ", "failureCode": "error_unknown"}))
        sys.exit(1)
    if a[0] == "install":
        # From a repository its own files, else a few made up ones.
        name = a[1].split("@")[0]
        full, to = (a[1] if "@" in a[1] else name + "@kit"), os.path.join(base, "cache", name)
        shutil.rmtree(to, ignore_errors=True)
        if "--marketplace" in a:
            m = a[a.index("--marketplace") + 1]
            shutil.copytree(os.path.join(m.replace("https://github.com", os.environ["RUSEL_REPOS"].replace("file://", "")), "plugins", name), to)
        else:
            os.makedirs(os.path.join(to, "skills", name))
            open(os.path.join(to, "skills", name, "SKILL.md"), "w").write("---\nname: %s\n---\nHi" % name)
            if name == "playwright":
                open(os.path.join(to, ".mcp.json"), "w").write("{}")
        have[full] = [True, to]
    elif a[0] == "uninstall": have.pop(a[1])
    else: have[a[1]][0] = a[0] == "enable"
    json.dump(have, open(p, "w"))
    print(json.dumps({"command": a[0], "outcome": "ok", "pluginId": full if a[0] == "install" else a[1], "message": "ok"}))
    sys.exit()

REPLY = """可以，**三天两夜**比较从容，按“城市、海边、慢下来”来排：

| 天 | 上午 | 下午 | 晚上 |
|---|---|---|---|
| 第一天 | 老城步行 | 博物馆 | 夜市 |
| 第二天 | 坐船出海 | 海边骑行 | 看日落 |

```rust
fn plan(days: u32) -> Vec<&'static str> {
    (0..days).map(|d| if d % 2 == 0 { "城市" } else { "海边" }).collect()
}
```

几个小建议：

- **行李**：带一件薄外套，见 `packing.md`
- **订票**：船票提前一天买，[时刻表](https://example.com/very/long/path)
- 很长的英文 aVeryLongIdentifierThatKeepsGoingAndGoingWithoutAnySpacesInItToSeeWhetherTheLineWrapsInsideTheColumnOrRunsOut

你更想多留时间给海边，还是给城市？"""

EN = os.environ.get("FAKE_LANG") == "en"
if EN:
    REPLY = """Yes. **Three days and two nights** is a relaxed pace. I'd go from the city to the coast, then slow down:

| Day | Morning | Afternoon | Evening |
|---|---|---|---|
| One | Old town on foot | Museum | Night market |
| Two | Boat trip | Ride along the coast | Sunset |

```rust
fn plan(days: u32) -> Vec<&'static str> {
    (0..days).map(|d| if d % 2 == 0 { "city" } else { "coast" }).collect()
}
```

A few tips:

- **Packing**: bring a light jacket, see `packing.md`
- **Tickets**: buy the boat ticket a day ahead, [timetable](https://example.com/very/long/path)
- One very long word aVeryLongIdentifierThatKeepsGoingAndGoingWithoutAnySpacesInItToSeeWhetherTheLineWrapsInsideTheColumnOrRunsOut

Would you rather have more time on the coast, or in the city?"""

def arg(k):
    return sys.argv[sys.argv.index(k) + 1] if k in sys.argv else None

SID = (None if "--fork-session" in sys.argv else arg("--resume")) or "11111111-2222-4333-8444-%012d" % os.getpid()

def out(v):
    sys.stdout.write(json.dumps(v, ensure_ascii=False) + "\n")
    sys.stdout.flush()

def msg(role, content):
    out({"type": role, "uuid": str(uuid.uuid4()), "parent_tool_use_id": None, "message": {"role": role, "content": content}})

def stream(text, step=24, wait=0.004):
    for i in range(0, len(text), step):
        out({"type": "stream_event", "parent_tool_use_id": None, "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text[i:i + step]}}})
        time.sleep(wait)
    msg("assistant", [{"type": "text", "text": text}])

def use(name, inp, result):
    i = "t%d" % time.time_ns()
    msg("assistant", [{"type": "tool_use", "id": i, "name": name, "input": inp}])
    msg("user", [{"type": "tool_result", "tool_use_id": i, "content": result() if callable(result) else result}])

def done(note="ok"):
    out({"type": "result", "subtype": "success", "is_error": False, "result": "", "total_cost_usd": 0.01, "usage": {"input_tokens": 1800, "cache_read_input_tokens": 2490000, "output_tokens": 8200}})
    if os.environ.get("BENCH_LOG"):
        with open(os.environ["BENCH_LOG"], "a") as f:
            f.write(note + "\n")

def glyphs(n):
    """Different characters every turn, as in a real conversation."""
    return "".join(chr(0x4E00 + (n * 150 + i) * 7 % 20000) for i in range(150))

def storm(rounds, mark=0, pace=3):
    """A hard task: thinking, long texts, big files, changes, commands and a helper, as fast as a quick model gives them."""
    word = "S%d" % mark
    for k in range(rounds):
        for i in range(12):
            out({"type": "stream_event", "parent_tool_use_id": None, "event": {"type": "content_block_delta", "delta": {"type": "thinking_delta", "thinking": "%s so the parser has to keep the order of block %d. " % (word, i)}}})
            time.sleep(pace / 1000)
        stream("### %s round %d\n\n" % (word, k) + REPLY + "\n\n" + glyphs((k + mark * 7) % 20), 12, pace / 1000)
        use("Read", {"file_path": "/x/%s/file_%d.rs" % (word, k)}, "\n".join("%5d  fn part_%d() -> u32 { %d } // %s" % (i, i, i * k, word) for i in range(1200)))
        use("Edit", {"file_path": "/x/%s/file_%d.rs" % (word, k), "old_string": "\n".join("let a%d = %d;" % (i, i) for i in range(60)), "new_string": "\n".join("let b%d = %d; // %s" % (i, i, word) for i in range(80))}, "ok")
        use("Bash", {"command": "cargo test --workspace # %s %d" % (word, k)}, "\n".join("test %s::case_%d ... ok" % (word, i) for i in range(700)))
        use("TodoWrite", {"todos": [{"content": "%s step %d" % (word, i), "status": "completed" if i < k % 9 else "pending", "activeForm": "x"} for i in range(9)]}, "ok")

def junk():
    """What a broken or future Claude Code might print. Nothing of it may stop the window."""
    w = sys.stdout.buffer
    w.write(b"not json\n\x00\xff\xfe\n{\"type\":\n[]\nnull\n12\n{}\n" + b"{\"type\":\"later-version\",\"x\":[[[[]]]]}\n" + b"[" * 5000 + b"\n")
    w.flush()
    for v in ({"type": "assistant"}, {"type": "assistant", "message": None}, {"type": "assistant", "message": {"content": "x"}}, {"type": "user", "message": {"content": [{"type": "tool_result"}]}}, {"type": "stream_event"},
              {"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": 5}}}, {"type": "control_response"}, {"type": "control_request", "request_id": 7}, {"type": "system"}):
        out(v)
    use("Read", {"file_path": "x"}, "y" * 30_000_000)
    use("Bash", {"command": "x" * 200_000}, "\u202e\u0000\x1b[31m" + "\U0001F469\u200d\U0001F4BB" * 3000)
    stream("w" * 60_000 + "\n" + "|a" * 4000 + "\n" + "> " * 3000 + "\n" + "**" * 3000 + "\n```" + "\n- " * 2000, 4000, 0)

turns = 0
waiting = None  # an ask, by request id
for line in sys.stdin:
    v = json.loads(line)
    if v["type"] == "control_request":
        kind, body = v["request"]["subtype"], {}
        if kind == "initialize":
            body = {"commands": [{"name": n, "description": d, "argumentHint": "", "builtin": b} for n, d, b in [("compact", "Shrink the context" if EN else "压缩上下文", True), ("weekly-report", "Writes the weekly report" if EN else "把一周的工作写成周报", False), ("frontend-design:frontend-design", "(frontend-design) Guidance for distinctive, intentional visual design when building new UI", False), ("review", "Review changes" if EN else "检查改动", True), ("init", "Write CLAUDE.md" if EN else "生成 CLAUDE.md", True)]],
                    "models": [{"value": v, "resolvedModel": r, "displayName": n, "description": d, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]} for v, r, n, d in [
                        ("default", "claude-opus-5-6", "Default (recommended)", "Use the default model"), ("opus", "claude-opus-5-6", "Opus", "Opus 5.6 · For complex work"),
                        ("fable", "claude-fable-5-2", "Fable", "Fable 5.2 · For your toughest challenges"), ("sonnet", "claude-sonnet-5-6", "Sonnet", "Sonnet 5.6 · Most efficient"),
                        ("haiku", "claude-haiku-5-5", "Haiku", "Haiku 5.5 · Fastest")]],
                    "account": {"email": "me@example.com"}}
        elif kind == "get_context_usage":
            body = {"totalTokens": 42000, "maxTokens": 200000, "categories": []}
        elif kind == "get_usage":
            body = {"rate_limits": {"five_hour": {"utilization": 8 if OWN else 34, "resets_at": "2026-12-23T16:10:00.000Z"}, "seven_day": {"utilization": 15 if OWN else 61, "resets_at": 1798106400}, "seven_day_opus": {"utilization": 12, "resets_at": None}}}
        elif kind == "rewind_files":
            made = os.path.join(os.getcwd(), "made-by-check.txt")
            body = {"canRewind": True}
            if v["request"].get("dry_run"):
                body["filesChanged"] = [made] if os.path.exists(made) else []
            else:
                os.remove(made)
        elif kind == "mcp_status":
            body = {"mcpServers": [{"name": "GitHub", "status": "connected"}, {"name": "Slack", "status": "needs-auth"}, {"name": "Local database" if EN else "本地数据库", "status": "failed"}]}
        out({"type": "control_response", "response": {"subtype": "success", "request_id": v["request_id"], "response": body}})
        if kind == "interrupt":
            waiting = None
            out({"type": "result", "subtype": "error_during_execution", "is_error": True, "terminal_reason": "aborted_streaming"})
    elif v["type"] == "control_response" and waiting:
        waiting, ok = None, v["response"]["response"].get("behavior") == "allow"
        if ok:
            open("made-by-check.txt", "w").write("hello\n")
        msg("user", [{"type": "tool_result", "tool_use_id": "ask", "content": "ok" if ok else "declined", "is_error": not ok}])
        done("ask")
    elif v["type"] == "user":
        text = " ".join(b.get("text", "") for b in v["message"]["content"]).strip()
        out({"type": "system", "subtype": "init", "session_id": SID, "permissionMode": arg("--permission-mode") or "default"})
        turns += 1
        if "dead" in os.environ.get("ANTHROPIC_BASE_URL", ""):
            if text == "half":
                stream("先说一半")
            msg("assistant", [{"type": "text", "text": "API Error: 503"}])
            out({"type": "result", "subtype": "success", "is_error": True, "result": "API Error: 503", "terminal_reason": "api_error", "api_error_status": 503})
        elif text == "who":
            names = ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"]
            stream("style=%s %s" % (json.loads(arg("--settings") or "{}").get("outputStyle"), " ".join("%s=%s" % (n[10:], os.environ.get(n)) for n in names)))
            done("who")
        elif text == "account":
            stream("account=%s" % (open(OWN).read() if OWN else "main"))
            done("account")
        elif text == "tools":
            stream("mcp=%s model=%s headers=%s" % (arg("--mcp-config"), os.environ.get("ANTHROPIC_MODEL"), os.environ.get("ANTHROPIC_CUSTOM_HEADERS")))
            done("tools")
        elif text == "where":
            stream("resume=%s at=%s fork=%s" % (arg("--resume"), arg("--resume-session-at"), "--fork-session" in sys.argv))
            done("where")
        elif text == "ask":
            inp = {"file_path": os.path.join(os.getcwd(), "made-by-check.txt"), "content": "hello\n"}
            msg("assistant", [{"type": "tool_use", "id": "ask", "name": "Write", "input": inp}])
            waiting = "q1"
            out({"type": "control_request", "request_id": "q1", "request": {"subtype": "can_use_tool", "tool_name": "Write", "input": inp,
                 "permission_suggestions": [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]}})
        elif text == "run":
            use("Bash", {"command": "echo ran-ok"}, lambda: os.popen("echo ran-ok").read())
            done("run")
        elif text == "wait":
            stream("Let me look at the folders first, " if EN else "先看一下目录结构，")
        elif text.startswith("storm"):
            storm(*[int(n) for n in text.split()[1:]])
            done(text)
        elif text == "junk":
            junk()
            done("junk")
        elif text == "die":
            stream("half an answer")
            sys.stderr.write("out of memory\n")
            os._exit(3)
        elif text == "long":
            use("Read", {"file_path": "long.txt"}, "\n".join("%6d  let value_%d = compute(%d); // 第 %d 行" % (i, i, i * 7, i) for i in range(20000)))
            stream("整个文件如下：\n\n```rust\n" + "\n".join("let value_%d = compute(%d, \"说明 %d\");" % (i, i * 7, i) for i in range(3000)) + "\n```\n\n看完了。", 600, 0.002)
            done("long")
        else:
            use("Read", {"file_path": os.path.join(os.getcwd(), "src/service_0007.rs")}, "fn main() {}\n" * 40)
            stream(REPLY if EN else REPLY + "\n\n" + glyphs(turns))
            done("turn")
