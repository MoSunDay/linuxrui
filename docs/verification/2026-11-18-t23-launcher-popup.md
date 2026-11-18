# Verification: T2.3 Slint launcher popup maps, navigates, and spawns

- Date: 2026-11-18
- Component: `m0-launcher` (Slint software-rendered popup on a layer-shell
  Overlay surface); batch also covers the `m0-panel` repaint fixes
- Harness: `scripts/sway-headless-launcher.sh` (new), `scripts/sway-headless-panel.sh` (re-run)
- Host: Ubuntu 22.04, sway 1.7, headless + pixman, unprivileged session user

## What was run

```
cargo build -p m0-launcher -p m0-panel --locked --offline
bash scripts/sway-headless-launcher.sh \
  /data/caches/opencoder-target/debug/m0-launcher \
  /tmp/final-launcher        # evidence copied to docs/evidence/0004-*
bash scripts/sway-headless-panel.sh \
  /data/caches/opencoder-target/debug/m0-panel \
  /tmp/final-panel
```

The launcher harness runs two sway sessions against five fixture desktop
entries. Session A injects `Down,Down,sleep1.2,Enter` (arrival delay 2500 ms)
through the same keysym seam real keyboards use, screenshots at 1.5 s and
3.0 s, and checks the spawned `touch` marker. Session B injects `Escape` and
screenshots before/after exit.

## Results

| Check | Result |
| --- | --- |
| Session A exit code (activate + quit) | 0 |
| Session B exit code (Escape + quit) | 0 |
| Selection accent band on row 0 in shot 1 | yes (`initial_band`) |
| Selection band still rendered in shot 2 | yes (`selected_band`) |
| Band moved ≥ 2 rows between shots (≥ 44 px) | yes (`band_moved_two_rows`) - double-buffered commits work |
| Text ink inside popup | yes (`text_ink`) |
| Popup visible pre-Escape | yes (`popup_b_visible`) |
| Popup gone post-Escape | yes (`popup_b_closed`) |
| Activation ran through `launch-core` | yes - `SPAWN_OK program=touch pid=…`, `INJECT_PLAN keys=3` |
| Spawned child reaped | yes - `SPAWNED=1 REAPED=1 FAILED=0`, `REAPED_ALL=true` |
| Marker file touched | yes (`MARKER=yes`) |
| FOCUS badge | observed off - sway 1.7 headless seats expose no keyboard capability, so no `keyboard_focus_enter` arrives; badge stays informational by design |
| Harness exit code | 0 (`PIXEL_AUDIT=pass(6/6)`) |

### m0-panel re-verification (repaint fixes)

Two latent bugs were found by this probe and fixed: (1) the single-buffer
release deadlock - wlroots releases a wl_shm buffer only when the *next*
commit replaces it, so frame 1 froze repaints (now a two-slot pool, as in
the launcher); (2) event starvation - the loop used `dispatch_pending`,
which never reads the socket (now `event_queue.roundtrip()` per 50 ms tick).
`has_free_slot()` now treats an empty slot list as free.

| Check | Result |
| --- | --- |
| Panel harness | PASS (`PIXEL_AUDIT=pass(4/4)`) |
| Minute-boundary redraw (clock ticks) | yes - diff bbox `(0,0,1280,42)`, 53760 px changed between two screenshots spanning a minute boundary |

## Quality gates in the same batch

- `cargo test --workspace --locked --offline`: green (launcher adds 16 unit
  tests: xkeysym→KeyAction mapping, key→Slint text, inject plan parsing,
  desktop-entry scan/filter/leven-scored search ranking, spawn success/
  failure paths, pixel audit helpers).
- `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`: clean.
- `cargo fmt --all --check`: clean.

## Evidence files

Copied from `/tmp/final-launcher` under `docs/evidence/`:

- `0004-launcher-a-initial.png` - shot 1: popup with selection on row 0
- `0004-launcher-a-selected.png` - shot 2: selection band two rows down
- `0004-launcher-b-visible.png` - session B before Escape
- `0004-launcher-b-after-exit.png` - session B after exit (popup gone)
- `0004-launcher-summary.txt` - harness verdict lines
- `0004-launcher-a.log` / `0004-launcher-b.log` - launcher stdout (INJECT_PLAN, SPAWN_OK, reap counts)
- `0004-launcher-sway.log` - sway startup log
