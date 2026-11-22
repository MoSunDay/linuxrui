# deploy/ — §10.3 deployment-list examples (T5.6)

Everything here is an **example**, not product: no packaging, install
rule, or release artifact consumes this directory yet (M4 owns the
real deployment list / SBOM / NOTICE pass, plan §12 items 9–10).

| file | what it is |
| --- | --- |
| `m0-settings.desktop` | valid Desktop Entry for launching settings from a menu; icon strategy intentionally deferred to M4 |
| `sway-autostart-example` | commented sway config snippet: the one reference startup path chosen per §10.3 |

## Reference startup path (§10.3)

The plan asks for exactly one reference path with its environment
prerequisites written down; we choose **sway `exec`**:

- `exec m0-panel` at session start (resident bar);
- `m0-settings` stays **on demand** — desktop file or a `bindsym`
  binding; it is a session singleton (`org.m0.Settings`), so a second
  launch exits 0 instead of stacking windows;
- `m0-launcher` stays compositor-hotkey managed.

Prerequisites for any of them: `WAYLAND_DISPLAY` + `XDG_RUNTIME_DIR`
(the Wayland socket) and a session bus (`DBUS_SESSION_BUS_ADDRESS`).
Degrades are documented behavior, not failures: without a bus the panel
drops tray/notifications and settings logs an unenforced singleton.

## Translations story

UI strings live in compiled-in message catalogs — `en` + `zh_CN` are
built into the binaries (m0-settings via its icu fallback chain,
`--lang`/`M0_LANG` override for testing). **No `.mo` files are shipped
or loaded**, so `deploy/` carries no locale payload; desktop-file
translation is the only externalized text (`Name[zh_CN]` above, plain
key/value per the Desktop Entry spec).

Labwc autostart is not provided: one reference path only (§10.3).
