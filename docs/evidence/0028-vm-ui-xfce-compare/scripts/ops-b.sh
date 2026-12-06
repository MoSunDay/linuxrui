#!/usr/bin/env bash
# Session B walkthrough (v1.3.0-m4 VM check): XFCE 4.18 facts, on-demand apps,
# then window operations through wmctrl/xdotool + xwd captures; replies go to
# xfce-ops.txt. Order: idle → settings → appfinder → notification → two
# terminals → window ops → show desktop → alt-tab → close.
set -u
. /tmp/m0sess/env-b.sh
cd /tmp/m0sess
LOG=xfce-ops.txt
: > "$LOG"
op() { # op <label> <cmd...>
  local label=$1; shift
  local out rc
  out=$("$@" 2>&1); rc=$?
  printf '%-36s rc=%s reply=%s\n' "$label" "$rc" "$(echo "$out" | tr -d '\n' | cut -c1-140)" | tee -a "$LOG"
}
shot() { xwd -root -silent -out "$1"; echo "shot $1 $(stat -c %s "$1")B" | tee -a "$LOG"; }
facts() { # facts <file> <cmd...>
  local f=$1; shift
  "$@" > "$f" 2>&1; echo "fact $f ($(wc -l < "$f") lines)" | tee -a "$LOG"
}
wid() { xdotool search --onlyvisible --class "${1:-xfce4-terminal}" 2>/dev/null | sed -n "${2}p"; }
wins() { wmctrl -lG 2>&1 | sed 's/^/    /' | tee -a "$LOG"; }
# Apps are launched as their own transient units so they are counted apart
# from the session (the A-side equivalents were spawned by sway in its cgroup).
launch() { sudo systemd-run --unit="$1" --collect -p User=m4 -E DISPLAY=:99 -E LANG=C.UTF-8 \
  -E DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" -E XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
  "${@:3}" >/dev/null 2>&1; sleep "$2"; }

facts wm-xfwm4.txt wmctrl -m
facts desktops.txt wmctrl -d
xdpyinfo 2>/dev/null | grep -E "dimensions|resolution" | tee -a "$LOG"
facts xprop-root.txt xprop -root _NET_SUPPORTING_WM_CHECK _NET_WM_CM_S0 _NET_CURRENT_DESKTOP _NET_NUMBER_OF_DESKTOPS _NET_WORKAREA
op "xfconf xfwm4 use_compositing" xfconf-query -c xfwm4 -p /general/use_compositing
facts xfconf-xfwm4-keys.txt xfconf-query -c xfwm4 -l
facts xfconf-panel.txt xfconf-query -c xfce4-panel -l
facts xfconf-session-values.txt sh -c 'for k in $(xfconf-query -c xfce4-session -l); do printf "%s=%s\n" "$k" "$(xfconf-query -c xfce4-session -p "$k")"; done'
facts xwininfo-tree.txt xwininfo -root -tree
shot b1-idle.xwd

launch xfapp1 4 xfce4-settings-manager
shot b2-settings.xwd
wins
op "systemctl stop xfapp1 (close settings)" sudo systemctl stop xfapp1
launch xfapp2 4 xfce4-appfinder
shot b3-appfinder.xwd
wins
op "systemctl stop xfapp2 (close appfinder)" sudo systemctl stop xfapp2
sleep 2
op "notify-send" notify-send -t 6000 "VM check v1.3.0-m4" "xfce4-notifyd inside the Debian 12 VM"
sleep 2
xwininfo -root -tree 2>/dev/null | grep -i "xfce4-notifyd" | grep -v "10x10" | tee -a "$LOG"
shot b4-notification.xwd
sleep 6

launch xfterm1 3 xfce4-terminal
shot b5-one-terminal.xwd
wins
launch xfterm2 3 xfce4-terminal
shot b6-two-terminals.xwd
wins
W1=$(wid Xfce4-terminal 1); W2=$(wid Xfce4-terminal 2)
printf 'W1=%s W2=%s\n' "$W1" "$W2" | tee -a "$LOG"
op "xdotool windowactivate --sync W2" xdotool windowactivate --sync "$W2"
op "xdotool key super+Right (XTEST, xfwm4 tile)" xdotool key super+Right
sleep 1
shot b7-tile-right-attempt.xwd
wins
# Side-by-side placement by move/resize (xfwm4 has no tiling layout of its own)
op "wmctrl -e W1 -> left half" wmctrl -i -r "$W1" -e 0,0,27,960,1053
op "wmctrl -e W2 -> right half" wmctrl -i -r "$W2" -e 0,960,27,960,1053
sleep 1
wins
shot b8-two-terminals-placed.xwd
op "wmctrl -r W1 -b add,maximized_vert,maximized_horz" wmctrl -i -r "$W1" -b add,maximized_vert,maximized_horz
sleep 1
shot b9-maximized.xwd
wins
op "wmctrl -r W1 -b remove,maximized_vert,maximized_horz" wmctrl -i -r "$W1" -b remove,maximized_vert,maximized_horz
op "wmctrl -r W1 -b add,fullscreen" wmctrl -i -r "$W1" -b add,fullscreen
sleep 1
shot b10-fullscreen.xwd
wins
op "wmctrl -r W1 -b remove,fullscreen" wmctrl -i -r "$W1" -b remove,fullscreen
op "wmctrl -r W1 -b add,shaded" wmctrl -i -r "$W1" -b add,shaded
sleep 1
shot b11-shaded.xwd
wins
op "wmctrl -r W1 -b remove,shaded" wmctrl -i -r "$W1" -b remove,shaded
op "xdotool windowminimize W1" xdotool windowminimize "$W1"
sleep 1
shot b12-minimized.xwd
wins
op "xdotool windowmap W1" xdotool windowmap "$W1"
sleep 1
op "wmctrl -r W1 -t 1 (move to workspace 2)" wmctrl -i -r "$W1" -t 1
op "wmctrl -s 1 (switch to workspace 2)" wmctrl -s 1
sleep 1
shot b13-workspace-2.xwd
wins
op "wmctrl -s 0 (back to workspace 1)" wmctrl -s 0
sleep 1
op "wmctrl -k on (show desktop)" wmctrl -k on
sleep 1
shot b14-show-desktop.xwd
wins
op "wmctrl -k off (undo show desktop)" wmctrl -k off
sleep 1
op "xdotool windowactivate --sync W1" xdotool windowactivate --sync "$W1"
op "xdotool keydown alt+Tab (xfwm4 cycle popup)" xdotool keydown alt+Tab
sleep 1
shot b15-alt-tab-cycle.xwd
op "xdotool keyup alt+Tab" xdotool keyup alt+Tab
sleep 1
op "wmctrl -c W2 (graceful close)" wmctrl -i -c "$W2"
sleep 2
shot b16-after-close.xwd
wins
op "wmctrl -c W1 (graceful close)" wmctrl -i -c "$W1"
sleep 2
wins
facts wm-windows-final.txt wmctrl -lG
echo DONE | tee -a "$LOG"
