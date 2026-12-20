# M0 Frosted-Glass Desktop (Wayfire + m0-shell)

Reversible replacement for XFCE with GPU Kawase backdrop blur (`wayfire`), HiDPI `1.5x` rendering (`2880x1920@120Hz`), and a single-source-of-truth unified font size across all UI stacks.

## Unified Font Size (One Setting Everywhere)

Set `font_size_pt` (default `12 pt` = `16 px` logical @ 96 DPI, matching `terminator-rust`'s `font_size: 16.0`) and `font_family` (default `"Noto Sans"`) in `~/.config/m0/config.toml` or via the **全局统一字号** slider in `m0-settings`. Saving automatically synchronizes:

- `m0-panel`, `m0-xconsoler`, `m0-settings`, notifications, tray & power menus (`inotify` live reload)
- GTK3 & GTK4 (`settings.ini` + live `gsettings`)
- Qt5 & Qt6 (via `QT_QPA_PLATFORMTHEME=gtk3` using system `libqgtk3.so`)
- Wayfire server-side titlebars (`wayfire.ini [decoration]`, live-reloaded)
- `foot` terminal (`foot/foot.ini`)
- XWayland / X11 apps (`xsettingsd` + `xrdb`, `Xft.dpi: 96`)
- `fcitx5` IME candidate popup (`fcitx5/conf/classicui.conf` + `fcitx5-remote -r`)
- `terminator-rust` (`terminator-rust/state.json`)

## Staged Switch Workflow

1. **Pre-flight check (read-only)**:
   ```bash
   ./deploy/switch-to-m0.sh --check
   ```
2. **Stage 1 — Zero-risk nested preview inside XFCE** (isolated temp config, host untouched):
   ```bash
   ./deploy/preview-in-window.sh
   ```
3. **Stage 2 — Install session (keeps XFCE as LightDM default)**:
   ```bash
   ./deploy/switch-to-m0.sh --apply
   ```
   Log out, pick **M0 Glass Desktop (Wayfire)** in LightDM, and test everything.
4. **Stage 4 — Optional default switch** (only after confirming daily usability):
   ```bash
   ./deploy/switch-to-m0.sh --set-default
   ```
5. **Instant rollback (from GUI or TTY)**:
   ```bash
   m0-rollback
   # or: ./deploy/switch-to-m0.sh --rollback
   ```

## Unified Native Wayland Launcher (`m0-xconsoler`)

The top-left **应用 / Apps** pill in `m0-panel` and all global launcher shortcuts activate the self-drawn pure-CUI native Wayland `m0-xconsoler` overlay (zero Slint / GTK / Qt / XWayland / terminal-wrapper helpers):

- **Single-instance IPC**: `$XDG_RUNTIME_DIR/xconsoler-$WAYLAND_DISPLAY.sock` (`toggle` / `show` / `dismiss` / `settings`).
- **Backdrop blur rules**: Wayfire `[blur] blur_by_default` explicitly blurs `m0-xconsoler` / `xconsoler` and explicitly excludes the invisible click-outside catcher `xconsoler-dismiss`.
- **Compatibility wrapper**: `/usr/local/bin/m0-xconsoler-toggle` (installed from `deploy/wayfire/m0-xconsoler-toggle.sh`) remains available as a thin wrapper invoking `m0-xconsoler --toggle --close-on-focus-loss` (falling back to standalone `xconsoler`).

## Key Shortcuts (Unified on `m0-xconsoler`)

| Shortcut | Action |
|---|---|
| `Super+Space` / `Alt+D` / `Alt+F2` / `Alt+F3` / `Super+R` / `Alt+F1` / `Ctrl+Esc` | Toggle `m0-xconsoler` (also via top-left `应用` pill) |
| `Ctrl+Alt+T` / `Super+T` / `Super+Enter` | Terminal (`terminator-rust`, fallback `foot`) |
| `Super+E` / `Super+F` / `Ctrl+Alt+F` | File manager (`/usr/local/bin/m0-file-manager`) |
| `Super+W` | Browser (Chrome / Firefox session-aware HiDPI launcher) |
| `Super+S` | `m0-settings` (Appearance, Display, Audio, Network, Bluetooth, Task Manager) |
| `Ctrl+Shift+Esc` | Native frosted-glass System Monitor popover (`m0-panel` `SIGUSR1`) |
| `Super+P` / `XF86Display` | Display & multi-monitor layout (`wdisplays`) |
| `Ctrl+Alt+Delete` | Toggle Session & Power menu (Settings / Lock / Suspend / Logout / Reboot / Shutdown) |
| `Super+L` / `Ctrl+Alt+L` | Lock screen (`swaylock`) |
| `Ctrl+Alt+A` | Region screenshot to clipboard (`grim` + `slurp` + `wl-copy`) |
| `Print` | Region screenshot saved to `~/Pictures/` |
| `Brightness` / `Volume` media keys | `brightnessctl` / `wpctl` |
| `Super+Shift+R` | Restart `m0-panel` |
| `Ctrl+Alt+Backspace` | Emergency clean exit back to LightDM |
