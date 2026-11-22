#!/usr/bin/env bash
# M4 §9.2 exit/fallback row, launcher half: 100 spawn->ready->exit
# cycles under a held session; afterwards the panel's PSS net growth
# must stay <= 5 MiB and no launcher process may survive.
# Readiness/dismiss per M1 semantics: injected Escape on first frame.
# Usage (in VM, as root): m4-cycles-100.sh <m0-panel> <m0-launcher> <outdir>
set -euo pipefail
[ "$(id -u)" -eq 0 ] || { echo "must run as root"; exit 1; }
PANEL=$(readlink -f "${1:?panel}"); LAUNCHER=$(readlink -f "${2:?launcher}")
OUTDIR=$(readlink -f "${3:?outdir}"); mkdir -p "$OUTDIR"
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=headless-session.sh
. "$DIR/../headless-session.sh"
cp "$LAUNCHER" /tmp/m4-cycle-launcher

hs_init "$OUTDIR" 1920x1080 m4-cyc-$$ m4-cyc-$$
XDG="$HS_XDG"; SOCK="$HS_SOCK"
DBUS_ADDR_FILE="$HS_RUN/bus.addr"
# Bus as the session user (m2 pattern): a root-owned dbus socket is
# unreachable for m0run and the panel then silently degrades to
# no-session-bus — the WRONG scene for §9.2 (SNI/notifyd must be up).
rm -f "$DBUS_ADDR_FILE"
hs_as_user dbus-run-session -- bash -c \
  'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1"; sleep 900' _ "$DBUS_ADDR_FILE" \
  >/dev/null 2>&1 &
for _ in $(seq 1 100); do [ -s "$DBUS_ADDR_FILE" ] && break; sleep 0.1; done
[ -s "$DBUS_ADDR_FILE" ] || { echo "session bus never appeared" > "$OUTDIR/bus-fail.txt"; exit 1; }
export HS_EXTRA_ENV=("DBUS_SESSION_BUS_ADDRESS=$(cat "$DBUS_ADDR_FILE")")
cleanup() { pkill -u m0run -x dbus-run-session 2>/dev/null || true; pkill -u m0run -x dbus-daemon 2>/dev/null || true; hs_stop; pkill -u m0run -x m0-panel 2>/dev/null || true; pkill -u m0run -x m4-cycle-launcher 2>/dev/null || true; }
trap cleanup EXIT
hs_start "$OUTDIR/sway.log" >/dev/null
export WL_SOCK=${HS_WL_SOCK:?}
hs_register_comms m0-panel m4-cycle-launcher
hs_as_user "$PANEL" > "$OUTDIR/panel.log" 2>&1 &
for _ in $(seq 1 100); do grep -q TASKLIST_OK "$OUTDIR/panel.log" && break; sleep 0.2; done
grep -q TASKLIST_OK "$OUTDIR/panel.log" || { echo "panel never ready" > "$OUTDIR/verdict.txt"; exit 1; }
grep -q no-session-bus "$OUTDIR/panel.log" && { echo "INVALID_SCENE panel degraded no-session-bus" > "$OUTDIR/verdict.txt"; exit 1; }
TGID=$({ pgrep -u m0run -x m0-panel || true; } | head -1)

pss() { [ -r /proc/$1/smaps_rollup ] && awk '/^Pss:/{s+=$2}END{print s}' /proc/$1/smaps_rollup || echo -1; }
P0=$(pss "$TGID")
t0=$SECONDS
for i in $(seq 1 100); do
  hs_as_user /tmp/m4-cycle-launcher --inject-keys Escape \
    > "$OUTDIR/launcher-$((i % 10)).log" 2>&1 &
  LP=$!
  for _ in $(seq 1 400); do ! kill -0 "$LP" 2>/dev/null && break; sleep 0.05; done
  if kill -0 "$LP" 2>/dev/null; then
    echo "cycle $i: launcher still alive after 20 s" >> "$OUTDIR/anomalies.txt"
    pkill -9 -u m0run -x m4-cycle-launcher 2>/dev/null || true
  fi
  [ $((i % 10)) -eq 0 ] && pss "$TGID" >> "$OUTDIR/pss-every-10.txt"
done
elapsed=$((SECONDS - t0))
P1=$(pss "$TGID")
left=$({ pgrep -u m0run -x m4-cycle-launcher || true; } | wc -l)
delta_kb=$((P1 - P0))
python3 - "$delta_kb" "$left" "$elapsed" <<'PY'
import sys
d, left, el = (int(x) for x in sys.argv[1:4])
v_pss = "PASS" if d <= 5 * 1024 else "FAIL"
v_left = "PASS" if left == 0 else "FAIL"
print(f"pss_delta_kib {d} (budget <= 5120) {v_pss}")
print(f"leftover_launcher_procs {left} {v_left}")
print(f"wall_s_for_100_cycles {el}")
open(sys.argv[4] if len(sys.argv) > 4 else "/dev/stdout", "a")
PY
{ echo "pss_delta_kib $delta_kb verdict $([ $delta_kb -le 5120 ] && echo PASS || echo FAIL)"
  echo "leftover_launcher_procs $left verdict $([ "$left" -eq 0 ] && echo PASS || echo FAIL)"
  echo "wall_s_for_100_cycles $elapsed"; } > "$OUTDIR/verdict.txt"
cat "$OUTDIR/verdict.txt"
echo "M4-CYCLES-100 DONE"
