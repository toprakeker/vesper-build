#!/usr/bin/env python3
"""Vesper app icon: writes the SVG masters and renders every raster the launcher ships.

    python3 launcher/assets/icon/make_icons.py

Needs `resvg-py`, `pillow` and `numpy` (a throwaway venv is fine). Outputs, all next to this file:

    vesper.svg            master, full-bleed tile (Windows, Linux, runtime window icon)
    vesper-small.svg      16-32 px master: heavier star, tighter tile, no fine glow
    vesper-macos.svg      macOS tile: 824 px rounded square on a 1024 canvas with the system shadow
    png/vesper-<n>.png    16, 24, 32, 48, 64, 128, 256, 512, 1024
    vesper.ico            16, 24, 32, 48, 64 as 32-bit DIBs, 128 and 256 as PNG
    vesper.icns           16-1024 (ic04..ic10) from the macOS tile
    hicolor/<n>x<n>/apps/vesper.png   Linux icon theme layout

The mark is the same evening star as the launcher wordmark (`Icons.vesper-star`): four points with concave
sides. Colours come from design/tokens.json: navy `bg-deep`, `dusk`, electric blue `accent`, `text`.
"""

from __future__ import annotations

import io
import struct
import sys
from pathlib import Path

import numpy as np
import resvg_py
from PIL import Image

HERE = Path(__file__).resolve().parent

# Star on a 24-unit grid, as in icons.slint. `waist` is how far the concave sides bow in: the launcher
# mark uses 0.7/4.8 (thin rays); the small-size master uses fatter rays so they survive 16 px.
def star_path(cx: float, cy: float, r: float, waist: float, pull: float) -> str:
    """Four-point star with tips at distance r. `waist` (0..1) is where the side curve's control point
    sits along the ray, `pull` (0..1) how far it is pulled toward the neighbouring ray."""
    pts = []
    tips = [(0, -1), (1, 0), (0, 1), (-1, 0)]
    for i, (tx, ty) in enumerate(tips):
        nx, ny = tips[(i + 1) % 4]
        # control points: near this tip's ray, then near the next tip's ray
        c1 = (cx + r * (tx * waist + nx * pull), cy + r * (ty * waist + ny * pull))
        c2 = (cx + r * (nx * waist + tx * pull), cy + r * (ny * waist + ty * pull))
        end = (cx + r * nx, cy + r * ny)
        pts.append((c1, c2, end))
    d = f"M{cx:.2f} {cy - r:.2f}"
    for c1, c2, e in pts:
        d += f"C{c1[0]:.2f} {c1[1]:.2f} {c2[0]:.2f} {c2[1]:.2f} {e[0]:.2f} {e[1]:.2f}"
    return d + "Z"


NAVY_TOP = "#18213A"     # between dusk #1E2A4A and bg
NAVY_BOTTOM = "#0A0D16"  # bg-deep, a touch bluer
ACCENT = "#1F4DFF"
ACCENT_HOVER = "#3D65FF"
STAR = "#F5F7FA"
STAR_SHADE = "#C9D3FF"


