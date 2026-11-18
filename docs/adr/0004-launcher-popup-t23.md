# ADR 0004: Slint software-rendered launcher popup (T2.3)

- Status: Accepted
- Date: 2026-11-18
- Follows: ADR 0003 (layer-shell panel + pixel-audited verification)

## Context

T2.3 was framed as a *probe*: pick the UI technology for M1's launcher popup
by building the smallest real one. Two questions had to be answered with
running code, not documents: (1) can Slint's software renderer drive a
wlr-layer-shell Overlay surface directly, without winit/GL, inside a calloop
event loop? (2) can navigation + activation be *proven* end to end on a head
less compositor, including the spawn path through `launch-core`?

## Decision

1. **Popup = Slint `MinimalSoftwareWindow` on a layer-shell Overlay
   surface.** `m0-launcher` (sctk 0.19.2 with the `xkbcommon` feature,
   wayland-client 0.31, calloop 0.13 + calloop-wayland-source 0.3) installs
   a custom `slint::platform::Platform` before any component is created,
   renders `ui/launcher.slint` into a wl_shm Xrgb8888 pool through a
   `#[repr(transparent)]` `XrgbPixel` TargetPixel, and commits via
   `zwlr_layer_shell_v1` (Layer=Overlay, anchor TOP, margin-top 96,
   exclusive zone -1, keyboard interactivity Exclusive).
2. **The event loop is calloop** (ADR 0003 debt): `WaylandSource` dispatches
   the protocol queue; a 50ms timer drives housekeeping (configure apply,
   `update_timers_and_animations`, key dispatch, reaping, render).
3. **Key seam for testability.** Real keys arrive as xkb-translated keysyms
   and are mapped `keysym -> KeyAction -> slint Key text`. The test-only
   `--inject-keys` hook reuses the same seam *after* translation (it never
   touches libxkbcommon), so injected `Down,Down,sleep1.2,Enter` exercises
   every line of our own logic; FOCUS badge state stays informational
   because sway-headless seats expose no keyboard capability.
4. **Double-buffered wl_shm commits.** Wlroots releases a wl_shm buffer only
   when the *next* commit replaces it; a single reused buffer therefore
   deadlocks repaints after the first frame (the selection froze on frame 1
   until this was found). The pool holds two slots with per-buffer release
   flags; commits alternate, each releasing the previous slot.
5. **Verification = behavior + pixels.** `scripts/sway-headless-launcher.sh`
   runs two fixture sessions: (A) `Down,Down,sleep1.2,Enter` - screenshots
   prove the accent selection band renders on row 0 and *moves two rows*
   after the injected keys, `SPAWN_OK program=touch` + a marker file prove
   activation ran through `launch-core`, and `REAPED=1` proves the child was
   collected; (B) `Escape` - the popup is visible and then gone after exit,
   exit code 0.

## Consequences

- **The probe answers M1's question: this stack is viable.** Slint's
  software renderer, layer-shell, and calloop compose cleanly; total popup
  footprint is one small crate plus the already-vendored sctk/slint tree.
- **Two latent m0-panel bugs were found and fixed by the probe** (they were
  invisible to the T2.2 single-frame audit): the same single-buffer release
  deadlock, and a starvation bug - the panel's sleep-poll loop called
  `dispatch_pending`, which never reads the socket, so configures/releases
  stayed in the kernel buffer and the bar never redrew after its first
  frame. The panel now uses per-tick `roundtrip` + the two-slot pool; a
  minute-boundary screenshot diff (53760 px changed) proves the clock ticks.
- **CI needs `libxkbcommon-dev`** for the launcher's sctk feature; the
  sway-headless job now builds and smokes all three binaries.
- Slint 1.18 specifics captured for reuse: `slint::platform::software_renderer`
  path, `Key.UpArrow/DownArrow/Return/Escape` names, `render(buffer, stride)`
  takes *pixels* not bytes, `MinimalSoftwareWindow::new(RepaintBufferType)`.
