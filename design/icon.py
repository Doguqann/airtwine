"""Draws the icon of the Windows program. Run it after changing the colours: python design/icon.py

Needs Pillow and fonttools. Android draws its own icon from res/drawable/launcher_front.xml.
"""
import json, re
from pathlib import Path

from fontTools.pens.recordingPen import RecordingPen
from fontTools.svgLib.path import parse_path
from PIL import Image, ImageChops, ImageDraw

HERE = Path(__file__).parent
SMOOTH = 8
SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)

colors = json.loads((HERE / "tokens.json").read_text("utf8"))["colors"]
glyph = re.search(r'<path d="([^"]+)"', (HERE / "icons/devices-fill.svg").read_text("utf8"))[1]


def outlines():
    pen = RecordingPen()
    parse_path(glyph, pen)
    shape, shapes = [], []
    for step, points in pen.value:
        if step == "moveTo":
            shape = [points[0]]
        elif step == "lineTo":
            shape.append(points[0])
        elif step == "curveTo":
            p = (shape[-1], *points)
            for i in range(1, 17):
                t, u = i / 16, 1 - i / 16
                w = (u**3, 3 * u * u * t, 3 * u * t * t, t**3)
                shape.append(tuple(sum(k * q[axis] for k, q in zip(w, p)) for axis in (0, 1)))
        elif step in ("closePath", "endPath"):
            shapes.append(shape)
        else:
            raise ValueError(step)
    return shapes


def draw(size, shapes):
    big = size * SMOOTH
    tile = Image.new("L", (big, big))
    ImageDraw.Draw(tile).rounded_rectangle((0, 0, big - 1, big - 1), big * 0.24, 255)
    # Tiny icons need all the room they can get.
    part = 0.86 if size <= 24 else 0.72
    scale, shift = big * part / 256, big * (1 - part) / 2
    front = Image.new("L", (big, big))
    for shape in shapes:
        one = Image.new("L", (big, big))
        ImageDraw.Draw(one).polygon([(x * scale + shift, y * scale + shift) for x, y in shape], 255)
        # An outline inside another one is a hole.
        front = ImageChops.difference(front, one)
    icon = Image.new("RGBA", (big, big), colors["accent"][0])
    icon.paste(Image.new("RGBA", (big, big), colors["onAccent"][0]), mask=front)
    icon.putalpha(tile)
    return icon.resize((size, size), Image.LANCZOS)


icons = [draw(size, outlines()) for size in SIZES]
target = HERE.parent / "windows/icons/icon.ico"
icons[-1].save(target, sizes=[(s, s) for s in SIZES], append_images=icons[:-1])
# For the notifications.
icons[-1].save(target.with_suffix(".png"), optimize=True)
print(target.stat().st_size, "bytes")
