# 2026-11-18 T2.3 Slint Launcher Popup (M0 Desktop Batch)

- Commit: 3946403 (feat), 25ac629 (fix), 0345cc6 (docs); tag v0.3.0-t23-launcher
- 本地代码根: /data2/linuxrui
- Skill: submit

## What & Why

T2.3 was the UI-tech probe for M1: prove Slint's software renderer can drive a
wlr-layer-shell Overlay popup without winit/GL, inside a calloop loop, with the
navigation and activation path verified behaviorally on a headless compositor.
Answer (ADR 0004): yes — the stack is viable and ships as one small crate.

- `crates/m0-launcher` - Slint `MinimalSoftwareWindow` + custom `Platform`,
  Xrgb8888 wl_shm pool, two-slot double buffering (wlroots releases a buffer
  only when the next commit replaces it — single-buffer reuse froze repaints
  after frame 1), calloop loop (`WaylandSource` + 50 ms tick), keysym →
  KeyAction → Slint Key seam with a `--inject-keys` test hook that reuses the
  same seam after translation, desktop-entry scan + Levenshtein-ranked search,
  spawn via `launch-core` with a reaper; 16 unit tests on the pure layers.
- `scripts/sway-headless-launcher.sh` - two-session verification: injected
  `Down,Down,sleep1.2,Enter` moves the pixel-audited selection band two rows
  and spawns a marker-writing child through `launch-core` (SPAWN_OK + REAPED),
  `Escape` dismisses; 6-point pixel audit, geometry constants extracted from
  crate sources.
- `crates/m0-panel` fixes found by the probe: same two-slot buffer pool, and
  per-tick `event_queue.roundtrip()` replacing `dispatch_pending` (which never
  reads the socket — events starved in the kernel buffer and the bar never
  redrew after frame 1). Minute-boundary screenshot diff proves the clock now
  ticks (53760 px changed).
- CI: `libxkbcommon-dev` added; sway-headless job builds and smokes all three
  binaries.

## Tests

| Suite | File | Cases | Command |
|---|---|---|---|
| m0-launcher | crates/m0-launcher/src/{keys,inject,index,spawn,pixels,ui_state}.rs | 16 unit tests: xkeysym→KeyAction mapping, key→Slint text, inject plan parsing, entry scan/filter/search ranking, spawn success/failure, reaper collects real child, pixel audit helpers | `cargo test -p m0-launcher --locked --offline` |
| launcher compositor smoke | scripts/sway-headless-launcher.sh | 6-point pixel audit + SPAWN_OK/REAPED/MARKER behavioral checks | local: PASS (RC_A=0 RC_B=0 MARKER=yes SPAWN_OK=1 REAPED=1 PIXEL_AUDIT=pass 6/6) |
| panel compositor smoke (re-run) | scripts/sway-headless-panel.sh | 4-point pixel audit | local: PASS after repaint fixes |

全量回归 (local, `cargo test --workspace --locked --offline`): 16 suites ok, 105 passed, 1 ignored, 0 failed.

## Verification & Evidence

- Gates: `cargo build --workspace --locked --offline` Finished; `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` Finished (0 warnings); `cargo fmt --all --check` clean.
- Harness re-run after the wayland.rs→seat.rs module split (line-count cap): identical verdict, PIXEL_AUDIT 6/6.
- Evidence: docs/evidence/0004-launcher-{a-initial,a-selected,b-visible,b-after-exit}.png, 0004-launcher-summary.txt, 0004-launcher-{a,b}.log, 0004-launcher-sway.log.
- FOCUS badge observed off in sway-headless (1.7 headless seats expose no keyboard capability); badge is informational by design.

## Line Count Check

- 新文件 <= 400: wayland.rs 334 / runner.rs 299 / seat.rs 113 (split from wayland.rs to stay under cap) / index.rs 189 / spawn.rs 166 / keys.rs 151 / launcher.slint 135 / main.rs 128 / pixels.rs 106 / inject.rs 87 / ui_state.rs 54 / platform.rs 39 / build.rs 3 / sway-headless-launcher.sh 228 -> OK

## Related Docs

- docs/adr/0004-launcher-popup-t23.md (decision: Slint software renderer + layer-shell + calloop viable for M1; records pixel_stride-in-pixels, two-slot buffer-release pattern, panel roundtrip fix)
- docs/adr/0003-layer-shell-panel-t22.md (status: T2.3 landed)
- docs/verification/2026-11-18-t23-launcher-popup.md
- docs/evidence/0004-* (8 files)
- agents/<x> : N/A (repo has no agents/ directory yet)

## Retained / Not Carried

T2.2 panel batch remains green after the repaint fixes (harness re-run PASS,
12 unit tests). This batch is additive except for the two panel bug fixes,
both regressions of nothing user-visible (they fix latent freezes).

## Follow-Up (not blocking)

- M1 launcher design now unlocked by ADR 0004; next step is the M1 plan.
- sway ≥ 1.8 could restore keyboard capability headlessly → re-check FOCUS
  badge and consider asserting it; TREE_HIT hard assert on sway ≥ 1.8 (T2.2 follow-up carried).
- Popup currently fixed-size 480x400 top-anchored; M1 should decide real
  launcher geometry/anchoring and multi-output behavior.
