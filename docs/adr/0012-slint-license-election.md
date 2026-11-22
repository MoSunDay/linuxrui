# ADR 0012 — Slint license election for binary distribution

- Date: 2026-11-22
- Status: **Accepted.**
- Scope: release binaries, `NOTICE`, `deny.toml`, `docs/sbom/licenses.txt`.
- Supersedes: the deferral recorded in ADR 0001 ("license choice … is an M4
  release-time decision").

## Context

The release statically links 13 Slint 1.18.1 crates (slint, slint-build,
slint-macros, i-slint-*) that are triple-licensed:

> GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

`cargo-deny` licenses policy must allow exactly one branch (GPL-3.0-only is
not acceptable for this project's distribution model), and `NOTICE` must carry
the election plus attribution for downstream recipients.

## Decision

Elect **LicenseRef-Slint-Royalty-free-2.0** for the binaries and source
bundles distributed by this project:

- `deny.toml` allow-lists `LicenseRef-Slint-Royalty-free-2.0` (and NOT
  GPL-3.0-only / Software-3.0), so any future dependency swap that pulls
  plain GPL-3.0-only crates fails policy.
- `NOTICE` §2 names all 13 crates, the copyright holder, the three options,
  the election, and the canonical license URL.
- The vendored source bundle retains Slint's LICENSES/ texts verbatim.

## Consequences

- No copyleft obligation propagates to our MIT-licensed application code;
  the royalty-free terms' conditions (retain notices, do not remove license
  identification) are satisfied by `NOTICE` + the intact source bundle.
- Bumping Slint re-opens this ADR: a future Slint version that renames or
  re-terms the royalty-free license must re-run this election before the
  bump can ship (`cargo-deny` will fail on an unknown LicenseRef id, which
  is the intended tripwire).
- Recipients remain free to relicense their own builds under GPL-3.0-only
  if they prefer; our election binds only what we distribute.
