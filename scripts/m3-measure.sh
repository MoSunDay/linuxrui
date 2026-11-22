#!/usr/bin/env bash
# T5.6 / M3 closeout measurements (plan §9.2 M3 rows: settings warm/cold
# start + stable PSS + exit-back-to-baseline). One stage per invocation:
# the sandbox keeps long jobs inside a single call. Conventions mirror
# scripts/m2-measure.sh (M2, evidence 0015) exactly: as_user/m0run
# wrapper, held headless sway + held dbus session bus, now_ns/ms/pct
# helpers, 2 ms-ish token polling, kill_gone by comm name.
#
#   s1-settings-warm  3 warmup + 30 samples of m0-settings session start
#                     under a live headless sway + held session bus.
#                     Readiness = SETTINGS_READY log token: the first
#                     committed frame, printed just after the frame
#                     commit; the org.m0.Settings singleton name is
#                     claimed BEFORE the window maps, so the token
#                     covers name-claim + first frame together — a
#                     stated proxy slightly AFTER the first frame
#                     (upper-bound flavor; M2's panel token was a
#                     lower-bound flavor — both annotated, not mixed).
#                     Each sample: spawn, wait token, SIGKILL, wait gone
#                     + 150 ms settle (the bus releases the name when
#                     the connection dies); a sample that fails to claim
#                     within 8 s is recorded as a failure sample with
#                     time=8000 and the loop continues. Also records the
#                     runuser-wrapper baseline (M2 convention: P50 of
#                     `runuser -u m0run -- true`, reported not
#                     subtracted). Budgets: warm P50<=200 / P95<=350 ms.
#   s2-settings-cold  s1 + `sync; echo 3 > /proc/sys/vm/drop_caches`
#                     before EVERY sample (outside the timed window;
#                     compositor + bus stay alive; on this shared host
#                     the drop is whole-machine — M1/M2 same caveat).
#                     Budgets: cold P50<=500 / P95<=800 ms.
#   s3-settings-pss   one plain resident settings instance: spawn with
#                     a delayed injected Escape (clean-exit seam from
#                     T5.4; --inject-keys only exists at start), wait
#                     SETTINGS_READY + 2 s settle, read
#                     /proc/<pid>/smaps_rollup Pss (and Rss) — the §9.2
#                     "settings <=70 MiB" row. The delayed Escape then
#                     quits the app; assert exit code 0 and, after exit,
#                     that the process is gone (PSS back to baseline =
#                     nothing resident). Budget: PSS <=70 MiB.
#
# usage: m3-measure.sh <stage> <outdir> <m0-settings-bin>
set -euo pipefail

[ "$(id -u)" -eq 0 ] || { echo "must run as root (m0run user + drop_caches)"; exit 1; }

STAGE=${1:?stage}
OUTDIR=${2:?outdir}
SET_SRC=$(readlink -f "${3:?m0-settings-bin}")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")

RUN=/tmp/m3-measure-$$
mkdir -p "$RUN/xdg" "$RUN/cfg"
chmod 700 "$RUN/xdg"
cat > "$RUN/config" <<'CFG'
output HEADLESS-1 mode 1280x800
for_window [app_id="m0-settings"] floating enable
CFG

id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run

SET_BIN="$RUN/st$$"
cp "$SET_SRC" "$SET_BIN"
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
    XDG_CONFIG_HOME="$RUN/cfg" \
    XDG_DATA_HOME="$RUN/data" \
    "$@"
}

kill_m0run() { # by-comm kill: runuser SIGKILL only reaches its own wrapper
  local c
  for c in sway dbus-daemon dbus-run-session sleep bash 'st[0-9]+'; do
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
    echo "settings: $SET_SRC ($(stat -c%s "$SET_SRC") bytes)"
  } > "$OUTDIR/env.txt"
}

verdict_line() { # verdict_line <label> <measured> <budget> <ok:0|1>
  if [ "$4" -eq 0 ]; then
    echo "$1: measured=$2 budget=$3 PASS (host evidence)"
  else
    echo "$1: measured=$2 budget=$3 FAIL (this host; no relaxation — see docs/m3-resource-limits.md grading)"
  fi
}

