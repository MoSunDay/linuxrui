#!/usr/bin/env bash
# Unified Google Chrome launcher:
# - Clears legacy X11/GTK/Qt scaling env overrides so the compositor's scale is
#   the single scaling source (no --force-device-scale-factor override).
# - Under Wayland (m0-glass): uses native Ozone Wayland + text-input-v3 IME
#   so Fcitx5 Chinese input follows the cursor cleanly.
set -euo pipefail

unset GDK_SCALE GDK_DPI_SCALE QT_SCALE_FACTOR QT_FONT_DPI QT_AUTO_SCREEN_SCALE_FACTOR

if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    exec /usr/bin/google-chrome-stable \
        --ozone-platform-hint=auto \
        --enable-wayland-ime \
        --wayland-text-input-version=3 \
        "$@"
fi

exec /usr/bin/google-chrome-stable "$@"
