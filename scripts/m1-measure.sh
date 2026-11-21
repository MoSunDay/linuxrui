#!/usr/bin/env bash
# T3.5 / M1 closeout measurements (plan §9): warm/cold startup, resident
# PSS, idle wakeups, desktop-scan timings + isolation, live locale.
#
# Usage: scripts/m1-measure.sh <binary> <outdir>
#
# Evidence files (all under <outdir>):
#   env.txt        host facts for the 口径 note (this host is NOT the §9.1
#                  fixed 4c/8GiB VM; formal budget freeze needs a rerun
#                  there — recorded, never silently widened).
#   s1-warm.ms     30x warm startup, ms. Proxy: process creation -> exit;
#                  the injected Escape fires on the FIRST COMMITTED FRAME,
#                  so the number = startup + dismiss/teardown, an upper
#                  bound for first-operable-frame (no FIRST_FRAME log
#                  exists; documented in docs/m1-resource-limits.md).
#   s1-baseline.ms 30x runuser/env chain overhead with /bin/true payload.
#   s2-cold.*      30x best-effort cold (§9.1 count): controlled
#                  drop_caches before every sample, compositor kept running;
#                  "unknown + reason" if the kernel refuses the cache drop
#                  (§9.1 allows this).
#   s3-resident.*  smaps_rollup Pss/Rss, VmHWM/VmRSS/Threads and the
#                  per-task comm list of one open owner (the single-task
#                  list doubles as the no-background-index assertion).
#   s4-idle.txt    ctxt_switches delta over a 60 s quiet window, raw, plus
#                  a clearly labeled x10 extrapolation to the 600 s 口径
#                  (no bpftrace/perf on this host; conversion stated).
#   s5-scan.*      30x --query scan+rank over the 300-entry fixture vs an
#                  empty-dir baseline; boundary fixture proves oversize
#                  reject + depth limit + broken-entry isolation (the
#                  one-line stderr diagnosis) without blocking other rows.
#   s6-locale.*    live Name[zh_CN] resolution through LC_ALL.
set -euo pipefail

# Root-only: S2 needs /proc/sys/vm/drop_caches and the m0run helper user;
# S2/S3/cleanup all assume it. A non-root run cannot produce §9.1 numbers,
# so refuse instead of silently degrading the 口径.
[ "$(id -u)" -eq 0 ] || { echo "must run as root (m0run user + drop_caches)"; exit 1; }

BIN=${1:?usage: m1-measure.sh <binary> <outdir>}
OUTDIR=${2:?usage: m1-measure.sh <binary> <outdir>}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")

RUN=/tmp/m1-measure-$$
mkdir -p "$RUN/xdg" "$RUN/apps" "$RUN/empty" "$RUN/locapps"
chmod 700 "$RUN/xdg"
cp "$BIN" "$RUN/launcher"

# ---- fixture: §9.1 口径 — 300 valid entries + boundary items -------------
i=1
while [ "$i" -le 300 ]; do
  n=$(printf '%03d' "$i")
  cat > "$RUN/apps/app$n.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Application $i
Exec=true
EOF
  i=$((i + 1))
done
# Hidden=true masks silently per spec; broken / oversize / too-deep are the
# isolated issues the one-line stderr diagnosis must report.
printf 'not a desktop file\n' > "$RUN/apps/zz-broken.desktop"
cat > "$RUN/apps/zz-hidden.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Hidden App
Exec=true
Hidden=true
EOF
printf '[Desktop Entry]\nType=Application\nName=Oversize\nExec=true\n' \
  > "$RUN/apps/zz-oversize.desktop"
pad=$((1048577 - $(stat -c%s "$RUN/apps/zz-oversize.desktop")))
head -c "$pad" /dev/zero | tr '\0' 'a' >> "$RUN/apps/zz-oversize.desktop"
d="$RUN/apps"
for lvl in 1 2 3 4 5 6 7 8 9; do d="$d/lvl$lvl"; done
mkdir -p "$d"
printf '[Desktop Entry]\nType=Application\nName=Deep\nExec=true\n' \
  > "$d/deep.desktop"