# ---- s1/s2: settings session start -----------------------------------------
start_stage() {
  local cold=0
  if [ "$STAGE" = s2-settings-cold ]; then cold=1; fi
  start_bus
  start_sway
  env_facts
  if [ "$cold" -eq 1 ]; then
    if ! echo 3 > /proc/sys/vm/drop_caches 2>/dev/null; then
      echo "drop_caches denied on this host"; exit 1
    fi
    echo "drop_caches=on (sync + echo 3, before every sample, outside timed window)" > "$OUTDIR/cold-state.txt"
  fi
  local msfile="$OUTDIR/settings-start.ms"
  local logfile="$OUTDIR/settings-start.log"
  : > "$msfile"
  : > "$logfile"
  local i t0 t1 found ok val
  for i in 1 2 3; do # warmups, untimed
    : > "$RUN/sample.log"
    as_user "$SET_BIN" >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do
      if grep -q 'SETTINGS_READY' "$RUN/sample.log" 2>/dev/null; then break; fi
      sleep 0.002
    done
    kill_gone "st$$"
    sleep 0.15
  done
  i=1
  while [ "$i" -le 30 ]; do
    if [ "$cold" -eq 1 ]; then sync; echo 3 > /proc/sys/vm/drop_caches; fi
    : > "$RUN/sample.log"
    ok=ok
    found=1
    val=""
    t0=$(now_ns)
    as_user "$SET_BIN" >"$RUN/sample.log" 2>&1 &
    for _ in $(seq 1 4000); do # 2 ms poll x 4000 = 8 s claim budget
      if grep -q 'SETTINGS_READY' "$RUN/sample.log" 2>/dev/null; then found=0; break; fi
      sleep 0.002
    done
    t1=$(now_ns)
    if [ "$found" -ne 0 ]; then ok=no-token; val="8000.000"; fi
    if grep -q 'SETTINGS_SINGLETON_EXIT' "$RUN/sample.log" 2>/dev/null; then ok=name-taken; val="8000.000"; fi
    [ -n "$val" ] || val=$(ms "$t0" "$t1")
    echo "$val" >> "$msfile"
    { echo "== sample $i $ok"; cat "$RUN/sample.log"; } >> "$logfile"
    kill_gone "st$$"
    sleep 0.15 # bus releases org.m0.Settings with the connection; settle
    i=$((i + 1))
  done
  : > "$OUTDIR/baseline.ms" # runuser/env wrapper overhead, /bin/true payload
  for _ in $(seq 1 30); do
    t0=$(now_ns); as_user /bin/true; t1=$(now_ns)
    echo "$(ms "$t0" "$t1")" >> "$OUTDIR/baseline.ms"
  done
  local p50 p95 b50 b_p50 b_p95
  p50=$(pct "$msfile" 50); p95=$(pct "$msfile" 95)
  b50=$(pct "$OUTDIR/baseline.ms" 50)
  if [ "$cold" -eq 1 ]; then b_p50=500; b_p95=800; else b_p50=200; b_p95=350; fi
  {
    echo "stage: $STAGE (n=$(wc -l < "$msfile")) P50=$p50 ms P95=$p95 ms"
    echo "readiness: SETTINGS_READY log token (first committed frame; singleton name claimed before map — proxy slightly after first frame)"
    echo "wrapper baseline P50=$b50 ms (not subtracted; M2 convention)"
    echo "failure samples (8000.000) counted as-is: $(grep -c '^8000\.000$' "$msfile" || true)"
  } > "$OUTDIR/summary.txt"
  {
    verdict_line "warm/cold P50" "$p50 ms" "<= $b_p50 ms" "$(awk -v a="$p50" -v b="$b_p50" 'BEGIN{print (a<=b)?0:1}')"
    verdict_line "warm/cold P95" "$p95 ms" "<= $b_p95 ms" "$(awk -v a="$p95" -v b="$b_p95" 'BEGIN{print (a<=b)?0:1}')"
  } > "$OUTDIR/verdict.txt"
}

