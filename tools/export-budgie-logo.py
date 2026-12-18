"""Export the Budgie logo (the detailed app-icon budgie from make-budgie-icons.py) as SVG and large PNGs.

The drawing below is the same as budgie(detail=True) in make-budgie-icons.py, written once as a list of
shapes so it can be drawn with Pillow at any size and written out as an SVG.
Usage: <python with Pillow> tools\\export-budgie-logo.py <out-dir>
Writes budgie-logo.svg and budgie-logo-<size>.png (512, 1024, 2048, 4096), transparent background.
"""

import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

S = 1024
LIME = (160, 213, 8)
YELLOW, PALE = (245, 217, 10), (243, 251, 197)
CERE, CHEEK = (70, 127, 210), (43, 63, 176)
TAIL, TAIL_DARK = (63, 111, 209), (40, 70, 150)
BAR, WING = (37, 38, 37), (214, 222, 96)
BEAK, FEET = (232, 214, 150), (120, 140, 173)
WHITE = (255, 255, 255)


def ellipse_pts(cx, cy, rx, ry, rot=0.0, n=240):
    c, s = math.cos(rot), math.sin(rot)
    return [(cx + rx * math.cos(t) * c - ry * math.sin(t) * s, cy + rx * math.cos(t) * s + ry * math.sin(t) * c)
            for t in (2 * math.pi * i / n for i in range(n))]


WING_SHAPE = ("rotellipse", 600, 560, 150, 300, -0.85)
HEAD_BOX = (190, 150, 530, 490)

# (kind, params, colour[, clip]) in 1024-px coordinates, painted in order.
SHAPES = [
    ("polygon", [(560, 640), (640, 600), (1000, 930), (975, 965)], TAIL),
    ("polygon", [(600, 640), (650, 610), (900, 860), (880, 880)], TAIL_DARK),
]
for x in (420, 500):
    SHAPES.append(("rrect", (x, 800, x + 34, 900, 14), FEET))
    SHAPES.append(("rrect", (x - 30, 880, x + 60, 912, 14), FEET))
SHAPES.append(("rotellipse", (470, 600, 210, 290, -0.45), LIME))
SHAPES.append(("rotellipse", WING_SHAPE[1:], WING))
for i in range(9):
    y = 330 + i * 52
    SHAPES.append(("arc", (430 + i * 22, y, 720 + i * 22, y + 110, 200, 340, 20), BAR, "wing"))
SHAPES.append(("ellipse", HEAD_BOX, YELLOW))
for i in range(7):
    SHAPES.append(("arc", (300 + i * 18, 120 + i * 30, 640, 460 + i * 30, 230, 300, 14), BAR, "head"))
SHAPES += [
    ("ellipse", (235, 175, 355, 255), PALE),
    ("polygon", [(215, 330), (165, 360), (185, 420), (240, 400)], BEAK),
    ("ellipse", (190, 300, 250, 345), CERE),
    ("ellipse", (300, 390, 350, 440), CHEEK),
    ("ellipse", (290, 255, 345, 310), BAR),
    ("ellipse", (303, 266, 320, 283), WHITE),
]


def clip_mask(name, size, k):
    m = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(m)
    if name == "wing":
        cx, cy, rx, ry, rot = WING_SHAPE[1:]
        d.polygon([(x * k, y * k) for x, y in ellipse_pts(cx, cy, rx, ry, rot)], fill=255)
    else:
        d.ellipse([v * k for v in HEAD_BOX], fill=255)
    return m


