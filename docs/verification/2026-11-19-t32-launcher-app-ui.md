# Verification: T3.2 launcher app UI — query, navigate, activate, IME-safe dismiss

- Date: 2026-11-19
- Component: `m0-launcher` (query box over the T3.1 ranking core, Desktop
  Actions bar, dual surface modes `--mode overlay|window`, IME-safe
  dismissal, `--inject-text` script seam)
- Harness: `scripts/sway-headless-launcher.sh` (extended to runs A–E)
- Host: Ubuntu 22.04, sway 1.7 (headless + pixman), unprivileged session user

## What was run

```
cargo build -p m0-launcher --locked --offline
bash scripts/sway-headless-launcher.sh \
  /data2/linuxrui/target/debug/m0-launcher \
  /tmp/final-launcher-t32b        # evidence copied to docs/evidence/0005-*
```

Five runs inside one sway session against six fixture desktop entries
(Alacritty, Calculator, M3Marker, Terminal, TextEditor, Zed; M3Marker's
exec is `touch $RUN/marker-hit`):

- **A** `--inject-keys "Down,Down,sleep1.2,Enter"` — navigate two rows,
  activate row 2 (M3Marker), screenshots at 1.5 s / 3.0 s.
- **B** `--inject-keys "Escape"` — dismissal; screenshots before/after.
- **C** `--inject-text "m3,sleep1.2,Enter"` — characters through the real
  slint key path: `edited` → `query-changed` → re-rank → Enter launches
  the sole match (M3Marker) and records frequency.
- **D** headless `--query te` vs `--query te --boost TextEditor.desktop` —
  same-tier frequency flip without a compositor.
- **E** `--inject-text "preedit,fi,sleep1.0,Escape,sleep1.0,Escape"` —
  IME guard: first Escape commits the composition (popup stays), second
  Escape closes it; screenshots at 3.0 s / 4.2 s / after exit.

## Results

| Check | Result |
| --- | --- |
| Run A exit code (navigate + activate + quit) | 0 |
| Run B exit code (Escape dismiss) | 0 |
| Run C exit code (type-to-filter + activate) | 0 |
| Run E exit code (two-Escape IME dismissal) | 0 |
| Selection band on row 0, shot 1 | yes (`initial_band`) |
| Band moved exactly two rows by shot 2 | yes (`band_moved_two_rows`) |
| Typed query `m3` filters the list | yes (`c_filtered_band`, `c_text_ink`) |
| Frequency recorded on activation | yes - `FREQ_RECORDED M3Marker.desktop=1` (run C) |
| Same-tier frequency flip | yes - `Terminal.desktop` → `TextEditor.desktop` head-first after `--boost TextEditor.desktop` (`FLIP=1`) |
| Activation through `launch-core` | yes - `SPAWN_OK program=touch`, child reaped (`SPAWNED=1 REAPED=1`, `REAPED_ALL=true`) |
| Marker touched (runs A and C) | yes (`MARKER=yes`, `MARKER_C=yes`) |
| Popup visible pre-Escape, gone after (runs B, E) | yes (`popup_b_visible/closed`, `e_first_esc_open`, `e_after_exit_closed`) |
| First Escape keeps popup open during composition | yes - shot `e-after-first-esc.png` still shows the popup |
| Pixel audit (9 checks, runs A/B/C/E) | `pass` — all True |
| Harness exit code | 0 (`PASS`) |

## Notes and platform limitations

- **Enter-before-typing regression found and fixed**: the filtered view
  started empty (only `query-changed` populated it), so a bare `Enter`
  silently activated nothing and the popup never quit — the initial T3.2
  harness run hung here. `runner::run` now seeds the filtered view with
  the empty-query identity mapping; runs A/C verified both paths.
- **Desktop IDs keep the `.desktop` suffix** (XDG spec semantics from
  T3.1's `scan::desktop_id_for`): harness expectations use
  `M3Marker.desktop` / `TextEditor.desktop`, matching `FREQ_RECORDED`
  output and `--boost` matching.
- **FOCUS badge** stays informational: sway 1.7 headless seats expose no
  keyboard capability, so no `keyboard_focus_enter` arrives (recorded in
  ADR 0005 #4; same observation as the T2.3 verification).
- **IME semantics** are verified by the ImeGuard state-machine unit tests
  plus harness run E (scripted preedit/commit through the same dispatch
  seam real keys take); live IME protocol testing needs a compositor with
  a text-input implementation, unavailable on this host.

## Quality gates in the same batch

- `cargo test --workspace --locked --offline`: green — 177 tests (m0-launcher
  68; T3.2 adds ime/mode/script/view units and the runner/UI wiring).
- `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`: clean.
- `cargo fmt --all --check`: clean.

## Evidence files

Under `docs/evidence/`, prefix `0005-launcher-*`:

- `a-initial.png` / `a-selected.png` — selection band row 0 → row 2
- `b-visible.png` / `b-after-exit.png` — dismiss before/after
- `c-initial.png` / `c-filtered.png` — `m3` typed, list filtered to one row
- `e-composing.png` / `e-after-first-esc.png` / `e-after-exit.png` —
  composition tint, commit-on-first-Escape (still open), closed after second
- `launcher-{a,b,c,e}.log` — INJECT plans, FREQ_RECORDED, SPAWN_OK, reap counts
- `summary.txt` — harness verdict lines; `sway.log` — compositor log
