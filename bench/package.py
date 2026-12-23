#!/usr/bin/env python3
"""Packs the Windows program as Rusel's updater expects it. Usage: package.py v1.2.3 [more files…]
Build first: cargo build --release --target x86_64-pc-windows-gnu. The result is in dist/."""
import glob, os, re, shutil, sys, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BUILT = os.path.join(os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target")), "x86_64-pc-windows-gnu", "release")
HOME = "https://github.com/TrezzyCode/rusel/blob/HEAD/docs/"

def text(path, to):
    """For Notepad: Windows line ends. The guides lose the line that links to the other language."""
    t = open(os.path.join(ROOT, path), encoding="utf-8").read()
    if path.startswith("docs/"):
        t = re.sub(r"^\[[^\]]+\]\(guide[^)]*\)\n\n", "", t, count=1, flags=re.M)
        t = re.sub(r"\]\((?!https?:|#)", "](" + HOME, t)
    open(to, "w", encoding="utf-8", newline="\r\n").write(t)

def main(tag, *more):
    version = re.search(r'^version = "(.*)"', open(os.path.join(ROOT, "Cargo.toml")).read(), re.M)[1]
    if tag != "v" + version: sys.exit("The tag is %s, but Cargo.toml says %s." % (tag, version))
    name = "rusel-%s-windows" % tag
    d = os.path.join(ROOT, "dist", name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    shutil.copy(os.path.join(BUILT, "rusel.exe"), d)
    loader = sorted(glob.glob(os.path.join(BUILT, "build", "webview2-com-sys-*", "out", "x64", "WebView2Loader.dll")), key=os.path.getmtime)
    shutil.copy(loader[-1], d)
    for path, to in [("LICENSE", "LICENSE.txt"), ("NOTICE", "NOTICE.txt"), ("THIRD-PARTY-NOTICES.txt", "THIRD-PARTY-NOTICES.txt"), ("docs/guide.md", "Guide.md"), ("docs/guide.zh-CN.md", "使用说明.md")]:
        text(path, os.path.join(d, to))
    for f in more: shutil.copy(f, d)
    with zipfile.ZipFile(d + ".zip", "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in sorted(os.listdir(d)): z.write(os.path.join(d, f), name + "/" + f)
    print(d + ".zip", os.path.getsize(d + ".zip") // 1024, "KB")

if __name__ == "__main__":
    if len(sys.argv) < 2: sys.exit(__doc__)
    main(*sys.argv[1:])
