#!/usr/bin/env bash
# Wayland-native global Super+Space / Alt+D toggle bridge for xconsoler.
# Invoked directly by Wayfire [command] so it works globally over BOTH Wayland
# native windows (terminator-rust, foot, firefox, m0-settings) and XWayland.
set -u

BAR_SCRIPT="${HOME}/.local/lib/spacelaunch/spacelaunch-bar.sh"
AUTOCLOSE="${HOME}/.local/lib/spacelaunch/spacelaunch-autoclose.py"
STATE_FILE="${XDG_RUNTIME_DIR:-/tmp}/m0-xconsoler-shown"

ensure_autoclose() {
    if [ -f "$AUTOCLOSE" ] && ! pgrep -f "spacelaunch-autoclose\.py" >/dev/null 2>&1; then
        nohup python3 "$AUTOCLOSE" >>/tmp/spcrelay.log 2>&1 </dev/null &
    fi
}

find_xconsoler_win() {
    command -v xdotool >/dev/null 2>&1 || return 1
    local win=""
    win="$(xdotool search --name '^xconsoler' 2>/dev/null | head -n1 || true)"
    if [ -z "$win" ]; then
        win="$(xdotool search --name '^xcbar$' 2>/dev/null | head -n1 || true)"
    fi
    [ -n "$win" ] && printf '%s\n' "$win"
}

export DISPLAY="${DISPLAY:-:0}"

WIN="$(find_xconsoler_win || true)"
if [ -z "$WIN" ]; then
    if [ -x "$BAR_SCRIPT" ]; then
        ensure_autoclose
        echo "1" > "$STATE_FILE"
        nohup "$BAR_SCRIPT" >>/tmp/spcrelay.log 2>&1 </dev/null &
    fi
    exit 0
fi

# Detect whether the XWayland window is currently mapped (visible) or hidden.
MAP_STATE=""
if command -v xwininfo >/dev/null 2>&1; then
    MAP_STATE="$(xwininfo -id "$WIN" 2>/dev/null | awk -F': ' '/Map State:/{print $2; exit}' || true)"
fi
if [ -z "$MAP_STATE" ] && [ -f "$STATE_FILE" ]; then
    [ "$(cat "$STATE_FILE" 2>/dev/null)" = "1" ] && MAP_STATE="IsViewable" || MAP_STATE="IsUnMapped"
fi

if [ "$MAP_STATE" = "IsViewable" ]; then
    xdotool windowunmap "$WIN" 2>/dev/null || true
    echo "0" > "$STATE_FILE"
else
    ensure_autoclose
    xdotool windowmap "$WIN" windowmove "$WIN" 0 46 windowraise "$WIN" windowfocus --sync "$WIN" 2>/dev/null || true
    echo "1" > "$STATE_FILE"
fi
