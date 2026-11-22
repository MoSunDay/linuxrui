#!/usr/bin/env bash
# T2.2 verification: run m0-panel (wlr-layer-shell top bar) inside a real sway
# headless session and prove the bar is mapped at the top edge with its
# exclusive zone honored.
#
# Usage: scripts/sway-headless-panel.sh <binary> <outdir>
# Requires sway, swaymsg, grim, and python3 with PIL (pixel audit).
#
# T6.3: the session bootstrap (run dir, config, m0run user, sway launch,
# socket discovery, teardown) is delegated to scripts/headless-session.sh.
set -euo pipefail

BIN=${1:?usage: sway-headless-panel.sh <binary> <outdir>}
OUTDIR=${2:?usage: sway-headless-panel.sh <binary> <outdir>}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"

# Single source of truth for the bar height: extract PANEL_HEIGHT from the
# panel source instead of duplicating the constant here.
SRC_MAIN="$(dirname "$0")/../crates/m0-panel/src/main.rs"
PANEL_H=$(sed -n 's/^const PANEL_HEIGHT: u32 = \([0-9][0-9]*\);$/\1/p' "$SRC_MAIN" | head -1)
[ -n "$PANEL_H" ] || { echo "cannot extract PANEL_HEIGHT from $SRC_MAIN" >&2; exit 1; }

# shellcheck source=scripts/headless-session.sh
. "$(dirname "$(readlink -f "$0")")/headless-session.sh"

hs_init "$OUTDIR" 1280x800 "m0-panel-run-$$" "m0-sway-$$"
cp "$BIN" "$RUN/panel"

as_user() { hs_as_user "$@"; }
trap hs_stop EXIT

HS_RC=0
hs_start "$OUTDIR/sway.log" || HS_RC=$?
[ "$HS_RC" -eq 1 ] && { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; cat "$OUTDIR/sway.log" >&2; exit 1; }
[ "$HS_RC" -eq 2 ] && { echo "no wayland socket in $XDG" | tee -a "$OUTDIR/summary.txt"; exit 1; }
WL_SOCK=$HS_WL_SOCK

as_user "$RUN/panel" >"$OUTDIR/panel.log" 2>&1 &
PANEL_PID=$!
hs_register_pids "$PANEL_PID"

sleep 4

as_user swaymsg -t get_tree > "$OUTDIR/session-tree.json" 2>/dev/null || true
TREE_HIT=$(grep -c 'm0-panel' "$OUTDIR/session-tree.json" 2>/dev/null || true)

SHOT=no
hs_shot "$OUTDIR/panel.png" && SHOT=yes

AUDIT=unknown
if [ "$SHOT" = yes ]; then
  AUDIT=$(python3 - "$OUTDIR/panel.png" "$PANEL_H" <<'PY'
import sys
from PIL import Image
path, panel_h = sys.argv[1], int(sys.argv[2])
im = Image.open(path).convert("RGB")
w, h = im.size
bg, accent = (22, 24, 29), (54, 104, 158)
def row_colors(y):
    return {im.getpixel((x, y)) for x in range(0, w, 8)}
# Explicit ink check: label/clock glyphs render in TEXT (#e8ecf1) or
# DIM (#8c919b); "anything not background" would also pass on stray
# pixels. Tolerance covers pixman rounding on blends.
text_color, dim_color = (232, 234, 240), (140, 145, 155)
def near(c, ref, tol=28):
    return all(abs(a - b) <= tol for a, b in zip(c, ref))
ink_rows = range(6, panel_h - 8)
checks = {
    "bg_top": bg in row_colors(5),
    "accent": accent in row_colors(panel_h - 2),
    "text_ink": any(
        near(c, text_color) or near(c, dim_color)
        for y in ink_rows
        for c in row_colors(y)
    ),
    "zone_below": bg not in row_colors(panel_h + 18),
}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()))
PY
  )
fi

BYTES=0
[ -f "$OUTDIR/panel.png" ] && BYTES=$(stat -c%s "$OUTDIR/panel.png")

{
  echo "PANEL_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)"
  echo "TREE_HIT=$TREE_HIT"
  echo "SCREENSHOT=$SHOT"
  echo "PNG_BYTES=$BYTES"
  echo "PIXEL_AUDIT=$AUDIT"
} | tee "$OUTDIR/summary.txt"

case "$AUDIT" in
  pass*) echo "PASS" ;;
  *) echo "FAIL: pixel audit did not pass" >&2; exit 2 ;;
esac
