# ADR 0010: text stack = fontdb + ab_glyph (no fontconfig)

- status: accepted (T5.3, 2026-11-22)
- supersedes: none (records a deviation from plan §7's "fontconfig 解析" wording)
- evidence: `docs/evidence/0017-t53-text-core/`, `docs/verification/2026-11-22-t53-text-core.md`

## Context

M3 settings + i18n need real font rendering: the panel's 5x7 bitmap font
is an ASCII subset and cannot show zh_CN strings ("设置", clock with CJK
weekdays, notification summaries). Plan §7 specified "fontconfig 解析"
for font discovery. fontconfig itself is a C library (system dependency,
no offline story for this workspace); its Rust bindings add an unsafe
FFI surface and the vendored snapshot does not cover them. Meanwhile the
M2 supply-chain rule (§11: offline `--locked` builds, exact pins,
no unvetted native deps) applies to every milestone.

What the text path actually needs is small: enumerate faces in font
files (a `.ttc` collection holds several), pick glyphs per character
with per-source fallback (CJK from Noto Sans CJK, latin from anything),
rasterize outlines to alpha coverage, and compose. Complex shaping
(ligatures, bidi, Indic reordering) is not on any M3 surface.

## Decision

1. **Text rendering = pure Rust: `fontdb` 0.24.0 + `ab_glyph` 0.2.32 +
   `ab_glyph_rasterizer` 0.1.10** in the new crate `crates/text-core`,
   exact-pinned in `workspace.dependencies`. fontdb (with only the
   `std` feature: no fs/memmap/fontconfig paths) parses font data and
   enumerates collection faces; ab_glyph supplies outlines/metrics; the
   rasterizer turns curves into 8-bit alpha. No C bindings anywhere in
   the closure (`cargo tree` = 9 crates, all already vendored for
   slint's own fontdb/ab_glyph use — zero new packages in the lock).
2. **No fontconfig, and no font bundling.** Callers pass explicit font
   file paths (panel config will point at e.g. Noto Sans CJK);
   `system_font_dirs()` merely lists the conventional directories
   (`/usr/share/fonts`, `/usr/local/share/fonts`, user share) for
   callers that want to offer a picker. No fontconfig cache
   integration, no `load_system_fonts` scan.
3. **Fallback is an ordered chain over explicit paths**:
   `FontStack::from_paths(&[...])` keeps file order; `shape()` walks the
   chain per character and the first face with a non-`.notdef` glyph
   wins. A char missing from every face renders a visible 1px-outline
   tofu box (w=0.8em, h=1em) — never skipped, never a panic.
4. **Shaping is per-character by design** (documented limitation in the
   crate docs): no ligatures, no contextual forms, no kerning, no
   letter-spacing; line metrics come from the primary face; callers do
   their own line breaking (`\n`/`\t` are ordinary chars → tofu).
   Sufficient for CJK + latin UI strings; complex shaping is deferred
   until a surface needs it (swash/icu are explicitly out for now).
5. **The plan's "fontconfig 解析" wording is satisfied functionally, not
   literally**: the requirement behind it — find usable system fonts
   for CJK text — is met by explicit-path loading plus a directory
   listing helper, without the fontconfig dependency. This ADR is the
   record of that deviation.

## Consequences

- Supply chain stays offline and pure-Rust: no native fontconfig, no
  new vendored crates, lock diff is the workspace member + dep edges.
- No fontconfig cache/aliasing: fonts are found because the caller (or
  the user's panel config) names them; a missing file is skipped, an
  empty stack still shapes (tofu-only) instead of failing.
- System font *management* (per-user installs, fontconfig aliases like
  "sans-serif") is out of scope; M4 packaging decides the default font
  path list.
- Complex shaping (Arabic/Indic, ligatures, emoji sequences) remains
  unsupported; if an M4+ surface needs it, that is a new ADR (swash or
  rustybuzz class dependency, re-run of the §11 budget review).
- The 5x7 bitmap font stays for the launcher/panel ASCII paths; this
  stack is additive, not a replacement.
