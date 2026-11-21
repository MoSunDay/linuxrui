#!/usr/bin/env bash
# T4.6 / M2 closeout measurements (plan §9.2 M2 rows + §9.3 M2 table support).
# One stage per invocation: the sandbox keeps long jobs inside a single call.
#
#   s1-panel-warm   3 warmup + 30x panel session start under a live headless
#                   sway + held session bus. Readiness = first service-bound
#                   log token (TASKLIST_OK | SNI_WATCHER_OK): a stated proxy
#                   LOWER bound for first-operable-frame (panel has no
#                   first-frame log; M1 used injected-Escape for launcher).
#   s2-panel-cold   s1 + `echo 3 > drop_caches` before every sample (root).
#   s3/s4-notify    30x notify-only activation on a held session bus:
#                   spawn -> NOTIFYD_OK log token (2 ms poll quantum), then an
#                   untimed GetCapabilities assertion (root cannot join the
#                   helper user's abstract dbus socket directly); s4 adds
#                   drop_caches before every sample.
#   s5-resident     panel + 1 SNI item + 8 never-expire notifications from
#                   two senders: settle smaps_rollup Pss; then a 100-Notify
#                   flood from a third sender; settle again; PSS net delta
#                   (§9.2 "100 次通知循环后净增" row) + verdict-token counts.
#   s6-idle         quiet panel + SNI item, 60 s ctxt_switches window with a
#                   labeled x10 extrapolation; panel clock redraw counted as
#                   periodic UI (§9.1: external events vs periodic split).
#
# usage: m2-measure.sh <stage> <outdir> <m0-panel> [m2-sni-item] [m2-notify-client]
set -euo pipefail

[ "$(id -u)" -eq 0 ] || { echo "must run as root (m0run user + drop_caches)"; exit 1; }

STAGE=${1:?stage}
OUTDIR=${2:?outdir}
PANEL_SRC=$(readlink -f "${3:?m0-panel}")
SNI_SRC=$(readlink -f "${4:-$(dirname "$PANEL_SRC")/m2-sni-item}")
NCLI_SRC=$(readlink -f "${5:-$(dirname "$PANEL_SRC")/m2-notify-client}")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")

RUN=/tmp/m2-measure-$$
mkdir -p "$RUN/xdg" "$RUN/data"
chmod 700 "$RUN/xdg"
echo "output HEADLESS-1 mode 1280x800" > "$RUN/config"

id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run

PANEL_BIN="$RUN/pa$$"
SNI_BIN="$RUN/itm$$"
NCLI_A="$RUN/nca$$"
NCLI_B="$RUN/ncb$$"
NCLI_C="$RUN/ncc$$"
cp "$PANEL_SRC" "$PANEL_BIN"

case "$STAGE" in
  s1-panel-warm|s2-panel-cold|s5-resident|s6-idle)
    [ -x "$SNI_SRC" ] || { echo "missing $SNI_SRC"; exit 1; }
    cp "$SNI_SRC" "$SNI_BIN"
    ;;
esac
case "$STAGE" in
  s5-resident|s6-idle)
    [ -x "$NCLI_SRC" ] || { echo "missing $NCLI_SRC"; exit 1; }
    cp "$NCLI_SRC" "$NCLI_A"
    cp "$NCLI_SRC" "$NCLI_B"
    ;;
esac
if [ "$STAGE" = s5-resident ]; then cp "$NCLI_SRC" "$NCLI_C"; fi
chown -R m0run:m0run "$RUN" "$OUTDIR"

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"
WL_SOCK=""; DBUS_ADDR=""
SWAY_PID=""; BUS_PID=""

as_user() {
  runuser -u m0run -- env \
    XDG_RUNTIME_DIR="$XDG" \
    WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    SWAYSOCK="$SOCK" WAYLAND_DISPLAY="$WL_SOCK" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" \
    XDG_DATA_HOME="$RUN/data" \
    "$@"
}

