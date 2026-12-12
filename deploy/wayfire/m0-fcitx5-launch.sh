#!/usr/bin/env bash
# Session-aware fcitx5 launcher for systemd --user fcitx5.service.
# Works seamlessly in BOTH Wayland (M0 Glass / Wayfire) and X11 (XFCE) sessions:
# - On Wayland: waits for a live Wayland socket, picks up DISPLAY (XWayland) if
#   available, clears stale X11 XAUTHORITY cookies, and launches fcitx5 --replace
#   with both Wayland IM v2 and XWayland XIM support.
# - On X11/XFCE: preserves the original LightDM ~/.Xauthority readiness wait on
#   DISPLAY=:0 before launching fcitx5 --replace.
set -euo pipefail

RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"

wayland_socket_alive() {
    local sock="$1"
    [ -S "$sock" ] || return 1
    python3 - "$sock" <<'PY' >/dev/null 2>&1
import socket, sys
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(0.5)
try:
    s.connect(sys.argv[1])
finally:
    s.close()
PY
}

find_live_wayland_display() {
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then
        if wayland_socket_alive "$RUNTIME_DIR/$WAYLAND_DISPLAY"; then
            printf '%s\n' "$WAYLAND_DISPLAY"
            return 0
        fi
    fi
    local cand
    for cand in "$RUNTIME_DIR"/wayland-*; do
        [ -S "$cand" ] || continue
        if wayland_socket_alive "$cand"; then
            basename "$cand"
            return 0
        fi
    done
    return 1
}

read_systemd_env_var() {
    local key="$1"
    command -v systemctl >/dev/null 2>&1 || return 0
    systemctl --user show-environment 2>/dev/null | sed -n "s/^${key}=//p" | head -n1 || true
}

start_wayland() {
    local wl_disp="$1"
    export WAYLAND_DISPLAY="$wl_disp"
    export XDG_SESSION_TYPE="wayland"
    # Pick up XWayland DISPLAY from systemd user environment if Wayfire exported it.
    if [ -z "${DISPLAY:-}" ]; then
        local sd_disp
        sd_disp="$(read_systemd_env_var DISPLAY)"
        if [ -n "$sd_disp" ]; then
            export DISPLAY="$sd_disp"
        fi
    fi
    # Clear stale X11 ~/.Xauthority cookie ONLY when targeting XWayland (not :0).
    if [ "${DISPLAY:-}" != ":0" ] && [ "${XAUTHORITY:-}" = "$HOME/.Xauthority" ]; then
        unset XAUTHORITY
    fi
    exec /usr/bin/fcitx5 --replace
}

start_x11() {
    local x_disp="$1"
    local x_auth="$2"
    export DISPLAY="$x_disp"
    export XAUTHORITY="$x_auth"
    # Keep WAYLAND_DISPLAY if a secondary Wayfire VT is also live so fcitx5
    # serves BOTH X11 (:0) and Wayland concurrently without breaking X11/IOR.
    if wl_disp="$(find_live_wayland_display)"; then
        export WAYLAND_DISPLAY="$wl_disp"
    else
        unset WAYLAND_DISPLAY
    fi
    exec /usr/bin/fcitx5 --replace
}

# Wait up to 30s for the active session's display (respecting explicit X11 vs Wayland).
i=0
while [ "$i" -lt 300 ]; do
    sess_type="${XDG_SESSION_TYPE:-$(read_systemd_env_var XDG_SESSION_TYPE)}"
    if [ "$sess_type" != "x11" ] && wl_disp="$(find_live_wayland_display)"; then
        # Give Wayfire a brief moment (up to 1s) to export DISPLAY via env_sync
        # if it was not yet in our environment.
        if [ -z "${DISPLAY:-}" ]; then
            j=0
            while [ "$j" -lt 10 ]; do
                sd_disp="$(read_systemd_env_var DISPLAY)"
                if [ -n "$sd_disp" ]; then
                    export DISPLAY="$sd_disp"
                    break
                fi
                sleep 0.1
                j=$((j + 1))
            done
        fi
        start_wayland "$wl_disp"
    fi

    if [ "$sess_type" != "wayland" ]; then
        x_disp="${DISPLAY:-$(read_systemd_env_var DISPLAY)}"
        x_disp="${x_disp:-:0}"
        x_auth="${XAUTHORITY:-$HOME/.Xauthority}"
        if DISPLAY="$x_disp" XAUTHORITY="$x_auth" /usr/bin/timeout 1 /usr/bin/xdpyinfo >/dev/null 2>&1; then
            start_x11 "$x_disp" "$x_auth"
        fi
    fi

    sleep 0.1
    i=$((i + 1))
done

echo "m0-fcitx5-launch: neither Wayland nor X11 display ready after 30s" >&2
exit 1
