#!/usr/bin/env bash
# Shared helpers for the M2 headless harness scripts: log waits,
# screenshots and the PIL pixel audits (chips / tray / menu / notify
# zones). Sourced by sway-headless-m2.sh AFTER its as_user/PANEL_H/
# OUTDIR setup — every helper resolves those at call time.

wait_log() { # wait_log <pattern> <file> <tries>
  local pat=$1 file=$2 tries=${3:-60}
  for _ in $(seq 1 "$tries"); do
    grep -q "$pat" "$file" 2>/dev/null && return 0
    sleep 0.25
  done
  return 1
}

wait_log_count() { # wait_log_count <pattern> <file> <min-count> <tries>
  local pat=$1 file=$2 want=$3 tries=${4:-60} n
  for _ in $(seq 1 "$tries"); do
    n=$(grep -c "$pat" "$file" 2>/dev/null || true)
    [ "${n:-0}" -ge "$want" ] && return 0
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

# Tray-zone audit (T4.3): SNI chips render in ACCENT ink, so the count of
# near-ACCENT pixels in the chip text rows is the presence probe. No
# tasklist windows exist in this segment, so the zone is tray-only.
audit_tray() { # audit_tray <png> <none|accent>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
accent, bg = (54,104,158), (22,24,29)
def near(c, ref, tol=28):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
zx0, zx1 = 430, max(441, w - 190)
ink = 0
for y in range(4, panel_h - 6):
    for x in range(zx0, zx1, 2):
        if near(im.getpixel((x, y)), accent):
            ink += 1
if expect == "none":
    checks = {"zone_empty": ink < 10}
else:
    checks = {"accent_ink": ink > 40}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",ink={ink}")
PY
}

# Chip locator (T4.4): leftmost near-ACCENT pixel of the tray chip
# strip; the menu popup is expected to open below it.
chip_x_of() { # chip_x_of <png>
  python3 - "$1" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, panel_h = sys.argv[1], int(sys.argv[2])
im = Image.open(png).convert("RGB")
w, h = im.size
accent = (54,104,158)
def near(c, ref, tol=28):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
found = None
for x in range(430, max(441, w - 190)):
    for y in range(4, panel_h - 6):
        if near(im.getpixel((x, y)), accent):
            found = x
            break
    if found is not None:
        break
print(found if found is not None else -1)
PY
}

# Menu popup audit (T4.4): the popup drops below the bar at chip_x with
# its own BG fill, ACCENT border, row text and — under the cursor — a
# solid ACCENT hover band. `none` expects the region back to desktop.
audit_menu() { # audit_menu <png> <open|hover|none> <chip_x>
  python3 - "$1" "$2" "$3" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, chip_x, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
im = Image.open(png).convert("RGB")
w, h = im.size
accent, bg = (54,104,158), (22,24,29)
text, dim = (232,234,240), (140,145,155)
def near(c, ref, tol=26):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
x0, x1 = max(0, chip_x - 2), min(w, chip_x + 400)
y0, y1 = panel_h, min(h, panel_h + 160)
n = acc = ink = 0
for y in range(y0, y1, 2):
    for x in range(x0, x1, 2):
        c = im.getpixel((x, y))
        n += 1
        if near(c, accent):
            acc += 1
        elif near(c, bg):
            ink += 1
        elif near(c, text) or near(c, dim):
            ink += 1
if expect == "none":
    checks = {"unmapped": ink < 60 and acc < 25}
elif expect == "hover":
    checks = {"mapped": ink > 400, "hover_band": acc > 300}
else:
    checks = {"mapped": ink > 400, "border": acc > 20}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",accent={acc},fill={ink}")
PY
}

# Notification-popup audit (T4.5): a Top|RIGHT card 360 px wide below
# the bar. present -> card fill + accent border; hover -> plus the
# full-width action band; none -> desktop only (move the cursor out of
# the zone first, the sprite reads as text ink).
audit_notify() { # audit_notify <png> <present|hover|none>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
text, dim, accent, bg = (232,234,240), (140,145,155), (54,104,158), (22,24,29)
def near(c, ref, tol=28):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
x0, x1 = w - 362, w - 2
y0, y1 = panel_h + 2, panel_h + 202
ink = acc = 0
for y in range(y0, y1, 2):
    for x in range(x0, x1, 2):
        c = im.getpixel((x, y))
        if near(c, accent):
            acc += 1
        elif near(c, bg) or near(c, text) or near(c, dim):
            ink += 1
if expect == "none":
    checks = {"unmapped": ink < 60 and acc < 10}
elif expect == "hover":
    checks = {"mapped": ink > 300, "band": acc > 800}
else:
    # Even-height cards put the bottom border row on an odd scanline
    # the step-2 grid never samples; the left border column alone
    # yields ~height/2 accent hits (36 for 74 px), so 25 stays robust.
    checks = {"card": ink > 300, "border": acc > 25}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",ink={ink},accent={acc}")
PY
}
