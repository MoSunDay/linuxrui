# Native-library closure of the release binaries (SBOM part 3)

Source: `ldd` on the fixed-VM locked release build (Debian 12,
glibc 2.36; pulled with the binaries into `/data/caches/m4/out-deb12/ldd-all.txt`).
The Rust dependency closure (part 1) is `cargo-tree.txt`; per-crate
licenses (part 2) are `licenses.txt`. Regenerate: `scripts/m4/sbom-gen.sh`.

## Per-binary DT_NEEDED closure (linux-vdso excluded)

| library | soname | m0-panel | m0-settings | m0-launcher | license | provider |
|---|---|:-:|:-:|:-:|---|---|
| glibc | libc.so.6, libm.so.6, ld-linux-x86-64.so.2 | x | x | x | LGPL-2.1-or-later (dynamic-link exception) | distro libc6 |
| libgcc | libgcc_s.so.1 | x | x | x | GPL-3.0-or-later WITH GCC-RTL-exception-3.1 | distro gcc-12-base |
| xkbcommon | libxkbcommon.so.0 | – | x | x | MIT | distro libxkbcommon0 |
| fontconfig | libfontconfig.so.1 | – | – | x | MIT | distro libfontconfig1 |
| freetype | libfreetype.so.6 | – | – | x | FreeType License OR GPL-2.0-only | distro libfreetype6 |
| expat | libexpat.so.1 | – | – | x | MIT | distro libexpat1 |
| libpng | libpng16.so.16 | – | – | x | PNG-Reference-Libraries-v2 (Zlib-like) | distro libpng16-16 |
| zlib | libz.so.1 | – | – | x | Zlib | distro zlib1g |
| brotli | libbrotlidec.so.1, libbrotlicommon.so.1 | – | – | x | MIT | distro libbrotli1 |

## Notes

- No `libwayland-client`, `libwayland-cursor`, `libEGL`, `libGL`: the
  Wayland client stack (wayland-backend/wayland-client, smithay-client-toolkit,
  femtovg/skia renderers as built here) is pure Rust and statically linked;
  the compositor protocol is spoken over a unix socket.
- No X11/XCB client libraries: headless/labwc/sway run native Wayland.
- libgcc_s is pulled by the Rust standard library's unwinding tables;
  glibc dynamic linking is governed by the LGPL section 4 exception —
  no obligation extends to our statically-linked-Rust binaries.
- The panel's font/text stack is renderer-internal (fontdue/ttf-parser,
  Rust, statically linked); only the LAUNCHER links fontconfig/freetype
  (font enumeration for its text shaping path).
- All libraries above are runtime requirements of the DEB/RPM packages
  (soname-level Requires generated at package build), never bundled.

Distro versions at acceptance time (Debian 12; Fedora 43 native build
still deferred) are recorded in
`docs/verification/2026-11-24-t66-packaging.md` (T6.9 close-out), not
repeated here.
