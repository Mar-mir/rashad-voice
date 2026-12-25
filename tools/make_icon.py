#!/usr/bin/env python3
"""Generate assets/icon.png and assets/icon.ico.

Navy rounded square, red voice waveform. Pure standard library so it runs
anywhere, including GitHub Actions before the Rust build.
"""
import math
import struct
import zlib
from pathlib import Path

NAVY = (10, 18, 38, 255)
NAVY_EDGE = (26, 40, 76, 255)
RED = (220, 38, 38, 255)
RED_LIGHT = (248, 90, 90, 255)
WHITE = (235, 240, 250, 255)
TRANSPARENT = (0, 0, 0, 0)

# Waveform bar heights, symmetric-ish like a voice note.
BARS = [0.22, 0.42, 0.68, 0.95, 0.62, 1.0, 0.55, 0.84, 0.38, 0.60, 0.26]


def render(size: int):
    """Return rows of RGBA tuples, supersampled 4x for smooth edges."""
    ss = 4
    big = size * ss
    radius = big * 0.22
    margin = big * 0.04
    cx = cy = big / 2
    bar_area_w = big * 0.72
    bar_w = bar_area_w / (len(BARS) * 1.7)
    gap = bar_w * 0.7
    total_w = len(BARS) * bar_w + (len(BARS) - 1) * gap
    x0 = cx - total_w / 2
    max_h = big * 0.52

    def pixel(x, y):
        # Rounded-square background.
        dx = max(abs(x - cx) - (big / 2 - margin - radius), 0)
        dy = max(abs(y - cy) - (big / 2 - margin - radius), 0)
        if math.hypot(dx, dy) > radius:
            return TRANSPARENT
        # Subtle vertical gradient navy -> navy edge at the bottom.
        t = y / big
        bg = tuple(int(NAVY[i] + (NAVY_EDGE[i] - NAVY[i]) * t) for i in range(3)) + (255,)
        # Waveform bars with rounded ends.
        rel = x - x0
        if 0 <= rel <= total_w:
            idx = int(rel // (bar_w + gap))
            if idx < len(BARS):
                within = rel - idx * (bar_w + gap)
                if within <= bar_w:
                    h = max_h * BARS[idx]
                    top, bottom = cy - h / 2, cy + h / 2
                    r = bar_w / 2
                    bx = x0 + idx * (bar_w + gap) + r
                    if top + r <= y <= bottom - r and abs(x - bx) <= r:
                        return RED_LIGHT if idx in (3, 5) else RED
                    if math.hypot(x - bx, y - (top + r)) <= r or math.hypot(
                        x - bx, y - (bottom - r)
                    ) <= r:
                        return RED_LIGHT if idx in (3, 5) else RED
        return bg

    rows = []
    for y in range(size):
        row = []
        for x in range(size):
            acc = [0, 0, 0, 0]
            for sy in range(ss):
                for sx in range(ss):
                    p = pixel(x * ss + sx + 0.5, y * ss + sy + 0.5)
                    for i in range(4):
                        acc[i] += p[i]
            row.append(tuple(v // (ss * ss) for v in acc))
        rows.append(row)
    return rows


def png_bytes(rows) -> bytes:
    height = len(rows)
    width = len(rows[0])
    raw = b"".join(
        b"\x00" + b"".join(struct.pack("4B", *px) for px in row) for row in rows
    )

    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def ico_bytes(images) -> bytes:
    """images: list of (size, png_bytes)."""
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = len(header) + 16 * len(images)
    entries = b""
    data = b""
    for size, png in images:
        entries += struct.pack(
            "<BBBBHHII",
            0 if size >= 256 else size,
            0 if size >= 256 else size,
            0,
            0,
            1,
            32,
            len(png),
            offset,
        )
        data += png
        offset += len(png)
    return header + entries + data


def main():
    assets = Path(__file__).resolve().parent.parent / "assets"
    assets.mkdir(exist_ok=True)
    sizes = [16, 24, 32, 48, 64, 128, 256]
    images = [(s, png_bytes(render(s))) for s in sizes]
    (assets / "icon.png").write_bytes(images[-1][1])
    (assets / "icon.ico").write_bytes(ico_bytes(images))
    print(f"wrote {assets / 'icon.png'} and {assets / 'icon.ico'}")


if __name__ == "__main__":
    main()