cat > "$RUN/locapps/locale-probe.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=EnglishName
Name[zh_CN]=中文应用
Exec=true
EOF

echo "output HEADLESS-1 mode 1280x800" > "$RUN/config"

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"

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

cleanup() {
  kill "${OWNER_PID:-0}" 2>/dev/null || true
  pkill -9 -u m0run -x launcher 2>/dev/null || true
  [ -n "${SWAY_PID:-}" ] && kill "$SWAY_PID" 2>/dev/null || true
  sleep 1
  rm -rf "$RUN"
}
trap cleanup EXIT

# ---- host facts (口径 record, plan §9.1 deviation noted) ------------------
{
  echo "date: $(date -Is)"
  echo "kernel: $(uname -r)"
  echo "nproc: $(nproc)"
  grep -m1 'model name' /proc/cpuinfo || true
  free -m | sed -n '1,2p'
  echo "sway: $(sway --version 2>&1 | head -1)"
  echo "binary: $BIN ($(stat -c%s "$BIN") bytes, default feature set)"
} > "$OUTDIR/env.txt"

as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
SWAY_PID=$!
for _ in $(seq 1 150); do
  [ -S "$SOCK" ] && break
  sleep 0.1
done
[ -S "$SOCK" ] || { echo "sway socket never appeared"; exit 1; }
WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
[ -n "$WL_SOCK" ] || { echo "no wayland socket in $XDG"; exit 1; }

# ---- helpers ---------------------------------------------------------------
now_ns() { date +%s%N; }
ms() { awk -v a="$1" -v b="$2" 'BEGIN{printf "%.3f", (b-a)/1000000}'; }
# nearest-rank percentile over a one-column ms file
pct() { sort -n "$1" | awk -v p="$2" '{v[++n]=$1}END{r=int((p*n+99)/100);if(r<1)r=1;if(r>n)r=n;printf "%.3f",v[r]}'; }
median_of() { pct "$1" 50; }

# ---- S1: warm startup (3 warmup + 30 samples) ------------------------------
LAUNCH_PROBE=("$RUN/launcher" --apps-dir "$RUN/apps"
  --inject-keys "Escape" --inject-delay-ms 0)
for _ in 1 2 3; do
  as_user "${LAUNCH_PROBE[@]}" >/dev/null 2>&1 || true
done
: > "$OUTDIR/s1-warm.ms"
: > "$OUTDIR/s1-warm.log"
for _ in $(seq 1 30); do
  t0=$(now_ns)
  rc=0; as_user "${LAUNCH_PROBE[@]}" >>"$OUTDIR/s1-warm.log" 2>&1 || rc=$?
  t1=$(now_ns)
  echo "$(ms "$t0" "$t1")" >> "$OUTDIR/s1-warm.ms"
  [ "$rc" -eq 0 ] || echo "rc=$rc" >> "$OUTDIR/s1-warm.ms"
done
# wrapper overhead baseline: identical env chain, /bin/true payload.
: > "$OUTDIR/s1-baseline.ms"
for _ in $(seq 1 30); do
  t0=$(now_ns); as_user /bin/true; t1=$(now_ns)
  echo "$(ms "$t0" "$t1")" >> "$OUTDIR/s1-baseline.ms"
done

# ---- S2: cold, best effort (§9.1 controlled cache drop) --------------------
COLD_STATE=unknown
COLD_REASON=""
if sh -c 'echo 3 > /proc/sys/vm/drop_caches' 2>/dev/null; then
  COLD_STATE=ok
else
  COLD_REASON="drop_caches denied on this host (containerized kernel?)"
