#!/usr/bin/env bash
# T2.3 verification: run m0-launcher (Slint software-rendered popup on a
# wlr-layer-shell Overlay surface) inside a real sway headless session.
#
# Two runs against a fixture app dir:
#   A) --inject-keys "Down,Down,sleep1.2,Enter": proves the popup renders,
#      the selection band follows the Down keys (pixel bands move), Enter
#      launches the selection through launch-core (marker file + SPAWN_OK),
#      and the child is reaped before exit.
#   B) --inject-keys "Escape": proves dismissal closes the popup.
#
# Usage: scripts/sway-headless-launcher.sh <binary> <outdir>
# Requires sway, swaymsg, grim, python3 with PIL, and libxkbcommon.
set -euo pipefail

BIN=${1:?usage: sway-headless-launcher.sh <binary> <outdir>}
OUTDIR=${2:?usage: sway-headless-launcher.sh <binary> <outdir>}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"

# Single source of truth: popup geometry from the crate sources.
SRC_RUNNER="$(dirname "$0")/../crates/m0-launcher/src/runner.rs"
SRC_WAYLAND="$(dirname "$0")/../crates/m0-launcher/src/wayland.rs"
get_const() { sed -n "s/^pub const $2.*= \([0-9][0-9]*\);$/\1/p" "$1" | head -1; }
POPUP_W=$(get_const "$SRC_RUNNER" POPUP_W)
POPUP_H=$(get_const "$SRC_RUNNER" POPUP_H)
MARGIN_TOP=$(get_const "$SRC_WAYLAND" POPUP_MARGIN_TOP)
for v in "$POPUP_W" "$POPUP_H" "$MARGIN_TOP"; do
  [ -n "$v" ] || { echo "cannot extract popup geometry from crate sources" >&2; exit 1; }
done

OUT_W=1280
OUT_H=800

RUN=/tmp/m0-launcher-run-$$
mkdir -p "$RUN/xdg" "$RUN/apps"
chmod 700 "$RUN/xdg"
cp "$BIN" "$RUN/launcher"

# Fixture entries. Names are chosen so the marker app sits at row index 2:
# two Down presses move the selection onto it, Enter must spawn `touch`.
fixture() {
  cat > "$RUN/apps/$1.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$1
Exec=$2
EOF
}
fixture Alacritty "alacritty"
fixture Calculator "gnome-calculator"
fixture M3Marker "touch $RUN/marker-hit"
fixture Terminal "xterm"
fixture Zed "zedit"

echo "output HEADLESS-1 mode ${OUT_W}x${OUT_H}" > "$RUN/config"

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"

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
      WAYLAND_DISPLAY="${WL_SOCK:-wayland-0}" \
      "$@"
  }
else
  as_user() {
    env \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-wayland-0}" \
      "$@"
  }
fi

cleanup() {
  kill "${LAUNCHER_PID:-0}" 2>/dev/null || true
  [ -n "${SWAY_PID:-}" ] && kill "$SWAY_PID" 2>/dev/null || true
  sleep 1
  rm -rf "$RUN"
}
trap cleanup EXIT

as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
SWAY_PID=$!
for _ in $(seq 1 150); do
  [ -S "$SOCK" ] && break
  sleep 0.1
done
[ -S "$SOCK" ] || { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; cat "$OUTDIR/sway.log" >&2; exit 1; }
WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
[ -n "$WL_SOCK" ] || { echo "no wayland socket in $XDG" | tee "$OUTDIR/summary.txt"; exit 1; }

shot() { # shot <outfile>
  as_user grim -o HEADLESS-1 "$1" 2>>"$OUTDIR/sway.log"
}

# ---- Run A: navigate Down, Down, Enter ------------------------------------
LAUNCHER_PID=""
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "Down,Down,sleep1.2,Enter" --inject-delay-ms 2500 \
  >"$OUTDIR/launcher-a.log" 2>&1 &
LAUNCHER_PID=$!
A0=$(date +%s.%N)
sleep_until() { # sleep_until <offset-seconds-from-A0>
  local d
  d=$(echo "$A0 + $1 - $(date +%s.%N)" | bc)
  if [ "$(echo "$d > 0" | bc)" -eq 1 ]; then sleep "$d"; fi
}
sleep_until 1.5 && shot "$OUTDIR/a-initial.png"
sleep_until 3.0 && shot "$OUTDIR/a-selected.png"
wait "$LAUNCHER_PID" || true
RC_A=$?
# Captured before run B's cleanup wipes the marker again.
MARKER=no; [ -f "$RUN/marker-hit" ] && MARKER=yes

