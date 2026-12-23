#!/usr/bin/env python3
"""Compare the idle memory and the start time of two desktop programs (Linux, X11).

    python3 bench/compare.py memory [--seconds 60] -- /path/to/program [arguments]
    python3 bench/compare.py start -- /path/to/program [arguments]

Run one program at a time. Each run gets its own virtual screen and an empty home folder,
or with --home a copy of the folder given, to start with certain settings.
memory: PSS and resident memory of the program and every process it started, every 2 seconds.
start:  records the screen at 30 frames per second. The background turns green right before the
        launch; the result is the time until the first and until the complete picture.
Needs Xvfb, and for start also ffmpeg, libX11 and Pillow. Chromium-based programs refuse to run as root.
"""
import argparse, ctypes as C, os, shutil, signal, subprocess, sys, tempfile, time

W, H, FPS = 1280, 860, 30


def screen():
    r, w = os.pipe()
    x = subprocess.Popen(["Xvfb", "-displayfd", str(w), "-screen", "0", f"{W}x{H}x24", "-nolisten", "tcp"], pass_fds=[w], stderr=subprocess.DEVNULL)
    os.close(w)
    with os.fdopen(r) as f:
        return x, ":" + f.readline().strip()


def tree(pid):
    kids = {}
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            with open(f"/proc/{p}/stat") as f:
                kids.setdefault(int(f.read().rsplit(")", 1)[1].split()[1]), []).append(int(p))
        except OSError:
            pass  # ended while we were looking
    found, todo = [], [pid]
    while todo:
        found.append(todo.pop())
        todo += kids.get(found[-1], [])
    return found


def memory(pid):
    n = rss = pss = 0
    for p in tree(pid):
        try:
            with open(f"/proc/{p}/smaps_rollup") as f:
                v = {l.split(":")[0]: int(l.split()[1]) for l in f if l.startswith(("Rss:", "Pss:"))}
        except OSError:
            continue
        if v:
            n, rss, pss = n + 1, rss + v["Rss"] / 1024, pss + v["Pss"] / 1024
    return n, pss, rss


def stop(pid):
    for s in (signal.SIGTERM, signal.SIGKILL):
        for p in reversed(tree(pid)):
            try:
                os.kill(p, s)
            except ProcessLookupError:
                pass
        time.sleep(1)


def green(display):
    """Keeps the connection open, or the server would reset the background."""
    x = C.CDLL("libX11.so.6")
    P, U = C.c_void_p, C.c_ulong
    x.XOpenDisplay.restype, x.XDefaultRootWindow.restype = P, U
    x.XDefaultRootWindow.argtypes, x.XSetWindowBackground.argtypes = [P], [P, U, U]
    x.XClearWindow.argtypes, x.XSync.argtypes = [P, U], [P, C.c_int]
    d = x.XOpenDisplay(display.encode())
    root = x.XDefaultRootWindow(d)
    x.XSetWindowBackground(d, root, 0x00FF00)
    x.XClearWindow(d, root)
    x.XSync(d, 0)
    return d


def start_times(video):
    from PIL import Image, ImageChops
    w, h = W // 2, H // 2
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", video, "-vf", f"scale={w}:{h}", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True, check=True).stdout
    size = w * h * 3
    v = [Image.frombytes("RGB", (w, h), raw[i:i + size]) for i in range(0, len(raw) - size + 1, size)]
    differ = lambda a, b, limit: sum(ImageChops.difference(a, b).convert("L").histogram()[limit:])
    corner = [f.getpixel((w - 8, h - 8)) for f in v]
    go = next(i for i, (r, g, _) in enumerate(corner) if g > 200 and r < 60)
    if differ(v[-1], v[go], 12) < 3000:
        sys.exit("The program showed nothing within the recording.")
    first = next(i for i in range(go, len(v)) if differ(v[i], v[go], 12) > 3000)
    done = next(i for i in range(go, len(v)) if differ(v[i], v[-1], 24) < 120)
    return (first - go) / FPS, (done - go) / FPS


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("what", choices=["memory", "start"])
    a.add_argument("--seconds", type=float, default=60)
    a.add_argument("--home")
    a.add_argument("--keep", help="where to put the recording")
    a.add_argument("command", nargs="+")
    a = a.parse_args()
    server, display = screen()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        if a.home:
            shutil.copytree(a.home, home, dirs_exist_ok=True)
        env = {**os.environ, "HOME": home, "XDG_RUNTIME_DIR": home, "DISPLAY": display}
        for k in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "WAYLAND_DISPLAY"):
            env.pop(k, None)
        launch = lambda: subprocess.Popen(a.command, env=env, cwd=home, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        app = None
        try:
            if a.what == "memory":
                app, end = launch(), time.time() + a.seconds
                print("seconds  processes  PSS MB  RSS MB")
                while time.time() < end and app.poll() is None:
                    time.sleep(2)
                    n, pss, rss = memory(app.pid)
                    print(f"{a.seconds - (end - time.time()):7.0f}  {n:9}  {pss:6.1f}  {rss:6.1f}", flush=True)
            else:
                video = os.path.abspath(a.keep) if a.keep else os.path.join(home, "start.mkv")
                rec = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-framerate", str(FPS), "-video_size", f"{W}x{H}", "-draw_mouse", "0", "-i", display, "-t", "8", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12", video])
                time.sleep(1.5)
                keep = green(display)
                app = launch()
                rec.wait()
                first, done = start_times(video)
                print(f"first picture {first:.2f} s, complete {done:.2f} s")
                del keep
        finally:
            if app:
                stop(app.pid)
            server.terminate()


if __name__ == "__main__":
    main()
