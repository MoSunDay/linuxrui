#!/usr/bin/env python3
"""Generate a frosted-glass pre-blurred wallpaper for LightDM login screen.

Reads the source wallpaper, applies a soft Gaussian blur and a subtle deep-navy
frosted tint so the uncomposited X11 LightDM greeter renders with true M0 glass
depth matching the Wayfire Kawase desktop.
"""

import shutil
import sys
from pathlib import Path


def build_frosted_wallpaper(src: Path, dst: Path) -> None:
    try:
        from PIL import Image, ImageEnhance, ImageFilter
    except ImportError:
        shutil.copy2(src, dst)
        return

    with Image.open(src) as img:
        rgb = img.convert("RGB")
        # Downscale slightly before blur for smooth large-radius Kawase-like bloom, then restore.
        orig_size = rgb.size
        small = rgb.resize(
            (max(1, orig_size[0] // 2), max(1, orig_size[1] // 2)),
            Image.Resampling.LANCZOS,
        )
        blurred = small.filter(ImageFilter.GaussianBlur(radius=14))
        restored = blurred.resize(orig_size, Image.Resampling.LANCZOS)
        # Subtle deep-glass dark tint so the floating frosted card reads crisply.
        tinted = ImageEnhance.Brightness(restored).enhance(0.76)
        tinted = ImageEnhance.Color(tinted).enhance(1.12)
        dst.parent.mkdir(parents=True, exist_ok=True)
        tinted.save(dst, format="PNG", optimize=True)


def main() -> int:
    if len(sys.argv) != 3:
        print(f"usage: {sys.argv[0]} <src-wallpaper> <dst-png>", file=sys.stderr)
        return 2
    src = Path(sys.argv[1])
    dst = Path(sys.argv[2])
    if not src.is_file():
        print(f"missing source wallpaper: {src}", file=sys.stderr)
        return 1
    build_frosted_wallpaper(src, dst)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