kill_m0run() { # by-comm kill: runuser SIGKILL only reaches its own wrapper
  local c
  for c in sway dbus-daemon dbus-run-session sleep bash 'pa[0-9]+' 'itm[0-9]+' 'nca[0-9]+' 'ncb[0-9]+' 'ncc[0-9]+'; do
    pkill -9 -u m0run "$c" 2>/dev/null || true
  done
}

cleanup() {
  [ -n "$SWAY_PID" ] && kill "$SWAY_PID" 2>/dev/null || true
  [ -n "$BUS_PID" ] && kill "$BUS_PID" 2>/dev/null || true
  kill_m0run
  sleep 0.5
  rm -rf "$RUN"
}
trap cleanup EXIT

now_ns() { date +%s%N; }
ms() { awk -v a="$1" -v b="$2" 'BEGIN{printf "%.3f", (b-a)/1000000}'; }
pct() { sort -n "$1" | awk -v p="$2" '{v[++n]=$1}END{r=int((p*n+99)/100);if(r<1)r=1;if(r>n)r=n;printf "%.3f",v[r]}'; }

wait_token() { # wait_token <file> <pattern> <tries(0.05s each)>
  local i n=${3:-400}
  for i in $(seq 1 "$n"); do
    if grep -q "$2" "$1" 2>/dev/null; then return 0; fi
    sleep 0.05
  done
  return 1
}

wait_count() { # wait_count <file> <pattern> <min> <tries(0.05s each)>
  local i n c
  n=${4:-400}
  for i in $(seq 1 "$n"); do
    c=$(grep -c "$2" "$1" 2>/dev/null || true); c=${c:-0}
    if [ "$c" -ge "$3" ]; then return 0; fi
    sleep 0.05
  done
  return 1
}

kill_gone() { # kill_gone <comm>: SIGKILL by comm name, wait until gone
  pkill -9 -u m0run -x "$1" 2>/dev/null || true
  local i
  for i in $(seq 1 100); do
    if ! pgrep -u m0run -x "$1" >/dev/null 2>&1; then return 0; fi
    sleep 0.05
  done
  echo "WARN: $1 still alive after kill" >&2
}

start_bus() {
  rm -f "$RUN/dbus.addr"
  as_user dbus-run-session -- bash -c \
    'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1/dbus.addr"; sleep 900' _ "$RUN" \
    >/dev/null 2>&1 &
  BUS_PID=$!
  local i
  for i in $(seq 1 100); do [ -s "$RUN/dbus.addr" ] && break; sleep 0.1; done
  [ -s "$RUN/dbus.addr" ] || { echo "session bus never appeared"; exit 1; }
  DBUS_ADDR=$(cat "$RUN/dbus.addr")
}

start_sway() {
  as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
  SWAY_PID=$!
  local i
  for i in $(seq 1 150); do [ -S "$SOCK" ] && break; sleep 0.1; done
  [ -S "$SOCK" ] || { echo "sway socket never appeared"; exit 1; }
  WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
  [ -n "$WL_SOCK" ] || { echo "no wayland socket in $XDG"; exit 1; }
}

env_facts() {
  {
    echo "stage: $STAGE"
    echo "date: $(date -Is)"
    echo "kernel: $(uname -r)  nproc: $(nproc)"
    grep -m1 'model name' /proc/cpuinfo || true
    free -m | head -2
    echo "panel: $PANEL_SRC ($(stat -c%s "$PANEL_SRC") bytes)"
  } > "$OUTDIR/env.txt"
}

