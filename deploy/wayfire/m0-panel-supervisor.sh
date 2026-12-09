#!/usr/bin/env bash
# Bounded restart supervisor for m0-panel inside a Wayfire session.
# Automatically restarts m0-panel on unexpected crash (up to 5 restarts within 60s)
# and exits cleanly once WAYLAND_DISPLAY disconnects or Wayfire shuts down.
set -u

BIN="${M0_PANEL_BIN:-m0-panel}"
RESTARTS=0
WINDOW_START="$(date +%s)"

while true; do
    # Stop supervising if compositor socket is gone.
    if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -n "${XDG_RUNTIME_DIR:-}" ]; then
        if [ ! -S "${XDG_RUNTIME_DIR}/${WAYLAND_DISPLAY}" ]; then
            exit 0
        fi
    fi

    "$BIN"
    RC=$?

    # Clean shutdown (0 or SIGTERM=143 / SIGINT=130): do not restart.
    if [ "$RC" -eq 0 ] || [ "$RC" -eq 130 ] || [ "$RC" -eq 143 ]; then
        exit 0
    fi

    NOW="$(date +%s)"
    if [ $((NOW - WINDOW_START)) -gt 60 ]; then
        WINDOW_START="$NOW"
        RESTARTS=0
    fi
    RESTARTS=$((RESTARTS + 1))
    if [ "$RESTARTS" -gt 5 ]; then
        echo "m0-panel-supervisor: crashed $RESTARTS times in 60s, stopping restarts" >&2
        exit "$RC"
    fi
    echo "m0-panel-supervisor: m0-panel exited ($RC), restarting ($RESTARTS/5)..." >&2
    sleep 1
done
