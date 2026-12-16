"""Draw the budgie icons in the colours of the reference photo (a wild-type green budgie).

Tray icons: the full-colour budgie plus a status dot in the corner (none when ready; grey loading,
red listening, blue working, amber paused). App icon: the budgie alone, with more detail.
Sizes of 32 px and under use a simpler drawing (no barring), which would only blur at that size.
Colours sampled from the photo (lime body, yellow face, blue cere and cheek patch, blue tail,
black barring), brightened slightly where the photo's shadows muddied them.
Usage: <python with Pillow> tools\\make-budgie-icons.py <assets-dir> [preview.png]
"""

import io
import math
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw

S = 1024
LIME, LIME_DARK = (160, 213, 8), (120, 175, 10)
YELLOW, PALE = (245, 217, 10), (243, 251, 197)
CERE, CHEEK = (70, 127, 210), (43, 63, 176)
TAIL, TAIL_DARK = (63, 111, 209), (40, 70, 150)
BAR, WING = (37, 38, 37), (214, 222, 96)
BEAK, FEET = (232, 214, 150), (120, 140, 173)
STATUS = {"loading": (150, 150, 158), "recording": (255, 69, 58), "working": (100, 168, 255), "paused": (255, 179, 64)}


def ellipse(cx, cy, rx, ry, rot=0.0, n=120):
    c, s = math.cos(rot), math.sin(rot)
    return [(cx + rx * math.cos(t) * c - ry * math.sin(t) * s, cy + rx * math.cos(t) * s + ry * math.sin(t) * c)
            for t in (2 * math.pi * i / n for i in range(n))]


def budgie(detail: bool) -> Image.Image:
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    # long, thin blue tail sweeping down to the right
    d.polygon([(560, 640), (640, 600), (1000, 930), (975, 965)], fill=TAIL)
    d.polygon([(600, 640), (650, 610), (900, 860), (880, 880)], fill=TAIL_DARK)
    # feet
    for x in (420, 500):
        d.rounded_rectangle((x, 800, x + 34, 900), radius=14, fill=FEET)
        d.rounded_rectangle((x - 30, 880, x + 60, 912), radius=14, fill=FEET)
    # body: upright, leaning forward
    d.polygon(ellipse(470, 600, 210, 290, rot=-0.45), fill=LIME)
    # wing over the back, yellow-green with black scallops
    wing = ellipse(600, 560, 150, 300, rot=-0.85)
    d.polygon(wing, fill=WING if detail else LIME_DARK)
    if detail:
        mask = Image.new("L", (S, S), 0)
        ImageDraw.Draw(mask).polygon(wing, fill=255)
        bars = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        bd = ImageDraw.Draw(bars)
        for i in range(9):
            y = 330 + i * 52
            bd.arc((430 + i * 22, y, 720 + i * 22, y + 110), 200, 340, fill=BAR, width=20)
        img.paste(bars, (0, 0), Image.composite(bars, Image.new("RGBA", (S, S)), mask))
    else:
        d.line([(560, 400), (790, 760)], fill=BAR, width=34)
    # head: yellow face, barred crown and nape
    d.ellipse((190, 150, 530, 490), fill=YELLOW)
    if detail:
        head = Image.new("L", (S, S), 0)
        ImageDraw.Draw(head).ellipse((190, 150, 530, 490), fill=255)
        nape = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        nd = ImageDraw.Draw(nape)
        for i in range(7):
            nd.arc((300 + i * 18, 120 + i * 30, 640, 460 + i * 30), 230, 300, fill=BAR, width=14)
        img.paste(nape, (0, 0), Image.composite(nape, Image.new("RGBA", (S, S)), head))
        d.ellipse((235, 175, 355, 255), fill=PALE)                     # pale forehead
    else:
        d.arc((300, 140, 560, 440), 250, 330, fill=BAR, width=40)
    # beak, blue cere above it, blue cheek patch
    d.polygon([(215, 330), (165, 360), (185, 420), (240, 400)], fill=BEAK)
    d.ellipse((190, 300, 250, 345), fill=CERE)
    d.ellipse((300, 390, 350, 440), fill=CHEEK)
    # eye
    d.ellipse((290, 255, 345, 310), fill=BAR)
    if detail:
        d.ellipse((303, 266, 320, 283), fill=(255, 255, 255))
    return img


def with_dot(img: Image.Image, rgb) -> Image.Image:
    img = img.copy()
    d = ImageDraw.Draw(img)
    d.ellipse((620, 620, 1010, 1010), fill=(30, 30, 34, 255))       # dark ring, visible on any taskbar
    d.ellipse((665, 665, 965, 965), fill=rgb + (255,))
    return img


def write_ico(path: Path, frames: dict[int, Image.Image]) -> None:
    """ICO with one PNG image per size."""
    blobs = []
    for size, im in sorted(frames.items()):
        b = io.BytesIO()
        im.resize((size, size), Image.LANCZOS).save(b, "PNG")
        blobs.append((size, b.getvalue()))
    head = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries, data = b"", b""
    for size, png in blobs:
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset + len(data))
        data += png
    path.write_bytes(head + entries + data)


out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
simple, detailed = budgie(False), budgie(True)
TRAY = [16, 20, 24, 32, 40, 48, 64]
for state in ["ready", "ready-light", *STATUS]:
    pick = lambda n: simple if n <= 32 else detailed  # noqa: E731
    frames = {n: (pick(n) if state.startswith("ready") else with_dot(pick(n), STATUS[state])) for n in TRAY}
    write_ico(out / f"tray-{state}.ico", frames)
write_ico(out / "budgie.ico", {n: (simple if n <= 32 else detailed) for n in [16, 24, 32, 48, 64, 128, 256]})
detailed.resize((256, 256), Image.LANCZOS).save(out / "budgie.png")

if len(sys.argv) > 2:  # preview: large and tray size, on dark and light taskbars
    names = ["ready", *STATUS]
    sheet = Image.new("RGBA", (len(names) * 150 + 160, 330), (40, 40, 44, 255))
    ImageDraw.Draw(sheet).rectangle((0, 240, sheet.width, 330), fill=(238, 238, 240, 255))
    for i, name in enumerate(names):
        big = detailed if name == "ready" else with_dot(detailed, STATUS[name])
        small = simple if name == "ready" else with_dot(simple, STATUS[name])
        sheet.alpha_composite(big.resize((128, 128), Image.LANCZOS), (i * 150 + 10, 10))
        sheet.alpha_composite(small.resize((24, 24), Image.LANCZOS), (i * 150 + 62, 180))
        sheet.alpha_composite(small.resize((24, 24), Image.LANCZOS), (i * 150 + 62, 272))
    sheet.alpha_composite(detailed.resize((150, 150), Image.LANCZOS), (len(names) * 150 + 5, 5))
    sheet.save(sys.argv[2])
print("ok")
