# SBOM — m0-shell release

Contents (regenerate with `scripts/m4/sbom-gen.sh`; committed for review):

- `cargo-tree.txt` — dependency graph of the release set
  (`cargo tree --locked -e normal --target x86_64-unknown-linux-gnu`).
- `licenses.txt` — per-crate license inventory: Cargo.lock packages
  (543, incl. 9 workspace crates) joined against the vendored
  sources, exact SPDX expressions, with a summary header.
- `native-libs.md` — dynamic DT_NEEDED closure of the three release
  binaries from the fixed-VM build, with licenses and providers.

Policy checks that consume this data:

- `deny.toml` (cargo-deny): licenses/bans/sources — allow-list derived
  from `licenses.txt`.
- `cargo-audit` (RustSec advisories): see `docs/verification/2026-11-22-t67-*.md`
  for the triage record (2 upstream-pinned ignores with exposure notes,
  8 unmaintained/unsound warnings recorded).
- `NOTICE` (repo root): attribution + Slint license election disclosure.

Gaps by design: vendor-dir contents beyond Cargo.lock (stale versions
from earlier vendoring) are excluded — Cargo.lock is the shipped set.