fi
printf '%s %s\n' "$COLD_STATE" "$COLD_REASON" > "$OUTDIR/s2-cold-state.txt"
if [ "$COLD_STATE" = ok ]; then
  : > "$OUTDIR/s2-cold.ms"
  : > "$OUTDIR/s2-cold.log"
  for _ in $(seq 1 30); do
    if pgrep -u m0run -x launcher >/dev/null; then
      echo "stale launcher before cold sample" >> "$OUTDIR/s2-cold.log"
    fi
    sync
    echo 3 > /proc/sys/vm/drop_caches
    t0=$(now_ns)
    rc=0; as_user "${LAUNCH_PROBE[@]}" >>"$OUTDIR/s2-cold.log" 2>&1 || rc=$?
    t1=$(now_ns)
    echo "$(ms "$t0" "$t1")" >> "$OUTDIR/s2-cold.ms"
    [ "$rc" -eq 0 ] || echo "rc=$rc" >> "$OUTDIR/s2-cold.ms"
  done
fi

# ---- S3 + S4: one open owner, resident snapshot then 60 s idle window ------
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "sleep60,sleep60,Escape" --inject-delay-ms 500 \
  >"$OUTDIR/s3-owner.log" 2>&1 &
OWNER_PID=$!
LP=""
for _ in $(seq 1 50); do
  LP=$(pgrep -u m0run -x launcher | head -1 || true)
  [ -n "$LP" ] && break
  sleep 0.1
done
[ -n "$LP" ] || { echo "owner never appeared"; exit 1; }
sleep 3 # settle: scan + first committed frame
grep -E '^(Rss|Pss|Shared_Clean|Private_Dirty):' /proc/$LP/smaps_rollup \
  > "$OUTDIR/s3-smaps.txt" || true
grep -E '^(VmHWM|VmRSS|Threads):' /proc/$LP/status \
  > "$OUTDIR/s3-status.txt" || true
