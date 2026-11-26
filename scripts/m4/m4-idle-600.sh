#!/usr/bin/env bash
# M4 §9.2 idle row: TRUE 600 s quiet window on the fixed VM.
# Held headless sway (1920x1080) + session bus + panel with 1 SNI item.
# Optional: M4_IDLE_CONFIG=<toml> pins the scene (e.g. [clock] hour12).
# Measures, for the panel TGID (shell-app, panel mode):
#   - CPU: jiffies delta of all threads / 600 s  (% of one core)
#   - wakeups: perf sched record during the SAME window, aggregated by
#     woken-task pid -> target TGID (plan §9.1: bpftrace/perf sched,
#     TGID aggregation, raw counts over 600 s; pidstat not claimed)
#   - cross-check: per-thread voluntary/involuntary ctxt-switch deltas
# Usage (in VM, as root): m4-idle-600.sh <m0-panel> <m2-sni-item> <outdir>
set -euo pipefail
[ "$(id -u)" -eq 0 ] || { echo "must run as root"; exit 1; }
PANEL=$(readlink -f "${1:?panel}"); SNI=$(readlink -f "${2:?sni-item}")
OUTDIR=$(readlink -f "${3:?outdir}"); mkdir -p "$OUTDIR"
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=headless-session.sh
. "$DIR/../headless-session.sh"
WINDOW=${M4_IDLE_WINDOW:-600}

hs_init "$OUTDIR" 1920x1080 m4-idle-$$ m4-idle-$$
XDG="$HS_XDG"; SOCK="$HS_SOCK"
# session bus the way m2-measure does it: forked daemon + address file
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
BUS_ADDR=$(cat "$DBUS_ADDR_FILE")
export HS_EXTRA_ENV=("DBUS_SESSION_BUS_ADDRESS=$BUS_ADDR")
# Scene knob (plan §9.1: the idle window is the "no visible change"
# scene; a seconds clock is periodic UI and gets its own row).
# M4_IDLE_CONFIG=<toml> is installed where the session user can read it
# and selected through $M0_CONFIG; a copy stays in OUTDIR as evidence.
if [ -n "${M4_IDLE_CONFIG:-}" ]; then
  CFG=$(readlink -f "$M4_IDLE_CONFIG")
  install -m 644 "$CFG" "$HS_RUN/m0-idle-config.toml"
  cp "$CFG" "$OUTDIR/config.toml"
  HS_EXTRA_ENV+=("M0_CONFIG=$HS_RUN/m0-idle-config.toml")
fi

cleanup() {
  pkill -u m0run -x dbus-run-session 2>/dev/null || true; pkill -u m0run -x dbus-daemon 2>/dev/null || true; hs_stop
  [ -n "${PERF_PID:-}" ] && kill "${PERF_PID}" 2>/dev/null || true
  pkill -u m0run -x m0-panel 2>/dev/null || true
  pkill -u m0run -x m2-sni-item 2>/dev/null || true
}
trap cleanup EXIT

hs_start "$OUTDIR/sway.log" >/dev/null
export WL_SOCK=${HS_WL_SOCK:?no wayland socket}
hs_as_user "$PANEL" > "$OUTDIR/panel.log" 2>&1 &
hs_register_comms m0-panel m2-sni-item
hs_as_user "$SNI" > "$OUTDIR/sni.log" 2>&1 &
for _ in $(seq 1 100); do grep -q TASKLIST_OK "$OUTDIR/panel.log" && break; sleep 0.2; done
grep -q TASKLIST_OK "$OUTDIR/panel.log" || { echo "panel never ready" > "$OUTDIR/verdict.txt"; exit 1; }
grep -q no-session-bus "$OUTDIR/panel.log" && { echo "INVALID_SCENE panel degraded no-session-bus" > "$OUTDIR/verdict.txt"; exit 1; }

TGID=$({ pgrep -u m0run -x m0-panel || true; } | head -1)
echo "panel tgid=$TGID threads=$(ls /proc/$TGID/task | wc -l)" | tee "$OUTDIR/target.txt"

snap() {  # snap <file>: jiffies + ctxt switches of every target thread
  { for t in /proc/$TGID/task/*; do
      read -r _ _ _ _ _ _ _ _ _ _ _ _ _ ut st _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ < "$t/stat" 2>/dev/null || continue
      tid=${t##*/}
      # anchored: /nonvoluntary_ctxt_switches/ CONTAINS the voluntary
      # substring; an unanchored match emits two numbers and corrupts
      # the row (seen on the fixed VM 2026-11-22, suite-1 recovery).
      vol=$(awk '$1=="voluntary_ctxt_switches:"{print $2}' "$t/status")
      inv=$(awk '$1=="nonvoluntary_ctxt_switches:"{print $2}' "$t/status")
      echo "$tid $ut $st ${vol:-?} ${inv:-?}"
    done; } > "$1"
}
snapshot_tids() { ls /proc/$TGID/task; }
map_tids() {  # pid->tgid map for perf join (threads are stable while idle)
  for t in /proc/$TGID/task/*; do echo "${t##*/} $TGID"; done
}

