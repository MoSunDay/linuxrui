#!/usr/bin/env python3
"""Generate a vibrant 1920x1080 aurora mesh gradient wallpaper (PNG)
designed to showcase frosted-glass backdrop blur clearly."""
import math
import struct
import sys
import zlib


def write_png(path: str, width: int, height: int, rgb_bytes: bytes) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    stride = width * 3
    for y in range(height):
        raw.append(0)  # Filter None
        raw.extend(rgb_bytes[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    data = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=6))
        + chunk(b"IEND", b"")
    )
    with open(path, "wb") as f:
        f.write(data)


def generate(path: str, w: int = 1920, h: int = 1080) -> None:
    # Luminous aurora orbs + diagonal glass ribbon so Kawase blur behind
    # translucent panels/windows is rich, smooth, and unmistakable.
    orbs = [
        (0.18, 0.16, 0.38, (56, 189, 248), 0.85),   # Cyan sky top-left (under panel + Apps)
        (0.54, 0.24, 0.42, (99, 102, 241), 0.78),   # Indigo glow upper-center (under launcher)
        (0.84, 0.18, 0.34, (236, 72, 153), 0.72),   # Rose magenta top-right (under clock/notify)
        (0.28, 0.76, 0.44, (16, 185, 129), 0.65),   # Emerald aurora bottom-left
        (0.75, 0.72, 0.46, (59, 130, 246), 0.72),   # Deep cobalt bottom-right
        (0.50, 0.52, 0.28, (244, 114, 182), 0.45),  # Soft pink center highlight (under settings)
    ]

    # Render at 480x270 then bilinearly upscale 4x -> instant (<0.4s) & ultra-smooth!
    sw, sh = w // 4, h // 4
    small = [[(0.0, 0.0, 0.0)] * sw for _ in range(sh)]
    for sy in range(sh):
        v = sy / float(sh - 1)
        for sx in range(sw):
            u = sx / float(sw - 1)
            # Base deep twilight gradient
            r = 12.0 + 14.0 * u + 10.0 * (1.0 - v)
            g = 17.0 + 12.0 * (1.0 - v) + 8.0 * u
            b = 34.0 + 28.0 * (1.0 - v) + 20.0 * u
            for ox, oy, rad, (cr, cg, cb), strength in orbs:
                dx = (u - ox) * 1.45
                dy = v - oy
                d2 = (dx * dx + dy * dy) / (rad * rad)
                wgt = math.exp(-d2 * 2.1) * strength
                r += cr * wgt
                g += cg * wgt
                b += cb * wgt
            # Crisp abstract luminous glass ribbons + fine contour lines so Kawase
            # frosted-glass blur behind translucent windows is visually unmistakable.
            ribbon = math.exp(-((v - 0.50 - 0.14 * math.sin(u * 4.2 + 0.4)) ** 2) * 320.0)
            ribbon2 = math.exp(-((v - 0.24 + 0.08 * math.cos(u * 5.6)) ** 2) * 420.0)
            ring_d = abs(math.hypot((u - 0.52) * 1.6, v - 0.48) - 0.34)
            ring = math.exp(-(ring_d * ring_d) * 16000.0)
            highlight = ribbon * 0.55 + ribbon2 * 0.45 + ring * 0.65
            r += 165.0 * highlight
            g += 195.0 * highlight
            b += 240.0 * highlight
            small[sy][sx] = (min(255.0, r), min(255.0, g), min(255.0, b))

    buf = bytearray(w * h * 3)
    idx = 0
    for y in range(h):
        fy = y * (sh - 1) / float(h - 1)
        y0 = int(fy)
        y1 = min(y0 + 1, sh - 1)
        ty = fy - y0
        row0 = small[y0]
        row1 = small[y1]
        for x in range(w):
            fx = x * (sw - 1) / float(w - 1)
            x0 = int(fx)
            x1 = min(x0 + 1, sw - 1)
            tx = fx - x0
            c00, c10 = row0[x0], row0[x1]
            c01, c11 = row1[x0], row1[x1]
            w00 = (1.0 - tx) * (1.0 - ty)
            w10 = tx * (1.0 - ty)
            w01 = (1.0 - tx) * ty
            w11 = tx * ty
            buf[idx] = int(c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11)
            buf[idx + 1] = int(c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11)
            buf[idx + 2] = int(c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11)
            idx += 3
    write_png(path, w, h, bytes(buf))


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "wallpaper.png"
    generate(out)
    print(f"Generated {out}")
