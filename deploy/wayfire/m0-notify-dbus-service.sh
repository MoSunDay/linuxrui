#!/usr/bin/env bash
# Session-aware org.freedesktop.Notifications D-Bus activation wrapper:
# - Under Wayland (m0-glass): prevents D-Bus from auto-spawning xfce4-notifyd + xfconfd
#   if an app emits a notification before m0-panel claims org.freedesktop.Notifications.
# - Under X11 (XFCE): delegates transparently to xfce4-notifyd.
set -euo pipefail

if [ -n "${WAYLAND_DISPLAY:-}" ] || [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
    if ! pgrep -x m0-panel >/dev/null 2>&1; then
        exec /usr/local/bin/m0-panel
    fi
    # m0-panel is already starting and will claim org.freedesktop.Notifications momentarily.
    sleep 1
    exit 0
fi

exec /usr/lib/x86_64-linux-gnu/xfce4/notifyd/xfce4-notifyd
