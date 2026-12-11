#!/usr/bin/env python3
"""Draw the macOS .dmg window background (SPEC-022 §4.14).

Window 720x480 points; app icon centre (200, 190), Applications centre (520, 190).
macOS 26 Finder always shows its toolbar and may widen the window, so the image is larger than the
window: Finder anchors it top-left and crops the rest, leaving no blank strip.
Writes 1x and 2x PNGs; on macOS also joins them into one HiDPI TIFF with tiffutil.
Usage: python3 dmg-background.py <out-dir>   (needs Pillow; output is committed, CI does not run this)
"""
import os, subprocess, sys
from PIL import Image, ImageDraw

W, H = 1000, 700  # canvas (larger than the 720x480 window, see above)
Y = 190          # icon row centre, in window content points
ARROW = (296, 424)  # centred between the icons (gap 32 pt each side, icon size 128)  # arrow x range between the two icons (icon size 128)
ORANGE = (240, 128, 40)

def draw(scale):
    w, h = W * scale, H * scale
    img = Image.new("RGB", (w, h))
    top, bottom = (250, 250, 252), (232, 234, 238)
    d = ImageDraw.Draw(img)
    for y in range(h):
        t = y / (h - 1)
        d.line([(0, y), (w, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    # Arrow: one rounded stroke for the shaft plus a chevron head, drawn 4x larger and scaled down (anti-aliased).
    ss = 4
    layer = Image.new("RGBA", (w * ss, h * ss), (0, 0, 0, 0))
    ld = ImageDraw.Draw(layer)
    k = scale * ss
    x0, x1, y = ARROW[0] * k, ARROW[1] * k, Y * k
    stroke, head = round(6 * k), 22 * k

    def line(a, b):
        ld.line([a, b], fill=ORANGE + (255,), width=stroke)
        r = stroke / 2
        for cx, cy in (a, b):
            ld.ellipse([cx - r, cy - r, cx + r, cy + r], fill=ORANGE + (255,))

    line((x0, y), (x1, y))
    line((x1 - head, y - head), (x1, y))
    line((x1 - head, y + head), (x1, y))
    layer = layer.resize((w, h), Image.LANCZOS)
    img.paste(layer, (0, 0), layer)
    return img

def main(out):
    os.makedirs(out, exist_ok=True)
    p1, p2 = os.path.join(out, "background.png"), os.path.join(out, "background@2x.png")
    draw(1).save(p1, optimize=True)
    img2 = draw(2)
    img2.info["dpi"] = (144, 144)
    img2.save(p2, optimize=True, dpi=(144, 144))
    if sys.platform == "darwin":
        tiff = os.path.join(out, "background.tiff")
        subprocess.run(["tiffutil", "-cathidpicheck", p1, p2, "-out", tiff], check=True)
        print(tiff)

if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "src-tauri/dmg")
