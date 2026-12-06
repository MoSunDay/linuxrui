#!/usr/bin/env bash
# Session A walkthrough (v1.3.0-m4 VM check): window operations through the
# sway IPC + grim screenshots; every reply goes to sway-ops.txt.
set -u
. /tmp/m0sess/env-a.sh
cd /tmp/m0sess
LOG=sway-ops.txt
: > "$LOG"
op() { # op <label> <swaymsg args...>
  local label=$1; shift
  local out rc
  out=$(swaymsg "$@" 2>&1); rc=$?
  printf '%-36s rc=%s reply=%s\n' "$label" "$rc" "$(echo "$out" | tr -d '\n' | cut -c1-120)" | tee -a "$LOG"
}
shot() { grim -o HEADLESS-1 "$1"; echo "shot $1 $(stat -c %s "$1")B" | tee -a "$LOG"; }
wins() { swaymsg -t get_tree | python3 /tmp/m0sess/tree.py | grep -E "foot|m0-|workspace" | sed 's/^/    /' | tee -a "$LOG"; }
op "get_version" -t get_version >/dev/null
swaymsg -t get_workspaces | tee -a "$LOG" >/dev/null
shot a1-idle.png
op "exec foot #1" exec foot
sleep 1
op "exec foot #2" exec foot
sleep 2
shot a2-two-windows-tiled.png
wins
op "focus left" focus left
sleep 1
shot a3-focus-left.png
op "move container to workspace 2" move container to workspace 2
op "workspace 2" workspace 2
sleep 1
shot a4-workspace-2.png
wins
op "workspace back_and_forth" workspace back_and_forth
sleep 1
op "floating toggle" floating toggle
sleep 1
shot a5-floating.png
wins
op "resize shrink width 200 px" resize shrink width 200 px
sleep 1
wins
op "fullscreen toggle" fullscreen toggle
sleep 1
shot a6-fullscreen.png
wins
op "fullscreen toggle (back)" fullscreen toggle
op "move to scratchpad" move to scratchpad
sleep 1
wins
op "scratchpad show" scratchpad show
sleep 1
shot a7-scratchpad-show.png
op "move to scratchpad (hide)" move to scratchpad
op "exec m0-settings" exec m0-settings
sleep 2
shot a8-settings.png
wins
op "[app_id=m0-settings] kill" '[app_id="m0-settings"]' kill
sleep 1
op "exec m0-launcher --toggle (open)" 'exec m0-launcher --toggle'
sleep 2
shot a9-launcher.png
wins
op "exec m0-launcher --toggle (close)" 'exec m0-launcher --toggle'
sleep 2
wins
out=$(busctl --address="$DBUS_SESSION_BUS_ADDRESS" call org.freedesktop.Notifications \
  /org/freedesktop/Notifications org.freedesktop.Notifications Notify \
  susssasa{sv}i m0-vm-check 0 "" "VM check v1.3.0-m4" \
  "m0-shell panel serves org.freedesktop.Notifications inside the Debian 12 VM" 0 0 6000 2>&1); rc=$?
printf '%-36s rc=%s reply=%s\n' "busctl Notify" "$rc" "$(echo "$out" | tr -d '\n')" | tee -a "$LOG"
sleep 1
shot a10-notification.png
sleep 6
op "workspace 2" workspace 2
op "kill (foot #1)" kill
sleep 1
wins
op "workspace back_and_forth" workspace back_and_forth
swaymsg -t get_workspaces | tee -a "$LOG" >/dev/null
swaymsg -t get_tree > tree-a-final.json
swaymsg -t get_outputs > outputs-a.json
swaymsg -t get_version > version-a.json
swaymsg -t get_binding_modes > binding-modes-a.json
swaymsg -t get_seats > seats-a.json
swaymsg -t get_config > config-a.json
swaymsg -t get_inputs > inputs-a.json
echo DONE | tee -a "$LOG"
