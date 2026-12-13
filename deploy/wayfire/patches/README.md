# Wayfire 0.11 Local Patch Series

Patches applied on top of upstream **Wayfire `v0.11.0`** (`d399023`) for the `/opt/wayfire-0.11` M0 frosted-glass desktop session.

## Patch List

1. [`0001-xwayland-surface-fractional-scale-rounding.patch`](0001-xwayland-surface-fractional-scale-rounding.patch)
   - Rounds fractional XWayland surface geometry symmetrically (`std::lround`) and clips `opaque_region` to render geometry so HiDPI `1.5x` XWayland windows avoid 1px seam/rounding drift.
2. [`0002-pointer-reconcile-pressed-buttons-and-ignore-misc-buttons.patch`](0002-pointer-reconcile-pressed-buttons-and-ignore-misc-buttons.patch)
   - Tracks pressed buttons per `(wlr_pointer*, button)` pair, ignores non-mouse `BTN_MISC` codes (`0x100..0x10f`, e.g. Surface keyboard Fn-Lock `BTN_0`), prunes removed devices, and reconciles stale implicit pointer grabs against live `wlr_pointer` button state.
3. [`0003-seat-preserve-keyboard-on-virtual-keyboard-removal.patch`](0003-seat-preserve-keyboard-on-virtual-keyboard-removal.patch)
   - Fixes `wf::seat_t` clearing `current_keyboard` and `wlr_seat->keyboard` to `NULL` whenever any non-current keyboard (such as a transient `wlr_virtual_keyboard_v1` created by clipboard paste helpers) is destroyed.
   - Prefers non-virtual fallback keyboards on removal/hotplug and keeps `wf::keyboard_t` construction and modifier handling synchronized with `seat->priv->current_keyboard` so probe virtual keyboards never clobber client keymaps.
4. [`0004-input-method-v1-fix-focus-reactivation-and-grab-lifecycle.patch`](0004-input-method-v1-fix-focus-reactivation-and-grab-lifecycle.patch)
   - Uses `view->get_keyboard_focus_surface()` (matching `wl_keyboard` and IM v2) and tracks focus surface destruction to eliminate `xdg_popup` focus flicker and dangling surface pointers.
   - Reactivates `text-input-v3` contexts whose `current_enabled` remained `true` across `leave -> enter`, replaces active contexts cleanly when switching `text_input` instances, initializes focus on newly created `text-input-v1` objects, and ensures `deactivate(true)` disconnects keyboard grab listeners and clears stale keymap pointers on virtual keyboard removal.

## Usage

Apply patches, rebuild, and atomically install `/opt/wayfire-0.11/bin/wayfire` and `libinput-method-v1.so` (safe while a desktop session is running; log out and back in to load the new binary):

```bash
./deploy/wayfire/patches/apply-and-build.sh --install
```

Run the isolated headless protocol verification suite against the installed binary:

```bash
./scripts/wayfire-input-verify/run.sh
```
