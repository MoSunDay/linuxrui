#!/usr/bin/env bash
# M2 harness segments (task-per-segment; sway-headless-panel.sh keeps the
# M1/T2.2 bar regression, this script carries the M2 acceptance flows).
#
# Usage: sway-headless-m2.sh <segment> <panel-bin> <client-bin> <outdir>
# Segments:
#   tasklist   T4.2: wlr-foreign-toplevel adapter — appearance/disappearance,
#             chip pixels, geometry reconfigure, output hot-plug.
# Requires: sway, swaymsg, grim, python3 with PIL, root (m0run) like the
# other headless scripts.
set -euo pipefail

SEGMENT=${1:?usage: sway-headless-m2.sh <segment> <panel-bin> <client-bin> <outdir>}
PANEL_BIN=${2:?panel binary}
CLIENT_BIN=${3:?m2-toplevel-client binary}
OUTDIR=${4:?output dir}
PANEL_BIN=$(readlink -f "$PANEL_BIN")
CLIENT_BIN=$(readlink -f "$CLIENT_BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")
PANEL_H=42

RUN=/tmp/m2-harness-$$
mkdir -p "$RUN/xdg"
chmod 700 "$RUN/xdg"
cp "$PANEL_BIN" "$RUN/panel"
cp "$CLIENT_BIN" "$RUN/client"
cat > "$RUN/config" <<'CFG'
output HEADLESS-1 mode 1280x800
CFG

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"
DISPLAY_NAME="m2-sway-$$"

if [ "$(id -u)" -eq 0 ]; then
  id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
  chown -R m0run:m0run "$RUN" "$OUTDIR"
  as_user() {
    runuser -u m0run -- env \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-$DISPLAY_NAME}" \
      "$@"
  }
else
  as_user() {
    env XDG_RUNTIME_DIR="$XDG" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman SWAYSOCK="$SOCK" WAYLAND_DISPLAY="${WL_SOCK:-$DISPLAY_NAME}" "$@"
  }
fi

cleanup() {
  kill "${PANEL_PID:-0}" "${CLI1_PID:-0}" "${CLI2_PID:-0}" 2>/dev/null || true
  as_user swaymsg -q exit 2>/dev/null || true
  sleep 1
  rm -rf "$RUN"
}
trap cleanup EXIT

as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
SWAY_PID=$!
for _ in $(seq 1 150); do [ -S "$SOCK" ] && break; sleep 0.1; done
[ -S "$SOCK" ] || { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; exit 1; }
WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
[ -n "$WL_SOCK" ] || { echo "no wayland socket" | tee -a "$OUTDIR/summary.txt"; exit 1; }

wait_log() { # wait_log <pattern> <file> <tries>
  local pat=$1 file=$2 tries=${3:-60}
  for _ in $(seq 1 "$tries"); do
    grep -q "$pat" "$file" 2>/dev/null && return 0
    sleep 0.25
  done
  return 1
}

wait_log_count() { # wait_log_count <pattern> <file> <min-count> <tries>
  local pat=$1 file=$2 want=$3 tries=${4:-60}
  for _ in $(seq 1 "$tries"); do
    [ "$(grep -c "$pat" "$file" 2>/dev/null || echo 0)" -ge "$want" ] && return 0
    sleep 0.25
  done
  return 1
}

shot() { # shot <name>
  as_user grim -o HEADLESS-1 "$OUTDIR/$1.png" 2>>"$OUTDIR/sway.log"
}

# Chip-zone audit: the strip between the fixed label (~x 430) and the clock
# (~x w-190). expect=none  -> zone must be empty; expect=chips -> chip ink
# present; expect=chips_underline -> ink plus the accent underline of the
# activated window.
audit_chips() { # audit_chips <png> <none|chips|chips_underline>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
text, dim, accent, bg = (232,234,240), (140,145,155), (54,104,158), (22,24,29)
def near(c, ref, tol=28):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
zx0, zx1 = 430, max(441, w - 190)
ink = under = 0
for y in range(4, panel_h - 4):
    for x in range(zx0, zx1, 2):
        c = im.getpixel((x, y))
        if near(c, text) or near(c, dim):
            ink += 1
        if y >= panel_h - 6 and near(c, accent):
            under += 1
if expect == "none":
    checks = {"zone_empty": ink < 10 and under < 10}
elif expect == "chips":
    checks = {"chip_ink": ink > 40}
else:
    checks = {"chip_ink": ink > 40, "underline": under > 10}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",ink={ink},under={under}")
