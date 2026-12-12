#!/usr/bin/env bash
# Unified Firefox launcher:
# - Clears legacy X11-only GDK_DPI_SCALE / GDK_SCALE overrides so Firefox uses
#   the desktop's single scaling source natively without custom workarounds.
set -euo pipefail

unset GDK_DPI_SCALE GDK_SCALE QT_SCALE_FACTOR QT_FONT_DPI QT_AUTO_SCREEN_SCALE_FACTOR

if [ -n "${WAYLAND_DISPLAY:-}" ] || [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
    export MOZ_ENABLE_WAYLAND=1
fi

if [ -x /snap/bin/firefox ]; then
    exec /snap/bin/firefox "$@"
fi
exec firefox "$@"
