# ADR 0014 — Zero-Slint Self-Drawn Pure-CUI Unified Launcher (`m0-xconsoler`)

- Date: 2026-12-20
- Status: **Accepted**
- Scope: `crates/m0-xconsoler`, `crates/m0-panel` (`src/xconsoler_ipc.rs`,
  `pointer_dispatch.rs`, `glass_render.rs`, `tasklist.rs`), `deploy/wayfire/`,
  `deploy/switch-to-m0.sh`, `deploy/migrate-xconsoler.sh`,
  `deploy/packaging/{deb,rpm}`, `scripts/m4/pkg-lib.sh`.
- Supersedes: Slint-based `crates/m0-launcher` (ADR 0004/0005; retained as
  `DEPRECATED` only for legacy CI harness compatibility) and the XWayland
  `xterm` + `xdotool` + `spcrelay` + `spacelaunch-autoclose.py` hotkey bridge.
- Evidence: `scripts/sway-headless-xconsoler.sh` (4/4 headless Wayland E2E
  scenarios + `grim` captures) and `scripts/audit-xconsoler-cui.py` (real
  release metrics, `ldd`, latency, idle wakeups, line-count, security, clippy).

## Context

Prior to this change, LinuxRUI maintained two overlapping launcher stacks:

1. `m0-launcher` (bound to `m0-panel`'s top-left **应用 / Apps** pill and
   `Alt+F2`/`Super+R`): depended on Slint + winit + arboard, producing an
   **11.4 MiB** binary with transitive `x11rb` coupling and no alias/command/
   password/history workflow.
2. Standalone `xconsoler` (bound to `Super+Space`/`Alt+D`): ran inside an
   XWayland `xterm` window glued together by `xdotool`, `xwininfo`, `spcrelay`,
   and a Python 120ms polling script (`spacelaunch-autoclose.py` burning ~0.7%
   CPU continuously), causing clipping, focus-loss issues, and broken Chinese
   IME composition.

Both repositories needed one unified, pure-CUI launcher that renders **without
relying on system UI toolkits/widgets**, runs independently as standalone
`xconsoler`, and integrates cleanly into `linuxrui` via Cargo dependencies
directly connected to the top-left **应用** pill.

## Decision

1. **Direct Cargo Library Integration (Zero Code Fork)**:
   - `xconsoler` is decomposed into three zero-system-widget library crates:
     `xconsoler-core` (pure state, input, IME, matching, `PlatformHooks`),
     `xconsoler-cui` (pure-Rust `fontdb + ab_glyph` + SDF `Argb8888` software
     rasterizer), and `xconsoler-wayland` (Layer-Shell/XDG surface, `wl_shm`
     double buffer, `zwp_text_input_v3`, `xdg-activation-v1`, `calloop` runner,
     and single-instance socket).
   - `linuxrui` adds `crates/m0-xconsoler` referencing those three crates in
     workspace `[workspace.dependencies]` (`default-features = false` on
     `xconsoler-core` to omit `arboard`/`x11rb`). Local development uses path
     dependencies (`../xconsoler-src/crates/...`); CI/release pins `git + rev`
     with optional `.cargo/config.toml` `[patch]` local overrides.
   - `xconsoler` has **zero** dependency on `linuxrui`.
2. **Native LinuxRUI System Fusion inside `m0-xconsoler`**:
   - **Theme & Live Reload**: `theme_bridge.rs` maps `config-core` +
     `glass-ui::palette` & `glass-ui::fonts` into `CuiTheme`/`CuiFontStack`
     (enforcing WCAG contrast and raising opacity floor when `blur = false`);
     `reload.rs` uses zero-polling `config-core::watch` (`inotify`) to push
     `HostSignal::ReloadTheme` / `ReloadFonts` into `calloop`; `blur_bridge.rs`
     synchronizes `ext_background_effect_v1` via `SurfaceHooks`.
   - **Desktop Discovery & Launch Chain**: `app_provider.rs` uses `desktop-entry`
     (`Hidden`/`NoDisplay`/`OnlyShowIn`/`NotShowIn`/`TryExec`/priority shadow +
     cross-locale Chinese/English/pinyin indexing); `activation.rs` +
     `hooks_impl.rs` combine compositor-minted `xdg-activation-v1` tokens with
     a one-shot `TokenVault`, `M0_TERMINAL`, `launch-core::plan_launch`, direct
     non-shell `exec` (`process_group(0)` exporting `XDG_ACTIVATION_TOKEN` +
     `DESKTOP_STARTUP_ID` without logging token values), and non-blocking
     `ChildReaper` (never ignoring `SIGCHLD`).