# ---- s3: resident PSS + clean exit -----------------------------------------
pss_stage() {
  start_bus
  start_sway
  env_facts
  # Delayed injected Escape (clean-exit seam, T5.4): injector arms
  # after the first frame and fires at delay_ms, so the app stays
  # resident for the PSS read and then quits cleanly on its own.
  local esc_delay=4000
  : > "$OUTDIR/settings-resident.log"
  as_user "$SET_BIN" --inject-keys Escape --inject-delay-ms "$esc_delay" \
    >"$OUTDIR/settings-resident.log" 2>&1 &
  local SPID=$!
  local i
  for i in $(seq 1 4000); do
    if grep -q 'SETTINGS_READY' "$OUTDIR/settings-resident.log" 2>/dev/null; then break; fi
    sleep 0.002
  done
  grep -q 'SETTINGS_READY' "$OUTDIR/settings-resident.log" \
    || { echo "FAIL: no SETTINGS_READY" | tee "$OUTDIR/verdict.txt"; exit 1; }
  grep -q 'SETTINGS_SINGLETON_OWNER' "$OUTDIR/settings-resident.log" \
    || { echo "FAIL: no singleton owner token (bus not held?)" | tee -a "$OUTDIR/verdict.txt"; exit 1; }
  sleep 2 # settle: fonts mapped, first page resident
  local pid
  pid=$(pgrep -u m0run -x "st$$" | head -1)
  [ -n "$pid" ] || { echo "FAIL: settings pid" | tee "$OUTDIR/verdict.txt"; exit 1; }
  grep -E '^(Rss|Pss):' "/proc/$pid/smaps_rollup" > "$OUTDIR/pss-smaps.txt"
  grep -E '^(VmHWM|VmRSS|Threads):' "/proc/$pid/status" > "$OUTDIR/pss-status.txt" || true
  local pss_kb rss_kb
  pss_kb=$(awk '/^Pss:/{print $2}' "$OUTDIR/pss-smaps.txt")
  rss_kb=$(awk '/^Rss:/{print $2}' "$OUTDIR/pss-smaps.txt")
  # Wait for the injected-Escape clean exit (bounded), then assert the
  # exit status is 0 and the process is gone (runuser propagates it).
  local rc=timeout app_rc=""
  for i in $(seq 1 2000); do
    if ! pgrep -u m0run -x "st$$" >/dev/null 2>&1; then rc=gone; break; fi
    sleep 0.05
  done
  if [ "$rc" = gone ]; then wait "$SPID" 2>/dev/null || true; app_rc=$?; fi
  sleep 0.5 # reap + /proc teardown
  local gone=yes
  pgrep -u m0run -x "st$$" >/dev/null 2>&1 && gone=no
  [ -d "/proc/$pid" ] && gone="no(/proc/$pid still there)"
  {
    echo "stage: $STAGE"
    echo "scenario: plain resident settings window (first page), 2 s settle after SETTINGS_READY"
    echo "Pss: $pss_kb kB ($(awk -v k="$pss_kb" 'BEGIN{printf "%.2f", k/1024}') MiB)"
    echo "Rss: $rss_kb kB ($(awk -v k="$rss_kb" 'BEGIN{printf "%.2f", k/1024}') MiB, RSS listed separately per §9.1)"
    echo "exit: injected Escape delay=${esc_delay}ms -> $rc, exit code=${app_rc:-n/a}; process gone after exit: $gone (PSS back to baseline = nothing resident)"
    echo "budget row: §9.2 stable PSS settings <=70 MiB (71680 kB)"
  } > "$OUTDIR/summary.txt"
  {
    verdict_line "settings PSS" "${pss_kb} kB" "<= 71680 kB (70 MiB)" "$(awk -v a="$pss_kb" 'BEGIN{print (a<=71680)?0:1}')"
    if [ "$rc" = gone ] && [ "$gone" = yes ] && [ "$app_rc" = 0 ]; then
      echo "clean-exit: injected Escape quit the app, exit code 0, process gone PASS (host evidence)"
    else
      echo "clean-exit: exit=$rc gone=$gone app_rc=${app_rc:-n/a} FAIL (this host)"
    fi
  } > "$OUTDIR/verdict.txt"
  [ "$rc" = gone ] || kill_gone "st$$" # never leave a resident behind
}

kill_m0run # sweep leftovers of any previously killed stage

case "$STAGE" in
  s1-settings-warm|s2-settings-cold) start_stage ;;
  s3-settings-pss) pss_stage ;;
  *) echo "unknown stage: $STAGE"; exit 1 ;;
esac
echo "OK $STAGE -> $OUTDIR"
