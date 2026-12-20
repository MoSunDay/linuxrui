#!/usr/bin/env bash
# Thin compatibility wrapper for native Wayland CUI launcher (m0-xconsoler / xconsoler).
# Preserves the /usr/local/bin/m0-xconsoler-toggle entry point for external scripts
# and user bindings without any X11/XWayland or terminal-wrapper helpers.
set -euo pipefail

resolve_bin() {
    if [ -n "${M0_XCONSOLER_BIN:-}" ] && [ -x "$M0_XCONSOLER_BIN" ]; then
        printf '%s\n' "$M0_XCONSOLER_BIN"
        return 0
    fi
    for candidate in m0-xconsoler xconsoler; do
        if command -v "$candidate" >/dev/null 2>&1; then
            command -v "$candidate"
            return 0
        fi
    done
    return 1
}

BIN="$(resolve_bin)" || {
    echo "m0-xconsoler-toggle: neither m0-xconsoler nor xconsoler found in PATH" >&2
    exit 127
}

if [ "$#" -gt 0 ]; then
    exec "$BIN" "$@"
fi
exec "$BIN" --toggle --close-on-focus-loss