# ---- Run B: Escape dismisses ----------------------------------------------
rm -f "$RUN/marker-hit"
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "Escape" --inject-delay-ms 2000 \
  >"$OUTDIR/launcher-b.log" 2>&1 &
LAUNCHER_PID=$!
sleep 1.2
shot "$OUTDIR/b-visible.png" || true
wait "$LAUNCHER_PID" || true
RC_B=$?
shot "$OUTDIR/b-after-exit.png" || true

# ---- Evidence collection ---------------------------------------------------
SPAWN_OK=$(grep -c '^SPAWN_OK program=touch' "$OUTDIR/launcher-a.log" || true)
REAP=$(grep -c '^SPAWNED=1 REAPED=1' "$OUTDIR/launcher-a.log" || true)
INJECT_PLAN=$(grep -c '^INJECT_PLAN keys=3' "$OUTDIR/launcher-a.log" || true)

AUDIT=unknown
if [ -f "$OUTDIR/a-initial.png" ] && [ -f "$OUTDIR/a-selected.png" ]; then
  AUDIT=$(python3 - "$OUTDIR" "$POPUP_W" "$POPUP_H" "$MARGIN_TOP" "$OUT_W" <<'PY'
import sys, os
from PIL import Image

outdir, pw, ph, margin, ow = sys.argv[1], *map(int, sys.argv[2:6])
x0 = (ow - pw) // 2
bg, header, accent = (29, 33, 39), (35, 40, 51), (54, 104, 158)
text_color = (232, 234, 240)

def near(c, ref, tol=14):
    return all(abs(a - b) <= tol for a, b in zip(c, ref))

def accent_band(path):
    """Return (y0, y1) of the accent selection band inside the popup.

    The header divider is accent-colored too but only 2px tall; the
    selection row is a 44px run, so only runs at least 20px tall count.
    """
    im = Image.open(path).convert("RGB")
    runs = []
    run = None
    for y in range(margin, margin + ph):
        hit = any(near(im.getpixel((x, y)), accent) for x in range(x0 + 40, x0 + pw - 40, 6))
        if hit:
            run = [y, y] if run is None else [run[0], y]
        else:
            if run and run[1] - run[0] >= 20:
                runs.append(tuple(run))
            run = None
    if run and run[1] - run[0] >= 20:
        runs.append(tuple(run))
    return runs[0] if len(runs) == 1 else None

def has_text_ink(path):
    im = Image.open(path).convert("RGB")
    hits = 0
    for y in range(margin + 40, margin + ph):
        for x in range(x0, x0 + pw, 4):
            if near(im.getpixel((x, y)), text_color, tol=40):
                hits += 1
    return hits >= 20

def popup_visible(path):
    im = Image.open(path).convert("RGB")
    return near(im.getpixel((x0 + pw // 2, margin + ph // 2)), bg)

a1 = accent_band(os.path.join(outdir, "a-initial.png"))
a2 = accent_band(os.path.join(outdir, "a-selected.png"))
checks = {
    "initial_band": a1 is not None,
    "selected_band": a2 is not None,
    # Two Down presses move the band down by two 48px rows; allow one row of
    # slack for capture timing but require a real move.
    "band_moved_two_rows": a1 is not None and a2 is not None and (a2[0] - a1[0]) >= 44,
    "text_ink": has_text_ink(os.path.join(outdir, "a-initial.png")),
    "popup_b_visible": popup_visible(os.path.join(outdir, "b-visible.png")),
    "popup_b_closed": not popup_visible(os.path.join(outdir, "b-after-exit.png")),
}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()))
PY
  )
fi

{
  echo "RC_A=$RC_A"
  echo "RC_B=$RC_B"
  echo "MARKER=$MARKER"
  echo "SPAWN_OK=$SPAWN_OK"
  echo "REAPED=$REAP"
  echo "INJECT_PLAN=$INJECT_PLAN"
  echo "PIXEL_AUDIT=$AUDIT"
} | tee "$OUTDIR/summary.txt"

case "$AUDIT" in
  pass*) ;;
  *) echo "FAIL: pixel audit did not pass" >&2; exit 2 ;;
esac
[ "$RC_A" = 0 ] && [ "$RC_B" = 0 ] && [ "$MARKER" = yes ] \
  && [ "$SPAWN_OK" = 1 ] && [ "$REAP" = 1 ] && [ "$INJECT_PLAN" = 1 ] \
  || { echo "FAIL: launcher behavior checks did not pass" >&2; exit 3; }
echo "PASS"