snap "$OUTDIR/before.txt"; map_tids > "$OUTDIR/tid-map.txt"
rm -f "$OUTDIR/perf.data"
T0=$(date +%s.%N)
perf sched record -o "$OUTDIR/perf.data" -q -- sleep "$WINDOW" &
PERF_PID=$!
sleep "$WINDOW"
T1=$(date +%s.%N)
snap "$OUTDIR/after.txt"
kill "$PERF_PID" 2>/dev/null || true; wait "$PERF_PID" 2>/dev/null || true
snap_tids_after=$(snapshot_tids)
diff <(cat "$OUTDIR/tid-map.txt" | awk '{print $1}' | sort) <(echo "$snap_tids_after" | sort) \
  > "$OUTDIR/thread-churn.txt" || true
awk -v t0="$T0" -v t1="$T1" 'BEGIN{printf "window_s %.3f\n", t1-t0}' > "$OUTDIR/window.txt"

python3 - "$OUTDIR" "$TGID" <<'PY'
import sys, os
out, tgid = sys.argv[1], int(sys.argv[2])
hz = os.sysconf('SC_CLK_TCK')  # USER_HZ; corrected below if kernel HZ differs
# /proc/<pid>/stat utime/stime tick in 1/HZ units. USER_HZ is 100 on
# x86_64, but Debian kernels run HZ=250 — calibrate by spinning a child
# for ~2 wall seconds and dividing its jiffy delta by the wall time.
import subprocess, time as _time
# Calibrate against OUR OWN utime (busy-loop 1 s): no helper child, so
# no /proc race when a spawned spinner exits early (seen on the fixed
# VM 2026-11-22: FileNotFoundError before the first read).
_self = f"/proc/{os.getpid()}/stat"
_u0 = int(open(_self).read().split()[13]); _t0 = _time.monotonic()
while _time.monotonic() - _t0 < 1.0:
    pass
_u1 = int(open(_self).read().split()[13]); _t1 = _time.monotonic()
_spin_hz = (_u1 - _u0) / (_t1 - _t0)
if 50 <= _spin_hz <= 1100 and abs(_spin_hz - hz) > 20:
    hz = round(_spin_hz)
print(f"HZ calibrated: {_spin_hz:.1f} -> using {hz} (USER_HZ=100)")
def load(p):
    d = {}
    for line in open(p):
        f = line.split()
        try:
            d[int(f[0])] = tuple(int(x) for x in f[1:])
        except ValueError:  # '?' placeholder on a raced status read
            continue
    return d
b, a = load(f"{out}/before.txt"), load(f"{out}/after.txt")
ut = st = vol = inv = 0
for tid, (u2, s2, v2, i2) in a.items():
    u1, s1, v1, i1 = b.get(tid, (0, 0, 0, 0))
    ut += u2 - u1; st += s2 - s1; vol += v2 - v1; inv += i2 - i1
w = float(open(f"{out}/window.txt").read().split()[1])
cpu_one_core = (ut + st) / hz / w * 100
print(f"jiffies user={ut} sys={st} HZ={hz}")
print(f"cpu_pct_one_core {cpu_one_core:.4f}")
print(f"ctxt voluntary={vol} involuntary={inv} total={vol+inv} rate_hz={(vol+inv)/w:.3f}")
open(f"{out}/cpu-summary.txt", "w").write(
    f"cpu_pct_one_core {cpu_one_core:.4f}\nctxt_total {vol+inv}\nctxt_rate_hz {(vol+inv)/w:.3f}\n")
PY
# perf attribution: sched:sched_waking events whose target pid belongs
# to the panel TGID; waker breakdown separates 外部事件 vs 周期 UI
# (idle-attribution.py is the single source of truth, also usable post-hoc).
perf script -i "$OUTDIR/perf.data" > "$OUTDIR/perf-script.txt" 2>/dev/null || true
python3 "$DIR/idle-attribution.py" "$OUTDIR" "$TGID"
cp /proc/$TGID/smaps_rollup "$OUTDIR/smaps-rollup.txt" 2>/dev/null || true
cat "$OUTDIR/cpu-summary.txt" "$OUTDIR/wakeups-summary.txt" > "$OUTDIR/verdict.txt"
echo "M4-IDLE-600 DONE"
