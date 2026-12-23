#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt: what is inside the Windows program and under which terms.
With --check it only says whether the file is up to date."""
import glob, json, os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = os.path.join(ROOT, "THIRD-PARTY-NOTICES.txt")
TARGET = "x86_64-pc-windows-gnu"
LINE = "=" * 78

def cargo(*a):
    return subprocess.run(["cargo", *a, "--locked"], cwd=ROOT, capture_output=True, text=True, check=True).stdout

def own(name):
    return open(os.path.join(HERE, "licences", name)).read().strip()

def clean(path):
    t = open(path, encoding="utf-8", errors="replace").read()
    return "\n".join(l.rstrip() for l in t.splitlines()).strip()

def terms(p):
    """The licence texts a package brings; under a choice, the MIT one."""
    d = os.path.dirname(p["manifest_path"])
    found = sorted(f for f in glob.glob(d + "/*") if os.path.isfile(f) and re.match(r"(licen[cs]e|copying|unlicense|notice|copyright)", os.path.basename(f), re.I))
    mit = [f for f in found if "mit" in os.path.basename(f).lower()]
    if mit and " AND " not in p["license"]: found = mit
    if found: return [clean(f) for f in found]
    who = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]) or "the %s developers" % p["name"]
    if "MIT" in p["license"]: return ["Copyright (c) %s\n\n%s" % (who, own("mit.txt"))]
    if p["license"] == "BSL-1.0": return ["Copyright (c) %s\n\n%s" % (who, own("boost.txt"))]
    sys.exit("no licence text for %s (%s)" % (p["name"], p["license"]))

def notices():
    used = {tuple(l.split()[:2]) for l in cargo("tree", "--target", TARGET, "-e", "normal", "--prefix", "none", "--no-dedupe").splitlines() if l.strip()}
    all = [p for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"] if p["source"] and (p["name"], "v" + p["version"]) in used]
    groups = {}
    for p in sorted(all, key=lambda p: (p["name"], p["version"])):
        for t in terms(p):
            groups.setdefault(re.sub(r"\s+", " ", t), (t, []))[1].append("%s %s (%s)" % (p["name"], p["version"], p["license"]))
        if p["name"] == "epaint_default_fonts":
            f = os.path.join(os.path.dirname(p["manifest_path"]), "fonts")
            fonts = [("Hack", "Hack-Regular.txt"), ("Noto Emoji (SIL Open Font License 1.1)", "OFL.txt"), ("emoji-icon-font", "emoji-icon-font-mit-license.txt")]
            fonts = [("Font: " + n, clean(os.path.join(f, x))) for n, x in fonts]
    other = [("WebView2Loader.dll, Microsoft Edge WebView2 SDK", own("webview2.txt")), ("mingw-w64 runtime", own("mingw-w64.txt"))]
    parts = ["Rusel contains the work of other people. These are their notices.\nRusel itself: see LICENSE and NOTICE.\n\nThe Rust standard library is part of it too, under MIT or Apache-2.0:\nhttps://github.com/rust-lang/rust/blob/master/COPYRIGHT"]
    parts += ["%s\n\n%s" % x for x in fonts + other]
    parts += ["\n".join(names) + "\n\n" + t for t, names in groups.values()]
    return ("\n\n%s\n\n" % LINE).join(parts) + "\n", len(all)

if __name__ == "__main__":
    t, n = notices()
    if "--check" in sys.argv:
        sys.exit(None if os.path.exists(OUT) and open(OUT).read() == t else "THIRD-PARTY-NOTICES.txt is out of date, run bench/notices.py")
    open(OUT, "w").write(t)
    print("%d packages, %d KB" % (n, len(t) // 1024))
