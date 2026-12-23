#!/usr/bin/env python3
"""Draws the pictures in the README from the real interface. Usage: pictures.py <test binary> <out folder>. Needs Pillow."""
import glob, json, os, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

sys.dont_write_bytecode = True
import fixtures

def home(root, lang):
    say = lambda zh, en: zh if lang == "zh" else en
    folders = [os.path.join(root, n) for n in ("notebook", "weather-map")]
    talks = {folders[0]: [say("修复登录超时", "Fix the login timeout"), say("给设置页加搜索", "Add search to the settings")], folders[1]: [say("更新依赖版本", "Update the dependencies"), say("改用新的地图图层", "Switch to the new map layers")]}
    now = time.time()
    for k, (d, titles) in enumerate(talks.items()):
        os.makedirs(os.path.join(d, "src"))
        open(os.path.join(d, "src", "import.rs"), "w").write("fn main() {}\n")
        h = os.path.join(root, ".claude", "projects", re.sub(r"[^A-Za-z0-9]", "-", d))
        os.makedirs(h)
        for i, t in enumerate(titles):
            f = os.path.join(h, "aaaaaaaa-bbbb-4ccc-8ddd-0000000000%d%d.jsonl" % (k, i))
            open(f, "w").write(json.dumps({"type": "summary", "summary": t}) + "\n" + json.dumps({"type": "user", "message": {"role": "user", "content": t}}) + "\n")
            os.utime(f, (now - (i + 1) * (k + 1) * 90000,) * 2)
    os.makedirs(os.path.join(root, ".rusel"))
    lines = [("OpenAI", "https://api.openai.com/v1", ["gpt-5.5"], 412), ("DeepSeek", "https://api.deepseek.com/anthropic", ["deepseek-v4-pro", "deepseek-v4-flash"], 236), (say("本机的 Ollama", "Ollama on this computer"), "http://127.0.0.1:11434", ["qwen3-coder"], 38)]
    json.dump({"lang": lang, "folders": folders, "dark": True, "code_view": True, "rust_chat": True, "mode": "default", "asked_memory": True, "seen": "99.0.0", "asked_setup": True,
               "lines": [{"id": "line-%d" % (i + 1), "name": n, "url": u, "models": m, "ok": True, "ms": ms} for i, (n, u, m, ms) in enumerate(lines)]}, open(os.path.join(root, ".rusel", "state.json"), "w"))
    fixtures.shelves(os.path.join(root, "repos", "example"), say)

def draw(binary, out, lang):
    from PIL import Image
    with tempfile.TemporaryDirectory(prefix="rusel-") as d:
        root = os.path.join(d, "alex")
        home(root, lang)
        e = fixtures.env(root, lang)
        e.update(RUSEL_CLAUDE=os.path.join(fixtures.HERE, "fake_show.py"), RUSEL_PICTURES=os.path.join(d, "out"))
        os.makedirs(e["RUSEL_PICTURES"])
        subprocess.run([binary, "--exact", "ui_check::pictures_for_the_readme", "--nocapture"], env=e, check=True, timeout=110)
        for f in sorted(glob.glob(e["RUSEL_PICTURES"] + "/*.png")):
            name = os.path.basename(f)[:-4] + ("" if lang == "en" else "-zh") + ".webp"
            Image.open(f).convert("RGB").save(os.path.join(out, name), quality=88, method=6)
            print(name, os.path.getsize(os.path.join(out, name)) // 1024, "KB")

if __name__ == "__main__":
    with ThreadPoolExecutor(2) as p:
        list(p.map(lambda lang: draw(os.path.abspath(sys.argv[1]), sys.argv[2], lang), ("en", "zh")))