def draw_png(size: int) -> Image.Image:
    k = size / S
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    for shape in SHAPES:
        kind, p, rgb = shape[:3]
        clip = shape[3] if len(shape) > 3 else None
        layer = Image.new("RGBA", (size, size), (0, 0, 0, 0)) if clip else img
        d = ImageDraw.Draw(layer)
        if kind == "polygon":
            d.polygon([(x * k, y * k) for x, y in p], fill=rgb)
        elif kind == "rrect":
            x0, y0, x1, y1, r = p
            d.rounded_rectangle((x0 * k, y0 * k, x1 * k, y1 * k), radius=r * k, fill=rgb)
        elif kind == "rotellipse":
            cx, cy, rx, ry, rot = p
            d.polygon([(x * k, y * k) for x, y in ellipse_pts(cx, cy, rx, ry, rot)], fill=rgb)
        elif kind == "ellipse":
            d.ellipse([v * k for v in p], fill=rgb)
        elif kind == "arc":
            x0, y0, x1, y1, a0, a1, w = p
            d.arc((x0 * k, y0 * k, x1 * k, y1 * k), a0, a1, fill=rgb, width=max(1, round(w * k)))
        if clip:
            img.paste(layer, (0, 0), Image.composite(layer, Image.new("RGBA", (size, size)), clip_mask(clip, size, k)))
    return img


def hexc(rgb):
    return "#{:02x}{:02x}{:02x}".format(*rgb)


def fmt(v):
    return f"{v:.2f}".rstrip("0").rstrip(".")


def svg() -> str:
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {S} {S}" width="{S}" height="{S}">',
           "  <title>Budgie</title>",
           "  <defs>"]
    cx, cy, rx, ry, rot = WING_SHAPE[1:]
    out.append(f'    <clipPath id="wing"><ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" '
               f'transform="rotate({fmt(math.degrees(rot))} {cx} {cy})"/></clipPath>')
    x0, y0, x1, y1 = HEAD_BOX
    out.append(f'    <clipPath id="head"><ellipse cx="{(x0 + x1) / 2}" cy="{(y0 + y1) / 2}" '
               f'rx="{(x1 - x0) / 2}" ry="{(y1 - y0) / 2}"/></clipPath>')
    out.append("  </defs>")
    for shape in SHAPES:
        kind, p, rgb = shape[:3]
        clip = f' clip-path="url(#{shape[3]})"' if len(shape) > 3 else ""
        c = hexc(rgb)
        if kind == "polygon":
            pts = " ".join(f"{fmt(x)},{fmt(y)}" for x, y in p)
            out.append(f'  <polygon points="{pts}" fill="{c}"/>')
        elif kind == "rrect":
            x0, y0, x1, y1, r = p
            out.append(f'  <rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" rx="{r}" fill="{c}"/>')
        elif kind == "rotellipse":
            cx, cy, rx, ry, rot = p
            out.append(f'  <ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" '
                       f'transform="rotate({fmt(math.degrees(rot))} {cx} {cy})" fill="{c}"/>')
        elif kind == "ellipse":
            x0, y0, x1, y1 = p
            out.append(f'  <ellipse cx="{fmt((x0 + x1) / 2)}" cy="{fmt((y0 + y1) / 2)}" '
                       f'rx="{fmt((x1 - x0) / 2)}" ry="{fmt((y1 - y0) / 2)}" fill="{c}"/>')
        elif kind == "arc":
            # Pillow draws the stroke inside the box; an SVG stroke is centred on the path.
            x0, y0, x1, y1, a0, a1, w = p
            ecx, ecy = (x0 + x1) / 2, (y0 + y1) / 2
            erx, ery = (x1 - x0) / 2 - w / 2, (y1 - y0) / 2 - w / 2
            sx, sy = ecx + erx * math.cos(math.radians(a0)), ecy + ery * math.sin(math.radians(a0))
            ex, ey = ecx + erx * math.cos(math.radians(a1)), ecy + ery * math.sin(math.radians(a1))
            large = 1 if (a1 - a0) % 360 > 180 else 0
            out.append(f'  <path d="M {fmt(sx)} {fmt(sy)} A {fmt(erx)} {fmt(ery)} 0 {large} 1 {fmt(ex)} {fmt(ey)}" '
                       f'fill="none" stroke="{c}" stroke-width="{w}"{clip}/>')
    out.append("</svg>")
    return "\n".join(out) + "\n"


out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
(out / "budgie-logo.svg").write_text(svg(), encoding="utf-8")
for size in (512, 1024, 2048, 4096):
    # Draw at twice the size and shrink, for smooth edges.
    draw_png(size * 2).resize((size, size), Image.LANCZOS).save(out / f"budgie-logo-{size}.png")
print("ok")