3. **Top-Left `应用` Pill Direct IPC & Visual State (`m0-panel`)**:
   - `crates/m0-panel/src/xconsoler_ipc.rs` communicates directly with
     `$XDG_RUNTIME_DIR/xconsoler-<WAYLAND_DISPLAY>.sock` via `xc-ipc-1`
     (`toggle` / `dismiss`, `<= 25ms` non-blocking timeout) and falls back to
     cold-starting `m0-xconsoler --toggle --close-on-focus-loss` (then
     standalone `xconsoler`), plus legacy `m0-launcher` socket dismissal.
   - Clicking **应用** toggles `m0-xconsoler` and highlights the pill
     (`pal.pill_active` + `pal.accent`); clicking elsewhere on the panel sends
     `dismiss` (never spawns); `tasklist.rs` filters `m0-xconsoler`,
     `xconsoler`, `xconsoler-dismiss`, and `xcbar`.
4. **Unified Wayfire Rules & Safe Legacy Retirement**:
   - `deploy/wayfire/wayfire.ini` and `deploy/preview-in-window.sh` unify all
     launcher hotkeys (`Super+Space | Alt+D | Alt+F2 | Alt+F3 | Super+R | Alt+F1 | Ctrl+Esc`)
     onto `m0-xconsoler --toggle --close-on-focus-loss`, enable Kawase blur for
     `m0-xconsoler`/`xconsoler`, and **strictly exclude `xconsoler-dismiss`**
     in `blur_by_default`'s negation clause so the transparent click-outside
     backdrop never blurs the desktop.
   - `deploy/wayfire/m0-xconsoler-toggle.sh` (29 lines) preserves the
     `/usr/local/bin/m0-xconsoler-toggle` compatibility entry point with zero
     `xdotool`/`xwininfo`/`spacelaunch` dependencies.
   - `deploy/migrate-xconsoler.sh` idempotently stops `xcspace.service`,
     archives `xconsoler-super-space.desktop` to `.migrated-bak`, terminates
     legacy `spcrelay`/`spacelaunch-autoclose.py`, and strictly preserves
     `~/xconsoler/store.json` & `app-scan.json`.

## Measured Results (2026-12-20, `audit-xconsoler-cui.py`)

| Metric | Legacy Slint `m0-launcher` + `spacelaunch` | New `m0-xconsoler` / `xconsoler` |
| --- | --- | --- |
| Release binary size | 11.4 MiB | **1.74 MiB** (`m0-xconsoler`, **-84.8%**) / **1.89 MiB** (`xconsoler`, **-83.4%**) |
| Shared libs (`ldd`) | `libxkbcommon`, `libfontconfig`, transitive `x11rb` + `xterm`/`xdotool` | Only `libxkbcommon.so.0`, `libgcc_s.so.1`, `libc.so.6` (**0 GTK/Qt/Slint/Cairo/Pango/fontconfig/X11**) |
| Cold open to socket | ~60+ ms | **2.93 ms** |
| Hot `--toggle` IPC | N/A (`xdotool` 50–150 ms) | **3.69 ms** client / **19.05 ms** full roundtrip (`< 40 ms` gate) |
| Idle wakeups & resident RSS | 120ms poll (~0.7% CPU forever) | **0/s** (`calloop` idle) & **0.0 MiB** closed (**96.68 MiB** open with full CJK TTC faces) |
| Workspace tests & clippy | — | **997 passed / 0 failed** across both repos, **0 clippy warnings** |

## Consequences

- `m0-panel`, `m0-xconsoler`, and `m0-settings` now share one pure-Rust font &
  rendering philosophy (`fontdb` + `ab_glyph` + SDF) and one single-source
  `~/.config/m0/config.toml` theme/font live-reload loop.
- `crates/m0-launcher` remains in-tree marked `DEPRECATED` until historic M1/M4
  CI harness scripts finish migrating to `scripts/sway-headless-xconsoler.sh`.
