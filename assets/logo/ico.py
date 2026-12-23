"""Packs rendered PNGs into ../icon.ico and ../icon64.rgba: python3 ico.py 256.png 64.png 48.png 32.png 24.png 16.png
256, 64 and 48 come from icon.svg, 32 and 24 from icon-small.svg, 16 from icon-16.svg."""
import os, struct, sys
from PIL import Image

here = os.path.dirname(os.path.abspath(__file__))
parts = [(Image.open(p).size[0], open(p, "rb").read()) for p in sys.argv[1:]]
at, head, body = 6 + 16 * len(parts), struct.pack("<HHH", 0, 1, len(parts)), b""
for z, b in parts:
    head += struct.pack("<BBBBHHII", z % 256, z % 256, 0, 0, 1, 32, len(b), at + len(body))
    body += b
open(os.path.join(here, "..", "icon.ico"), "wb").write(head + body)
for p in sys.argv[1:]:
    i = Image.open(p).convert("RGBA")
    if i.size[0] == 64:
        open(os.path.join(here, "..", "icon64.rgba"), "wb").write(i.tobytes())
