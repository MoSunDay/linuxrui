#!/usr/bin/env bash
# Runs INSIDE the Debian 12 VM (root via sudo) — full M4 measure suite
# (§9.2 all rows on the fixed VM). Stages are fault-isolated: a stage
# FAIL is recorded and the suite continues (M1-M3 graded-report rule).
# NOTE: runs as root (drop_caches + m0run helper user), but every input
# tree lives under /home/m4 (m4 user home) — explicit paths, never ~.
set -uo pipefail
H=/home/m4
S=$H/m4-scripts; M=$H/m4-measure; REL=$H/build/src/target/release
STAGE_TO=${STAGE_TO:-1800}
mkdir -p "$M"; cd "$M"; rm -f "$M/stages.txt"
# m4-*.sh source $DIR/../headless-session.sh (repo layout scripts/m4/);
# the staged copies are flat, so provide the parent-dir view via symlink.
ln -sf "$S/headless-session.sh" "$H/headless-session.sh"

stage() {  # stage <name> <cmd...>: run, capture rc, keep going
  local name=$1; shift
  echo "=== STAGE $name START $(date -Is) ==="
  timeout "$STAGE_TO" "$@" > "$M/$name.log" 2>&1
  local rc=$?
  echo "=== STAGE $name END rc=$rc $(date -Is) ==="
  echo "$name rc=$rc" >> "$M/stages.txt"
  return 0
}

id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run

# locked-build artifacts must all be present (m2 helpers are [[bin]]
# targets of m0-panel, NOT cargo examples — see crates/m0-panel/Cargo.toml)
for b in m0-launcher m0-panel m0-settings m2-sni-item m2-notify-client; do
  [ -x "$REL/$b" ] || { echo "FATAL missing $REL/$b" | tee "$M/FATAL.txt"; exit 2; }
done

{ date -Is; cat /var/log/m4/env.txt 2>/dev/null
  echo "governor=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null || echo none)"
  echo "cmdline=$(cat /proc/cmdline)"
  echo "swappiness=$(cat /proc/sys/vm/swappiness)"
  echo "thp=$(cat /sys/kernel/mm/transparent_hugepage/enabled 2>/dev/null || echo none)"
  sway --version; perf --version 2>&1 | head -1
  echo "binaries:"; sha256sum "$REL"/m0-{launcher,panel,settings} \
    "$REL"/m2-{sni-item,notify-client}
} > "$M/env.txt" 2>&1

stage m1-launcher bash "$S/m1-measure.sh" "$REL/m0-launcher" "$M/m1"
# m2-measure.sh defaults pick m2-sni-item / m2-notify-client as siblings
# of the panel binary inside the same target/release dir.
stage m2-s1 bash "$S/m2-measure.sh" s1-panel-warm "$M/m2-s1" "$REL/m0-panel"
stage m2-s2 bash "$S/m2-measure.sh" s2-panel-cold "$M/m2-s2" "$REL/m0-panel"
stage m2-s3 bash "$S/m2-measure.sh" s3-notify-warm "$M/m2-s3" "$REL/m0-panel"
stage m2-s4 bash "$S/m2-measure.sh" s4-notify-cold "$M/m2-s4" "$REL/m0-panel"
stage m2-s5 bash "$S/m2-measure.sh" s5-resident "$M/m2-s5" "$REL/m0-panel"
stage m2-s6 bash "$S/m2-measure.sh" s6-idle "$M/m2-s6" "$REL/m0-panel"
stage m3-s1 bash "$S/m3-measure.sh" s1-settings-warm "$M/m3-s1" "$REL/m0-settings"
stage m3-s2 bash "$S/m3-measure.sh" s2-settings-cold "$M/m3-s2" "$REL/m0-settings"
stage m3-s3 bash "$S/m3-measure.sh" s3-settings-pss "$M/m3-s3" "$REL/m0-settings"
stage m4-idle-600 bash "$S/m4-idle-600.sh" "$REL/m0-panel" "$REL/m2-sni-item" "$M/m4-idle"
stage m4-cycles-100 bash "$S/m4-cycles-100.sh" "$REL/m0-panel" "$REL/m0-launcher" "$M/m4-cycles"
stage m4-settings-pages bash "$S/m4-settings-pages.sh" "$REL/m0-settings" "$M/m4-pages"

tar -C "$H" -czf "$H/m4-measure.tar.gz" m4-measure
echo "MEASURE-SUITE-DONE"
cat "$M/stages.txt"