pss_snapshot() { # pss_snapshot <pid> <prefix>
  grep -E '^(Rss|Pss):' "/proc/$1/smaps_rollup" > "$OUTDIR/$2-smaps.txt" || true
  grep -E '^(VmHWM|VmRSS|Threads):' "/proc/$1/status" > "$OUTDIR/$2-status.txt" || true
  : > "$OUTDIR/$2-threads.txt"
  local t
  for t in "/proc/$1"/task/*; do
    cat "$t/comm" >> "$OUTDIR/$2-threads.txt" 2>/dev/null || true
  done
}

# ---- s1/s2: panel session start --------------------------------------------
panel_stage() {
  local cold=0
  if [ "$STAGE" = s2-panel-cold ]; then cold=1; fi
  start_bus
  start_sway
  env_facts
  if [ "$cold" -eq 1 ]; then
    if ! echo 3 > /proc/sys/vm/drop_caches 2>/dev/null; then
      echo "drop_caches denied on this host"; exit 1
    fi
    echo "drop_caches=on (echo 3, before every sample, outside timed window)" > "$OUTDIR/cold-state.txt"
  fi
  local msfile="$OUTDIR/panel-start.ms"
  local logfile="$OUTDIR/panel-start.log"
  : > "$msfile"
  : > "$logfile"
  local i t0 t1 found ok
  for i in 1 2 3; do # warmups, untimed
    : > "$RUN/sample.log"
    as_user "$PANEL_BIN" >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do
      if grep -qE 'TASKLIST_OK|SNI_WATCHER_OK' "$RUN/sample.log" 2>/dev/null; then break; fi
      sleep 0.002
    done
    kill_gone "pa$$"
    sleep 0.1
  done
  i=1
  while [ "$i" -le 30 ]; do
    if [ "$cold" -eq 1 ]; then echo 3 > /proc/sys/vm/drop_caches; fi
    : > "$RUN/sample.log"
    ok=ok
    found=1
    t0=$(now_ns)
    as_user "$PANEL_BIN" >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do
      if grep -qE 'TASKLIST_OK|SNI_WATCHER_OK' "$RUN/sample.log" 2>/dev/null; then found=0; break; fi
      sleep 0.002
    done
    t1=$(now_ns)
    if [ "$found" -ne 0 ]; then ok=no-token; fi
    if grep -q 'NOTIFYD_NAME_TAKEN' "$RUN/sample.log" 2>/dev/null; then ok=name-taken; fi
    echo "$(ms "$t0" "$t1")" >> "$msfile"
    { echo "== sample $i $ok"; cat "$RUN/sample.log"; } >> "$logfile"
    kill_gone "pa$$"
    sleep 0.05
    i=$((i + 1))
  done
  : > "$OUTDIR/baseline.ms" # runuser/env wrapper overhead, /bin/true payload
  for _ in $(seq 1 30); do
    t0=$(now_ns); as_user /bin/true; t1=$(now_ns)
    echo "$(ms "$t0" "$t1")" >> "$OUTDIR/baseline.ms"
  done
  {
    echo "stage: $STAGE (n=$(wc -l < "$msfile")) P50=$(pct "$msfile" 50) ms P95=$(pct "$msfile" 95) ms"
    echo "readiness: first of TASKLIST_OK|SNI_WATCHER_OK log token (proxy lower bound)"
    echo "wrapper baseline P50=$(pct "$OUTDIR/baseline.ms" 50) ms (not subtracted)"
  } > "$OUTDIR/summary.txt"
}

# ---- s3/s4: notify-only D-Bus activation -----------------------------------
notify_stage() {
  local cold=0
  if [ "$STAGE" = s4-notify-cold ]; then cold=1; fi
  start_bus
  env_facts
  if [ "$cold" -eq 1 ]; then
    if ! echo 3 > /proc/sys/vm/drop_caches 2>/dev/null; then
      echo "drop_caches denied on this host"; exit 1
    fi
    echo "drop_caches=on (before every sample, outside timed window)" > "$OUTDIR/cold-state.txt"
  fi
  local msfile="$OUTDIR/notify-activation.ms"
  local logfile="$OUTDIR/notify-activation.log"
  : > "$msfile"
  : > "$logfile"
  local i t0 t1 found ok
  for i in 1 2 3; do # warmups, untimed
    : > "$RUN/sample.log"
    as_user "$PANEL_BIN" --notify-only >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do
      if grep -q 'NOTIFYD_OK' "$RUN/sample.log" 2>/dev/null; then break; fi
      sleep 0.002
    done
    kill_gone "pa$$"
    sleep 0.05
  done
  i=1
  while [ "$i" -le 30 ]; do
    if [ "$cold" -eq 1 ]; then echo 3 > /proc/sys/vm/drop_caches; fi
    : > "$RUN/sample.log"
    ok=ok
    found=1
    t0=$(now_ns)
    as_user "$PANEL_BIN" --notify-only >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do
      if grep -q 'NOTIFYD_OK' "$RUN/sample.log" 2>/dev/null; then found=0; break; fi
      sleep 0.002
    done
    t1=$(now_ns)
    if [ "$found" -eq 0 ]; then # untimed service assertion: request really served
      as_user busctl --address="$DBUS_ADDR" call org.freedesktop.Notifications \
        /org/freedesktop/Notifications org.freedesktop.Notifications \
        GetCapabilities >/dev/null 2>&1 || ok=capabilities-unserved
    else
      ok=no-notifyd-token
    fi
    echo "$(ms "$t0" "$t1")" >> "$msfile"
    { echo "== sample $i $ok"; cat "$RUN/sample.log"; } >> "$logfile"
    kill_gone "pa$$"
    sleep 0.05
    i=$((i + 1))
  done
  {
    echo "stage: $STAGE (n=$(wc -l < "$msfile")) P50=$(pct "$msfile" 50) ms P95=$(pct "$msfile" 95) ms"
    echo "readiness: NOTIFYD_OK log token; GetCapabilities asserted untimed after"
  } > "$OUTDIR/summary.txt"
}

wait_panel_ready() { # spawn panel, wait all service tokens
  as_user "$PANEL_BIN" >"$OUTDIR/panel.log" 2>&1 &
  local tok
  for tok in TASKLIST_OK SNI_WATCHER_OK NOTIFYD_OK; do
    wait_token "$OUTDIR/panel.log" "$tok" || { echo "FAIL: no $tok"; exit 1; }
  done
}

# ---- s5: resident PSS + 100-notify flood -----------------------------------
resident_stage() {
  start_bus
  start_sway
  env_facts
  wait_panel_ready
  as_user "$SNI_BIN" --id MOCKT --calls "$OUTDIR/sni-calls.txt" \
    >"$OUTDIR/item.log" 2>&1 &
  wait_token "$OUTDIR/item.log" MOCK_SNI_READY || { echo "FAIL: item not ready"; exit 1; }
  wait_token "$OUTDIR/panel.log" "SNI_ITEM_ADDED n=1" || { echo "FAIL: no SNI_ITEM_ADDED"; exit 1; }
  # 8 never-expire rows from TWO senders (MAX_PER_SENDER=4 each; expire 0 = never)
  local i
  : > "$RUN/ncli-a.txt"; : > "$RUN/ncli-b.txt"
  for i in 1 2 3 4; do
    printf 'send|0|0|RES A%d|BODY A%d|-|-\n' "$i" "$i" >> "$RUN/ncli-a.txt"
    printf 'send|0|0|RES B%d|BODY B%d|-|-\n' "$i" "$i" >> "$RUN/ncli-b.txt"
  done
  echo 'echo|FILL_A_DONE' >> "$RUN/ncli-a.txt"
  echo 'sleep|600000' >> "$RUN/ncli-a.txt"
  echo 'echo|FILL_B_DONE' >> "$RUN/ncli-b.txt"
  echo 'sleep|600000' >> "$RUN/ncli-b.txt"
  as_user "$NCLI_A" "$RUN/ncli-a.txt" >"$OUTDIR/client-a.log" 2>&1 &
  as_user "$NCLI_B" "$RUN/ncli-b.txt" >"$OUTDIR/client-b.log" 2>&1 &
  wait_token "$OUTDIR/client-a.log" FILL_A_DONE || { echo "FAIL: fill A"; exit 1; }
  wait_token "$OUTDIR/client-b.log" FILL_B_DONE || { echo "FAIL: fill B"; exit 1; }
  wait_count "$OUTDIR/panel.log" 'NOTIFY_ADDED id=' 8 || { echo "FAIL: <8 rows"; exit 1; }
  local pid
  pid=$(pgrep -u m0run -x "pa$$" | head -1)
  [ -n "$pid" ] || { echo "FAIL: panel pid"; exit 1; }
  sleep 3 # settle: 8 rows + 1 tray item resident
  pss_snapshot "$pid" s5-before
  # 100-Notify flood from a THIRD sender: 4 accepted (evicting 4), 96 rate-dropped
  : > "$RUN/ncli-c.txt"
  for i in $(seq 1 100); do
    printf 'send|0|0|FLOOD %d|FLOOD BODY|-|-\n' "$i" >> "$RUN/ncli-c.txt"
  done
  echo 'echo|FLOOD_DONE' >> "$RUN/ncli-c.txt"
  echo 'sleep|600000' >> "$RUN/ncli-c.txt"
  as_user "$NCLI_C" "$RUN/ncli-c.txt" >"$OUTDIR/client-c.log" 2>&1 &
  wait_token "$OUTDIR/client-c.log" FLOOD_DONE || { echo "FAIL: flood script"; exit 1; }
  wait_count "$OUTDIR/panel.log" 'NOTIFY_RATE_DROP' 96 || { echo "WARN: <96 rate drops (see counts)"; true; }
  sleep 3
  pss_snapshot "$pid" s5-after
  {
    echo "added=$(grep -c 'NOTIFY_ADDED id=' "$OUTDIR/panel.log" || true)"
    echo "rate_drop=$(grep -c 'NOTIFY_RATE_DROP' "$OUTDIR/panel.log" || true)"
    echo "evicted=$(grep -c 'NOTIFY_EVICTED id=' "$OUTDIR/panel.log" || true)"
    echo "pss_before_kB=$(awk '/^Pss:/{print $2}' "$OUTDIR/s5-before-smaps.txt")"
    echo "pss_after_kB=$(awk '/^Pss:/{print $2}' "$OUTDIR/s5-after-smaps.txt")"
    echo "threads=$(wc -l < "$OUTDIR/s5-after-threads.txt") ($(tr '\n' ' ' < "$OUTDIR/s5-after-threads.txt"))"
  } > "$OUTDIR/s5-counts.txt"
  tail -40 "$OUTDIR/panel.log" > "$OUTDIR/panel-tail.log"
}

# ---- s6: idle wakeups -------------------------------------------------------
idle_stage() {
  start_bus
  start_sway
  env_facts
  wait_panel_ready
  as_user "$SNI_BIN" --id MOCKT --calls "$OUTDIR/sni-calls.txt" \
    >"$OUTDIR/item.log" 2>&1 &
  wait_token "$OUTDIR/panel.log" "SNI_ITEM_ADDED n=1" || { echo "FAIL: no SNI_ITEM_ADDED"; exit 1; }
  local pid
  pid=$(pgrep -u m0run -x "pa$$" | head -1)
  [ -n "$pid" ] || { echo "FAIL: panel pid"; exit 1; }
  sleep 3 # settle
  ctxt_sum() {
    grep -E '^(voluntary_ctxt_switches|nonvoluntary_ctxt_switches)' \
      "/proc/$1/status" | awk '{s+=$2} END{print s+0}'
  }
  local c0 c1
  c0=$(ctxt_sum "$pid")
  sleep 60
  c1=$(ctxt_sum "$pid")
  {
    echo "window_s: 60"
    echo "ctxt_switches_start: $c0"
    echo "ctxt_switches_end: $c1"
    echo "ctxt_switches_delta_60s: $((c1 - c0))"
    echo "extrapolated_600s_x10: $(((c1 - c0) * 10)) (linear x10 conversion, labeled)"
    echo "method: /proc status ctxt_switches (no bpftrace/perf on host)"
    echo "periodic_ui: panel clock 1s redraw counted in window (not external)"
    echo "scene: panel + 1 SNI item, no windows, no notifications, no input"
    echo "threads: $(cat "/proc/$pid/status" | grep -E '^Threads:')"
  } > "$OUTDIR/s6-idle.txt"
}

kill_m0run # sweep leftovers of any previously killed stage

case "$STAGE" in
  s1-panel-warm|s2-panel-cold) panel_stage ;;
  s3-notify-warm|s4-notify-cold) notify_stage ;;
  s5-resident) resident_stage ;;
  s6-idle) idle_stage ;;
  *) echo "unknown stage: $STAGE"; exit 1 ;;
esac
echo "OK $STAGE -> $OUTDIR"
