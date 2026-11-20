# Session deployment notes: bus name and terminal adapter (M1, T3.4)

From T3.4 on the reference deployment expects a **session bus**
(ADR 0007): the launcher singleton owner additionally registers the
well-known name `org.m0.Launcher` on it. The bus is a discovery wrapper
only — toggles and activation-token forwarding still travel over the
per-session unix socket keyed by (runtime dir, Wayland display), so a
bus-less session keeps working; the launcher logs
`DBUS_NAME_DEGRADED name=org.m0.Launcher reason=<token>` and continues
socket-only. Release builds ship without the bus layer (cargo feature
`dbus`, default off); deployments that want the name build with
`--features dbus`.

## Terminal applications (`Terminal=true` desktop entries)

`Terminal=true` entries launch through the terminal configured in the
environment variable `M0_TERMINAL`, tokenized with the same quoting
rules as an `Exec` line (never a shell):

```sh
# e.g. in the sway/session environment
export M0_TERMINAL='foot -e'        # plan: foot -e <entry argv...>
export M0_TERMINAL='kitty --'
```

With `M0_TERMINAL` unset (the default) terminal entries are rejected
with a diagnosable error — the launcher logs
`TERMINAL_ADAPTER_ABSENT env=M0_TERMINAL entry=<desktop-id>` and the
plan fails; no default terminal is fabricated. Field codes (`%f` etc.)
are not valid in `M0_TERMINAL` and are rejected the same way.

## Activation tokens

Launches carry an `xdg-activation-v1` token in `XDG_ACTIVATION_TOKEN`
(ADR 0006); the same value is also exported as `DESKTOP_STARTUP_ID`
for startup-notification compatibility readers (GLib/GTK). A
compositor binding may forward its own token by exporting
`XDG_ACTIVATION_TOKEN` before calling `m0-launcher --toggle`; see
`compositor-keybindings.md`.
