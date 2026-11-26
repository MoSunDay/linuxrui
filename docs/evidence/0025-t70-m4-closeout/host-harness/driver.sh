#!/usr/bin/env bash
# Host harness driver (T6.3 11 groups). Must run as the unprivileged session
# user (runuser -u m0run -- bash /tmp/t70-harness-m41.sh [groups]) — as root the
# shell's `> file` redirects create root-owned 644 logs that m0run cannot
# write (panel dies with rc=101 "failed printing to stderr", empty logs).
cd /data2/linuxrui || exit 1
T=/data/caches/opencoder-target/debug
O=/data/caches/m4/i1/host-harness-m41b
[ -w "$O" ] || { echo "outdir $O not writable by $(id -un)"; exit 1; }
WANTED=${*:-"run panel m2-tasklist m2-sni m2-menu m2-notify launcher m3 fault-matrix t53-ink t54"}
run() { local name=$1; shift; echo "=== $name $(date +%T)"; bash "$@" > "$O/$name.log" 2>&1; local rc=$?; echo "$name EXIT=$rc" | tee -a "$O/verdicts.txt"; }
for g in $WANTED; do case $g in
  run)         run run         scripts/sway-headless-run.sh "$T/m0-prototype" "$O/run";;
  panel)       run panel       scripts/sway-headless-panel.sh "$T/m0-panel" "$O/panel";;
  m2-tasklist) run m2-tasklist scripts/sway-headless-m2.sh tasklist "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-tasklist";;
  m2-sni)      run m2-sni      scripts/sway-headless-m2.sh sni "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-sni" "$T/m2-sni-item";;
  m2-menu)     run m2-menu     scripts/sway-headless-m2.sh menu "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-menu" "$T/m2-sni-item";;
  m2-notify)   run m2-notify   scripts/sway-headless-m2.sh notify "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-notify" "$T/m2-notify-client";;
  launcher)    run launcher    scripts/sway-headless-launcher.sh "$T/m0-launcher" "$O/launcher";;
  m3)          run m3          scripts/sway-headless-m3.sh "$T/m0-panel" "$O/m3" all;;
  fault-matrix) run fault-matrix scripts/m3-fault-matrix.sh "$T/m0-settings" "$O/fault-matrix";;
  t53-ink)     run t53-ink     scripts/t53-ink-audit.sh "$O/t53-ink" "$T/text-ink-audit";;
  t54)         run t54         scripts/t54-settings.sh "$T/m0-settings" "$O/t54" all;;
  *) echo "unknown group $g" | tee -a "$O/verdicts.txt";;
esac; done
echo "ALL DONE $(date +%T)" | tee -a "$O/verdicts.txt"
