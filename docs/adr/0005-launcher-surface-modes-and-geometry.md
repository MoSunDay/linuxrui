# ADR 0005: Launcher surface modes, geometry, and the IME seam (T3.2)

- Status: Accepted
- Date: 2026-11-19
- Follows: ADR 0004 (Slint software-rendered launcher popup, T2.3)

## Context

T3.2 turns the T2.3 probe into a launcher app: a query box driving the T3.1
ranking core, activation that records launch frequency, an IME-safe close,
and a second surface shape (`--mode window`) that T3.3's persistent process
will build on. Four decisions had to be pinned before writing the UI:
geometry/anchoring, multi-output placement, the window-mode decoration
story, and how IME safety can be verified while the headless harness runs
sway 1.7.

## Decision

1. **Geometry stays what the probe shipped**: 480×400 logical px, top
   anchored with a 96 px margin, horizontally centered by the compositor,
   exclusive zone −1, exclusive keyboard interactivity (overlay mode).
   The popup is deliberately not centered vertically: launchers read as
   top sheets, and the fixed margin keeps the pixel audit's geometry
   single-sourced (`runner::POPUP_*`, `wayland::POPUP_MARGIN_TOP`).
2. **Multi-output: the compositor chooses the output** (layer-shell
   created with output `None`; sway maps it on the seat-focused output at
   map time). Preferred end state is "keyboard's output, else first
   output", but sway-headless single-output runs cannot distinguish the
   rules, so the code keeps the delegation and this ADR records the rule
   as an explicit revisit for T3.4 (xdg-activation batch, which needs a
   multi-output harness anyway).
3. **Window mode = xdg-shell toplevel, no decorations.** sctk 0.19's
   `XdgShell::create_window(..., WindowDecorations::ClientOnly, ...)`,
   title "Applications", app_id `m0-launcher`, min size locked to the
   design size, no client-side decorations drawn (the popup renders its
   own header; a title bar would double it). Floating configures with a
   `None` axis mean "you pick" — we keep 480×400, mirroring the
   layer-shell zero-axis rule from T2.3. Both modes share the one
   wl_shm render path; only configure/close handlers differ
   (`wayland::ShellSurface`).
4. **IME safety is a Rust-side composing guard, not protocol state.**
   `ime::ImeGuard` tracks whether a composition is open; a Dismiss
   (Escape, focus loss) or Submit (Enter) during composition commits the
   preedit text instead of closing/launching. The `--inject-text`
   seam's `preedit`/`commit` steps drive the guard through the same
   input path a real IME would. Wiring `zwp_text_input_v3` is deferred:
   sway 1.7 headless exposes no keyboard capability (the FOCUS badge is
   informational for exactly this reason) and apt (jammy) offers no
   sway ≥ 1.8 — recorded as a platform limitation, not a code decision.
   Real-protocol wiring lands with a sway ≥ 1.8 harness; until then the
   state machine is locked by unit tests and the two-Escape harness run.
5. **Frequency stays in-memory and unthrottled.** Activation calls
   `rank::record_launch` (evidence line `FREQ_RECORDED <id>=<n>`);
   nothing is written to disk and no debouncing exists because the
   popup is one process per invocation. T3.3 (persistent process) must
   re-evaluate both persistence and write-back throttling. Desktop
   Actions do not bump the app's frequency — the table ranks app
   selection, not sub-commands.
6. **Key routing lives in the TextInput's `key-pressed` interceptor.**
   A focused Slint `TextInput` consumes arrows and Return for cursor
   movement before they can bubble, so navigation (Up/Down), submit,
   Escape, and the action-list keys (Right opens, Left/Escape close)
   are intercepted in the TextInput's `key-pressed` callback; rejected
   events keep native editing (insert, backspace, caret). The
   FocusScope keeps the same logic as an unfocused fallback.

## Consequences

- `--mode window` gives T3.3 a resident-process surface without
  layer-shell keyboard grabs competing with the focused app; overlay
  stays the default popup shape.
- Arrow keys while the query input has focus trade caret movement for
  action-list steering (Right opens the action list when the selected
  row has actions). Caret movement remains available via Left and
  mouse; acceptable for a launcher and revisitable if users complain.
- The IME seam is honest about its limit: composition state is
  simulated, not protocol-verified. The guard's semantics (commit on
  first Escape/focus loss, launch only when nothing composes) are the
  contract text-input-v3 wiring must uphold.
- Harness surface grows by three runs (C: type→filter→launch with
  `FREQ_RECORDED`; D: same-tier frequency flip via two `--query` runs;
  E: preedit → first Escape keeps the popup, second closes it).
