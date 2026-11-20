# Compositor keybindings for the launcher (M1, §4.1/§6.1)

The launcher's single-instance entry is `--toggle`: the first call opens
the popup, a second call forwards the toggle intent to the live owner and
exits (§5.3, ADR 0006). Bindings should follow two rules:

1. **Trigger on release, not press.** A held key must not queue a burst
   of toggles; release semantics keep one physical press to one toggle.
2. **Auto-repeat stays off.** Where the compositor repeats bindings,
   disable it for this binding. The app additionally dedups serially
   (a toggle arriving while the owner is already closing is dropped,
   `SINGLETON_CLOSING_DEDUP`), so a misbehaving binding degrades to a
   no-op — never to a surface flicker or a stacked surface.

## Sway (1.7)

```
# ~/.config/sway/config — release-triggered launcher toggle
bindsym --release $mod+d exec m0-launcher --toggle
```

- `--release` fires when the key goes up: one press, one toggle, and a
  held `$mod+d` cannot auto-repeat the binding.
- sway (1.7 included) does not auto-repeat `bindsym` actions by default;
  there is no `--repeat` flag to avoid. The `--release` form is still
  recommended as the explicit "no repeat" contract.
- The `exec`'d invocation inherits the compositor environment; if the
  binding was launched with an activation token in `$XDG_ACTIVATION_TOKEN`
  (e.g. by a desktop-environment launcher), it is forwarded to the owner
  and consumed at most once (ADR 0006 #5).

## labwc

```xml
<!-- ~/.config/labwc/rc.xml -->
<keybind key="W-d">
  <action name="Execute" command="m0-launcher"><argument>--toggle</argument></action>
</keybind>
```

- labwc keybinds fire once per press and are not auto-repeated; there is
  no repeat knob to turn off.
- If your labwc version supports `onRelease="yes"` on `<keybind>`, prefer
  it for the same one-press-one-toggle contract as sway's `--release`.
- The `<argument>` form avoids quoting surprises; plain
  `command="m0-launcher --toggle"` works as well.

## Verifying the wiring (harness)

`scripts/sway-headless-launcher.sh` run F exercises exactly this contract
without a real keyboard: a resident owner, a second `--toggle` that
forwards and exits 0, an IME-safe owner close, and a third `--toggle`
that reopens. Run G proves the `kill -9` self-heal path a broken binding
storm could otherwise hit.
