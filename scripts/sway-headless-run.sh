#!/usr/bin/env bash
# M0 prototype: run m0-prototype inside a real sway headless Wayland session and
# capture protocol-level proof that its xdg-shell window is mapped.
#
# Usage: scripts/sway-headless-run.sh <binary> <outdir>
# Requires: sway, swaymsg, grim, and an unprivileged "m0run" user (created if
# missing) because sway refuses to run as root.
# Produces in <outdir>:
#   - session-tree.json   swaymsg -t get_tree output containing our window
#   - window.png          screenshot taken while the window is mapped
#   - summary.txt         verdict lines (MAPPED=yes etc.)
#
# T6.3: the session bootstrap (run dir, config, m0run user, sway launch,
# socket discovery, teardown) is delegated to scripts/headless-session.sh.
set -euo pipefail

BIN=${1:?usage: sway-headless-run.sh <binary> <outdir>}
OUTDIR=${2:?usage: sway-headless-run.sh <binary> <outdir>}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"

# shellcheck source=scripts/headless-session.sh
. "$(dirname "$(readlink -f "$0")")/headless-session.sh"

hs_init "$OUTDIR" 1280x800 "m0-sway-run-$$" "m0-sway-$$"
cp "$BIN" "$RUN/app"

as_user() { hs_as_user "$@"; }
trap hs_stop EXIT

HS_RC=0
hs_start "$OUTDIR/sway.log" || HS_RC=$?
[ "$HS_RC" -eq 1 ] && { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; cat "$OUTDIR/sway.log" >&2; exit 1; }
[ "$HS_RC" -eq 2 ] && { echo "no wayland socket in $XDG" | tee -a "$OUTDIR/summary.txt"; exit 1; }
WL_SOCK=$HS_WL_SOCK

as_user "$RUN/app" >"$OUTDIR/app.log" 2>&1 &
APP_PID=$!
hs_register_pids "$APP_PID"

# poll the compositor tree until our window shows up (max ~15s)
MAPPED=no
for _ in $(seq 1 150); do
  # slint/winit leaves app_id unset; identify our toplevel by its window title
  if as_user swaymsg -t get_tree 2>/dev/null | grep -q 'Rust M0 Shell'; then
    MAPPED=yes
    break
  fi
  kill -0 "$APP_PID" 2>/dev/null || break
  sleep 0.1
done

as_user swaymsg -t get_tree > "$OUTDIR/session-tree.json" 2>/dev/null || true
sleep 1

SHOT=no
if [ "$MAPPED" = yes ] && hs_shot "$OUTDIR/window.png"; then
  SHOT=yes
fi

BYTES=0
[ -f "$OUTDIR/window.png" ] && BYTES=$(stat -c%s "$OUTDIR/window.png")

{
  echo "MAPPED=$MAPPED"
  echo "SCREENSHOT=$SHOT"
  echo "PNG_BYTES=$BYTES"
  echo "APP_ALIVE=$(kill -0 "$APP_PID" 2>/dev/null && echo yes || echo no)"
} | tee "$OUTDIR/summary.txt"

[ "$MAPPED" = yes ] || { echo 'FAIL: window never mapped' >&2; exit 2; }
[ "$SHOT" = yes ] || { echo 'FAIL: screenshot failed' >&2; exit 3; }
[ "$BYTES" -gt 5000 ] || { echo 'FAIL: screenshot suspiciously small' >&2; exit 4; }
echo "PASS"