def tile_svg(*, size=1024, inset=32, radius=216, star_r=300, waist=0.40, pull=0.06, glow=0.62,
             glow_r=0.42, rim=True, halo=True, shadow=False) -> str:
    x0 = inset
    w = size - 2 * inset
    cx = cy = size / 2
    star = star_path(cx, cy, star_r, waist, pull)
    defs = f"""
  <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="{NAVY_TOP}"/>
    <stop offset="1" stop-color="{NAVY_BOTTOM}"/>
  </linearGradient>
  <radialGradient id="glow" cx="{cx}" cy="{cy}" r="{w * glow_r:.1f}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="{ACCENT}" stop-opacity="{glow:.2f}"/>
    <stop offset="0.5" stop-color="{ACCENT}" stop-opacity="{glow * 0.30:.2f}"/>
    <stop offset="1" stop-color="{ACCENT}" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="star" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="{STAR}"/>
    <stop offset="1" stop-color="{STAR_SHADE}"/>
  </linearGradient>
  <radialGradient id="core" cx="{cx}" cy="{cy}" r="{star_r * 0.5:.1f}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.9"/>
    <stop offset="1" stop-color="#FFFFFF" stop-opacity="0"/>
  </radialGradient>
  <clipPath id="tile"><rect x="{x0}" y="{x0}" width="{w}" height="{w}" rx="{radius}"/></clipPath>
  <filter id="drop" x="-20%" y="-20%" width="140%" height="140%">
    <feGaussianBlur in="SourceAlpha" stdDeviation="{size * 0.012:.1f}"/>
    <feOffset dy="{size * 0.012:.1f}" result="b"/>
    <feComponentTransfer><feFuncA type="linear" slope="0.45"/></feComponentTransfer>
    <feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge>
  </filter>
  <filter id="soft" x="-50%" y="-50%" width="200%" height="200%">
    <feGaussianBlur stdDeviation="{star_r * 0.14:.1f}"/>
  </filter>"""
    body = [f'<rect x="{x0}" y="{x0}" width="{w}" height="{w}" rx="{radius}" fill="url(#bg)"/>',
            f'<g clip-path="url(#tile)">',
            f'<circle cx="{cx}" cy="{cy}" r="{w * glow_r:.1f}" fill="url(#glow)"/>']
    if halo:
        body.append(f'<path d="{star}" fill="{ACCENT_HOVER}" opacity="0.75" filter="url(#soft)"/>')
    body.append(f'<path d="{star}" fill="url(#star)"/>')
    body.append(f'<circle cx="{cx}" cy="{cy}" r="{star_r * 0.5:.1f}" fill="url(#core)"/>')
    body.append('</g>')
    if rim:
        sw = max(size / 256, 1.0)
        body.append(f'<rect x="{x0 + sw / 2:.2f}" y="{x0 + sw / 2:.2f}" width="{w - sw:.2f}" height="{w - sw:.2f}" '
                    f'rx="{radius - sw / 2:.2f}" fill="none" stroke="#FFFFFF" stroke-opacity="0.10" stroke-width="{sw:.2f}"/>')
    inner = "\n  ".join(body)
    if shadow:
        inner = f'<g filter="url(#drop)">\n  {inner}\n</g>'
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}">\n'
            f'<defs>{defs}\n</defs>\n{inner}\n</svg>\n')


MASTER = tile_svg(glow=0.5)
# 16-32 px: tile nearly full-bleed, fatter rays, glow kept but no halo blur (it smears at this size).
SMALL = tile_svg(inset=0, radius=200, star_r=372, waist=0.46, pull=0.09, glow=0.45, glow_r=0.36, rim=False, halo=False)
# macOS Big Sur grid: 824 tile centred on 1024, radius ~185, system-like drop shadow.
MACOS = tile_svg(inset=100, radius=185, star_r=262, waist=0.40, pull=0.06, glow=0.5, shadow=True)