PY
}

case "$SEGMENT" in
tasklist)
  as_user "$RUN/panel" >"$OUTDIR/panel.log" 2>&1 &
  PANEL_PID=$!
  wait_log "TASKLIST_OK" "$OUTDIR/panel.log" 20 || { echo "FAIL: no TASKLIST_OK" | tee "$OUTDIR/summary.txt"; exit 2; }
  shot initial-empty
  EMPTY_AUDIT=$(audit_chips "$OUTDIR/initial-empty.png" none)

  # A: one window appears with a deterministic app_id.
  as_user "$RUN/client" --title "M2 WIN ALPHA" --app-id org.m0.alpha --hold-secs 120 >"$OUTDIR/client-a.log" 2>&1 &
  CLI1_PID=$!
  wait_log "TASKLIST_CHANGED n=1" "$OUTDIR/panel.log" 40 || { echo "FAIL: window A never arrived" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5  # settle: output_enter/state/done + one 50ms tick redraw
  shot one-window
  ONE_AUDIT=$(audit_chips "$OUTDIR/one-window.png" chips_underline)

  # B: second window -> two chips.
  as_user "$RUN/client" --title "M2 WIN BETA" --app-id org.m0.beta --hold-secs 120 >"$OUTDIR/client-b.log" 2>&1 &
  CLI2_PID=$!
  wait_log "TASKLIST_CHANGED n=2" "$OUTDIR/panel.log" 40 || { echo "FAIL: window B never arrived" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot two-windows
  TWO_AUDIT=$(audit_chips "$OUTDIR/two-windows.png" chips_underline)

  # C: first window disappears -> model drops it (a *second* n=1 line;
  # the first one came from window A's arrival).
  # Compositor-side close (xdg toplevel.close): swaymsg kill targets the
  # focused container, which is window A (headless: no focus moves).
  as_user swaymsg -q kill
  wait_log_count "TASKLIST_CHANGED n=1" "$OUTDIR/panel.log" 2 40 || { echo "FAIL: window A never disappeared" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot removed
  REMOVED_AUDIT=$(audit_chips "$OUTDIR/removed.png" chips_underline)

  # D: geometry reconfigure mid-session (output mode change).
  as_user swaymsg -q "output HEADLESS-1 mode --custom 640x400"
  sleep 2
  shot resized
  RESIZED_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)

  # E: output hot-plug mid-session.
  as_user swaymsg -q create_output
  sleep 2
  shot hotplug
  HOTPLUG_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)
  HOTPLUG_OK=$(grep -c "TASKLIST_OK" "$OUTDIR/panel.log")

  {
    echo "PROTOCOL_BOUND=$HOTPLUG_OK"
    echo "AUDIT_EMPTY=$EMPTY_AUDIT"
    echo "AUDIT_ONE=$ONE_AUDIT"
    echo "AUDIT_TWO=$TWO_AUDIT"
    echo "AUDIT_REMOVED=$REMOVED_AUDIT"
    echo "RESIZED_ALIVE=$RESIZED_ALIVE"
    echo "HOTPLUG_ALIVE=$HOTPLUG_ALIVE"
    echo "PANEL_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)"
  } | tee "$OUTDIR/summary.txt"

  [ "${EMPTY_AUDIT%%:*}" = pass ] && [ "${ONE_AUDIT%%:*}" = pass ] \
    && [ "${TWO_AUDIT%%:*}" = pass ] && [ "${REMOVED_AUDIT%%:*}" = pass ] \
    || { echo "FAIL: chip pixel audit"; exit 2; }
  [ "$RESIZED_ALIVE" = yes ] && [ "$HOTPLUG_ALIVE" = yes ] && [ "$HOTPLUG_OK" -ge 1 ] \
    || { echo "FAIL: geometry/hot-plug survival"; exit 2; }
  echo "PASS"
  ;;
*)
  echo "unknown segment: $SEGMENT" >&2; exit 64 ;;
esac
