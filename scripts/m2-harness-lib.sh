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

# Chip-zone audit: center-left window buttons between [Apps] (~x 95) and
# the right-hand system/tray pills (~x min(600, w-420)).
# expect=none -> zone must be empty; expect=chips -> chip ink present;
# expect=chips_underline -> ink plus the active tab bottom accent indicator.
audit_chips() { # audit_chips <png> <none|chips|chips_underline>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
text, dim = (242, 245, 250), (165, 177, 198)
def near(c, ref, tol=36):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120
zx0, zx1 = 95, max(200, min(600, w - 420))
ink = under = 0
for y in range(4, panel_h - 2):
    for x in range(zx0, zx1, 2):
        c = im.getpixel((x, y))
        if near(c, text) or near(c, dim):
            ink += 1
        if y >= panel_h - 8 and is_accent(c):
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

# Tray-zone audit (T4.3): SNI text chips render in GlassPalette::dark accent
# (#5298f8) directly to the left of the CPU/MEM pill. Locate the CPU micro-bar
# (4px blue vertical bar on the right-hand sysload pill) and scan strictly left
# of it so the check works identically with or without a laptop brightness pill.
audit_tray() { # audit_tray <png> <none|accent>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120 and g < 165
# Cluster accent columns between [Apps] (x>=120) and right-side Clock/Power (w-220).
# The CPU micro-bar is <= 4px wide (and the cyan MEM micro-bar has g >= 165,
# separated by >= 8px); a text SNI tray chip ("Mock Tray" / "SNIA") spans >= 14px
# with inter-glyph gaps <= 6px and sits strictly left of the sysload pill.
cols = []
for x in range(120, max(121, w - 220)):
    hits = sum(1 for y in range(4, panel_h - 4) if is_accent(im.getpixel((x, y))))
    if hits > 0:
        cols.append((x, hits))
clusters = []
for x, hits in cols:
    if not clusters or x > clusters[-1][1] + 6:
        clusters.append([x, x, hits])
    else:
        clusters[-1][1] = x
        clusters[-1][2] += hits
tray_clusters = [c for c in clusters if (c[1] - c[0]) >= 14 and c[2] >= 20]
ink = sum(c[2] for c in tray_clusters)
if expect == "none":
    checks = {"zone_empty": ink < 10}
else:
    checks = {"accent_ink": ink >= 20}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",ink={ink}")
PY
}

# Chip locator (T4.4): horizontal center of the leftmost SNI tray chip cluster
# (width >= 14px); the menu popup opens below it on left-click.
chip_x_of() { # chip_x_of <png>
  python3 - "$1" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, panel_h = sys.argv[1], int(sys.argv[2])
im = Image.open(png).convert("RGB")
w, h = im.size
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120 and g < 165
cols = []
for x in range(120, max(121, w - 220)):
    hits = sum(1 for y in range(4, panel_h - 4) if is_accent(im.getpixel((x, y))))
    if hits > 0:
        cols.append((x, hits))
clusters = []
for x, hits in cols:
    if not clusters or x > clusters[-1][1] + 6:
        clusters.append([x, x, hits])
    else:
        clusters[-1][1] = x
        clusters[-1][2] += hits
tray_clusters = [c for c in clusters if (c[1] - c[0]) >= 14 and c[2] >= 20]
print((tray_clusters[0][0] + tray_clusters[0][1]) // 2 if tray_clusters else -1)
PY
}

# Menu popup audit (T4.4): frosted-glass menu below bar at chip_x with
# dark glass fill, row text and — under the cursor — an accent_soft hover pill.
audit_menu() { # audit_menu <png> <open|hover|none> <chip_x>
  python3 - "$1" "$2" "$3" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, chip_x, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
im = Image.open(png).convert("RGB")
w, h = im.size
text, dim = (242, 245, 250), (165, 177, 198)
def near(c, ref, tol=36):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
def is_dark_glass(c):
    r, g, b = c
    return r < 48 and g < 54 and b < 68 and b >= r
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120
x0, x1 = max(0, chip_x - 80), min(w, chip_x + 360)
y0, y1 = panel_h + 4, min(h, panel_h + 180)
acc = fill = txt = 0
for y in range(y0, y1, 2):
    for x in range(x0, x1, 2):
        c = im.getpixel((x, y))
        if is_accent(c):
            acc += 1
        elif is_dark_glass(c):
            fill += 1
        elif near(c, text) or near(c, dim):
            txt += 1
if expect == "none":
    checks = {"unmapped": fill < 120 and acc < 25}
elif expect == "hover":
    checks = {"mapped": fill > 400, "hover_band": acc > 300}
else:
    checks = {"mapped": fill > 400, "text": txt > 10}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",accent={acc},fill={fill},text={txt}")
PY
}

# Notification-popup audit (T4.5): frosted-glass Top|RIGHT card below the bar
# (width ~400px, right margin 12px) with a 3px left accent strip and accent_soft hover.
audit_notify() { # audit_notify <png> <present|hover|none>
  python3 - "$1" "$2" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, expect, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
text, dim = (242, 245, 250), (165, 177, 198)
def near(c, ref, tol=36):
    return all(abs(a-b) <= tol for a, b in zip(c, ref))
def is_dark_glass(c):
    r, g, b = c
    return r < 48 and g < 54 and b < 68 and b >= r
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120
x0, x1 = max(0, w - 430), w - 2
y0, y1 = panel_h + 4, min(h, panel_h + 240)
ink = acc = 0
for y in range(y0, y1, 2):
    for x in range(x0, x1, 2):
        c = im.getpixel((x, y))
        if is_accent(c):
            acc += 1
        elif is_dark_glass(c) or near(c, text) or near(c, dim):
            ink += 1
if expect == "none":
    checks = {"unmapped": ink < 120 and acc < 10}
elif expect == "hover":
    checks = {"mapped": ink > 300, "band": acc > 800}
else:
    checks = {"card": ink > 300, "border": acc > 20}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()) + f",ink={ink},accent={acc}")
PY
}