def render(svg: str, px: int) -> Image.Image:
    # Render big then downsample with a box filter: steadier edges than resvg's own AA at 16-24 px.
    big = px * 8 if px < 256 else px
    data = resvg_py.svg_to_bytes(svg_string=svg, width=big, height=big)
    im = Image.open(io.BytesIO(bytes(data))).convert("RGBA")
    if big != px:
        # premultiplied downsample so transparent edges don't darken
        a = np.asarray(im, dtype=np.float64) / 255.0
        a[..., :3] *= a[..., 3:4]
        f = big // px
        a = a.reshape(px, f, px, f, 4).mean(axis=(1, 3))
        rgb = np.where(a[..., 3:4] > 0, a[..., :3] / np.maximum(a[..., 3:4], 1e-6), 0)
        out = np.concatenate([rgb, a[..., 3:4]], axis=-1)
        im = Image.fromarray((out * 255 + 0.5).clip(0, 255).astype(np.uint8), "RGBA")
    if px >= 128:
        # Ordered (Bayer 4x4) dither of +-0.5 LSB breaks up 8-bit banding in the dark navy gradients and,
        # unlike random noise, still compresses well.
        a = np.asarray(im, dtype=np.float64)
        bayer = (np.array([[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]) + 0.5) / 16 - 0.5
        a[..., :3] += np.tile(bayer, (px // 4, px // 4))[..., None]
        im = Image.fromarray(a.round().clip(0, 255).astype(np.uint8), "RGBA")
    return im


def dib(im: Image.Image) -> bytes:
    """32-bit BGRA DIB for an ICO entry (bottom-up, height doubled, plus the 1-bit AND mask)."""
    w, h = im.size
    header = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    px = np.asarray(im, dtype=np.uint8)[::-1, :, [2, 1, 0, 3]]
    stride = ((w + 31) // 32) * 4
    mask = bytearray(stride * h)  # all zero: alpha channel decides
    return header + px.tobytes() + bytes(mask)


def write_ico(path: Path, images: dict[int, Image.Image]) -> None:
    entries, blobs = [], []
    for s in sorted(images):
        im = images[s]
        if s >= 128:
            buf = io.BytesIO()
            im.save(buf, "PNG", optimize=True)
            blob = buf.getvalue()
        else:
            blob = dib(im)
        entries.append(s)
        blobs.append(blob)
    out = bytearray(struct.pack("<HHH", 0, 1, len(entries)))
    offset = 6 + 16 * len(entries)
    for s, blob in zip(entries, blobs):
        b = 0 if s >= 256 else s
        out += struct.pack("<BBBBHHII", b, b, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    for blob in blobs:
        out += blob
    path.write_bytes(bytes(out))


def write_icns(path: Path, images: dict[int, Image.Image]) -> None:
    """PNG-payload ICNS: ic04 16, ic05 32, ic07 128, ic08 256, ic09 512, ic10 1024 (@2x 512), plus
    ic11/ic12/ic13/ic14 retina aliases so Finder picks crisp entries at every size."""
    types = [("ic04", 16), ("ic05", 32), ("ic07", 128), ("ic08", 256), ("ic09", 512), ("ic10", 1024),
             ("ic11", 32), ("ic12", 64), ("ic13", 256), ("ic14", 512)]
    chunks = b""
    for t, s in types:
        buf = io.BytesIO()
        images[s].save(buf, "PNG", optimize=True)
        data = buf.getvalue()
        chunks += t.encode() + struct.pack(">I", len(data) + 8) + data
    path.write_bytes(b"icns" + struct.pack(">I", len(chunks) + 8) + chunks)


def main() -> int:
    (HERE / "vesper.svg").write_text(MASTER)
    (HERE / "vesper-small.svg").write_text(SMALL)
    (HERE / "vesper-macos.svg").write_text(MACOS)

    sizes = [16, 24, 32, 48, 64, 128, 256, 512, 1024]
    pngs = {s: render(SMALL if s <= 32 else MASTER, s) for s in sizes}
    (HERE / "png").mkdir(exist_ok=True)
    for s, im in pngs.items():
        im.save(HERE / "png" / f"vesper-{s}.png", optimize=True)
    for s in [16, 24, 32, 48, 64, 128, 256, 512]:
        d = HERE / "hicolor" / f"{s}x{s}" / "apps"
        d.mkdir(parents=True, exist_ok=True)
        pngs[s].save(d / "vesper.png", optimize=True)
    (HERE / "hicolor" / "scalable" / "apps").mkdir(parents=True, exist_ok=True)
    (HERE / "hicolor" / "scalable" / "apps" / "vesper.svg").write_text(MASTER)

    write_ico(HERE / "vesper.ico", {s: pngs[s] for s in [16, 24, 32, 48, 64, 128, 256]})

    mac = {s: render(SMALL if s <= 32 else MACOS, s) for s in [16, 32, 64, 128, 256, 512, 1024]}
    # At 16/32 the macOS grid's padding would waste most pixels; Finder list views use these.
    write_icns(HERE / "vesper.icns", mac)
    mac[1024].save(HERE / "png" / "vesper-macos-1024.png", optimize=True)
    print("ok", sorted(p.name for p in HERE.glob("*.*")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