: > "$OUTDIR/s3-threads.txt"
for t in /proc/$LP/task/*; do
  cat "$t/comm" >> "$OUTDIR/s3-threads.txt" 2>/dev/null || true
done
ctxt_sum() {
  grep -E '^(voluntary_ctxt_switches|nonvoluntary_ctxt_switches)' \
    /proc/$LP/status | awk '{s+=$2} END{print s+0}'
}
C0=$(ctxt_sum)
sleep 60
C1=$(ctxt_sum)
THREADS=$(wc -l < "$OUTDIR/s3-threads.txt")
{
  echo "window_s: 60"
  echo "ctxt_switches_start: $C0"
  echo "ctxt_switches_end: $C1"
  echo "ctxt_switches_delta_60s: $((C1 - C0))"
  echo "extrapolated_600s_x10: $(((C1 - C0) * 10)) (linear x10 conversion, labeled)"
  echo "threads: $THREADS ($(tr '\n' ' ' < "$OUTDIR/s3-threads.txt"))"
  echo "method: /proc status ctxt_switches delta (no bpftrace/perf on host)"
} > "$OUTDIR/s4-idle.txt"
kill "$OWNER_PID" 2>/dev/null || true
pkill -9 -u m0run -x launcher 2>/dev/null || true
wait "$OWNER_PID" 2>/dev/null || true

# ---- S5: scan+rank timings, empty baseline, boundary isolation --------------
: > "$OUTDIR/s5-scan.ms"
for _ in $(seq 1 30); do
  t0=$(now_ns)
  as_user "$RUN/launcher" --apps-dir "$RUN/apps" --query "Application 42" \
    >"$RUN/q.out" 2>>"$OUTDIR/s5-scan.log"
  t1=$(now_ns)
  echo "$(ms "$t0" "$t1")" >> "$OUTDIR/s5-scan.ms"
done
cp "$RUN/q.out" "$OUTDIR/s5-sample-rows.txt"
: > "$OUTDIR/s5-empty.ms"
for _ in $(seq 1 30); do
  t0=$(now_ns)
  as_user "$RUN/launcher" --apps-dir "$RUN/empty" --query "Application 42" \
    >/dev/null 2>>"$OUTDIR/s5-scan.log"
  t1=$(now_ns)
  echo "$(ms "$t0" "$t1")" >> "$OUTDIR/s5-empty.ms"
done
# Boundary: the 3 bad items are isolated (stderr line), good rows still
# answer, hidden stays masked, no zz/deep row leaks into results.
as_user "$RUN/launcher" --apps-dir "$RUN/apps" --query "Application 42" \
  >"$OUTDIR/s5-boundary-rows.txt" 2>"$OUTDIR/s5-boundary-stderr.txt" || true
as_user "$RUN/launcher" --apps-dir "$RUN/apps" --query zz \
  >"$OUTDIR/s5-zz-rows.txt" 2>>"$OUTDIR/s5-boundary-stderr.txt" || true

# ---- S6: live locale resolution ---------------------------------------------
as_user env LC_ALL=zh_CN.UTF-8 "$RUN/launcher" --apps-dir "$RUN/locapps" \
  --query 中文 >"$OUTDIR/s6-zh.txt" 2>&1 || true
as_user env LC_ALL=C "$RUN/launcher" --apps-dir "$RUN/locapps" \
  --query Eng >"$OUTDIR/s6-c.txt" 2>&1 || true

# ---- summary ----------------------------------------------------------------
{
  echo "== M1 measurement summary (T3.5) =="
  echo "host: $(uname -r), $(nproc) cores (NOT the §9.1 fixed VM; see env.txt)"
  echo
  echo "S1 warm startup (30x, ms; proxy create->exit incl. dismiss):"
  echo "  P50=$(pct "$OUTDIR/s1-warm.ms" 50) P95=$(pct "$OUTDIR/s1-warm.ms" 95)"
  echo "  baseline(runuser+/bin/true) P50=$(median_of "$OUTDIR/s1-baseline.ms")"
  echo "  budget: warm P50<=150 P95<=250"
  echo
  echo "S2 cold startup (30x, ms): $COLD_STATE ${COLD_REASON:+($COLD_REASON)}"
  if [ "$COLD_STATE" = ok ]; then
    echo "  P50=$(pct "$OUTDIR/s2-cold.ms" 50) P95=$(pct "$OUTDIR/s2-cold.ms" 95)"
    echo "  budget: cold P50<=400 P95<=700"
  fi
  echo
  echo "S3 resident (open owner):"
  sed 's/^/  /' "$OUTDIR/s3-smaps.txt"
  sed 's/^/  /' "$OUTDIR/s3-status.txt"
  echo "  tasks: $THREADS ($(tr '\n' ' ' < "$OUTDIR/s3-threads.txt"))"
  echo "  budget: launcher PSS<=50MiB; no-background-index: 1 task"
  echo
  sed 's/^/  /' "$OUTDIR/s4-idle.txt"
  echo
  echo "S5 scan+rank --query (30x, ms):"
  echo "  300-entry P50=$(median_of "$OUTDIR/s5-scan.ms") P95=$(pct "$OUTDIR/s5-scan.ms" 95)"
  echo "  empty-dir  P50=$(median_of "$OUTDIR/s5-empty.ms")"
  echo "  boundary stderr: $(cat "$OUTDIR/s5-boundary-stderr.txt")"
  echo "  target row answered: $(grep -c app042.desktop "$OUTDIR/s5-boundary-rows.txt") row(s)"
  echo "  zz rows leaked: $(wc -l < "$OUTDIR/s5-zz-rows.txt")"
  echo
  echo "S6 locale: zh=[$(cat "$OUTDIR/s6-zh.txt")] C=[$(cat "$OUTDIR/s6-c.txt")]"
} > "$OUTDIR/summary.txt"

cat "$OUTDIR/summary.txt"
