#!/usr/bin/env python3
"""Generate Thockly app icons: a cartoon keycap on a coral rounded square.

Outputs (into src-tauri/icons/):
  icon.png (512), 128x128.png, 32x32.png, icon.ico (multi-size)
"""
from pathlib import Path
from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
INK = (43, 35, 32, 255)        # #2B2320
CORAL = (255, 107, 87, 255)    # #FF6B57
CREAM = (255, 246, 233, 255)   # #FFF6E9
LEMON = (255, 201, 60, 255)    # #FFC93C

SS = 4  # supersample factor for crisp downscales


def make_icon(size: int) -> Image.Image:
    S = size * SS
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    # rounded-square background
    m = int(S * 0.06)
    r = int(S * 0.22)
    d.rounded_rectangle([m, m, S - m, S - m], radius=r, fill=CORAL, outline=INK, width=int(S * 0.035))

    # keycap: outer cap (cream), inner dish (lemon), stem hint
    cx0, cy0 = int(S * 0.22), int(S * 0.20)
    cx1, cy1 = int(S * 0.78), int(S * 0.76)
    d.rounded_rectangle([cx0, cy0, cx1, cy1], radius=int(S * 0.10), fill=CREAM, outline=INK, width=int(S * 0.03))
    dx0, dy0 = int(S * 0.30), int(S * 0.28)
    dx1, dy1 = int(S * 0.70), int(S * 0.68)
    d.rounded_rectangle([dx0, dy0, dx1, dy1], radius=int(S * 0.07), fill=LEMON, outline=INK, width=int(S * 0.025))

    # smiley on the keycap (cartoony!)
    ex, ey = int(S * 0.42), int(S * 0.42)
    er = int(S * 0.035)
    for off in (-int(S * 0.08), int(S * 0.08)):
        d.ellipse([ex + off - er, ey - er, ex + off + er, ey + er], fill=INK)
    # smile arc
    box = [int(S * 0.40), int(S * 0.44), int(S * 0.60), int(S * 0.60)]
    d.arc(box, start=15, end=165, fill=INK, width=int(S * 0.022))

    # motion "thock" lines top-left for flavor
    for i, (x0, x1) in enumerate([(-0.02, 0.10), (-0.05, 0.07), (-0.02, 0.10)]):
        y = 0.30 + i * 0.05
        d.rounded_rectangle(
            [int(S * x0), int(S * y), int(S * x1), int(S * (y + 0.025))],
            radius=int(S * 0.012), fill=INK,
        )

    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    big = make_icon(512)
    big.save(OUT / "icon.png")
    make_icon(128).save(OUT / "128x128.png")
    make_icon(32).save(OUT / "32x32.png")
    # multi-size .ico for Windows
    big.save(OUT / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    print("icons written to", OUT)


if __name__ == "__main__":
    main()
