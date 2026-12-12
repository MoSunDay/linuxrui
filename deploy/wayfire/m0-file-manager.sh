#!/usr/bin/env bash
# Session-aware file manager launcher:
# - Under Wayland (m0-glass): launches lightweight non-XFCE pcmanfm (zero xfconfd/Thunar).
# - Under X11 (XFCE): preserves Thunar.
set -euo pipefail

if [ -n "${WAYLAND_DISPLAY:-}" ] && command -v pcmanfm >/dev/null 2>&1; then
    exec pcmanfm "$@"
fi

if command -v thunar >/dev/null 2>&1; then
    exec thunar "$@"
fi

exec pcmanfm "$@"
