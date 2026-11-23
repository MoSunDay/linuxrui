#!/bin/bash
# I1 host regression: the T6.3 harness set against the event-ized panel (debug build).
cd /data2/linuxrui || exit 1
T=/data/caches/opencoder-target/debug
O=/data/caches/m4/i1/host-harness
CFG='source.vendored-sources.directory="/data/caches/vendor-m4"'
export CARGO_TARGET_DIR=/data/caches/opencoder-target
cargo build --workspace --locked --offline --config "$CFG" > "$O/build-final.log" 2>&1; echo "BUILD EXIT=$?" >> "$O/build.log"
: > "$O/verdicts-final.txt"
run() { local name=$1; shift; echo "=== $name $(date +%T)"; bash "$@" > "$O/$name.log" 2>&1; local rc=$?; echo "$name EXIT=$rc" | tee -a "$O/verdicts-final.txt"; }
run run         scripts/sway-headless-run.sh      "$T/m0-prototype" "$O/run"
run panel       scripts/sway-headless-panel.sh    "$T/m0-panel" "$O/panel"
run m2-tasklist scripts/sway-headless-m2.sh tasklist "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-tasklist"
run m2-sni      scripts/sway-headless-m2.sh sni      "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-sni" "$T/m2-sni-item"
run m2-menu     scripts/sway-headless-m2.sh menu     "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-menu" "$T/m2-sni-item"
run m2-notify   scripts/sway-headless-m2.sh notify   "$T/m0-panel" "$T/m2-toplevel-client" "$O/m2-notify" "$T/m2-notify-client"
run launcher    scripts/sway-headless-launcher.sh "$T/m0-launcher" "$O/launcher"
run m3          scripts/sway-headless-m3.sh "$T/m0-panel" "$O/m3" all
run fault-matrix scripts/m3-fault-matrix.sh "$T/m0-settings" "$O/fault-matrix"
run t53-ink     scripts/t53-ink-audit.sh "$O/t53-ink"
run t54         scripts/t54-settings.sh "$T/m0-settings" "$O/t54"
echo "ALL DONE $(date +%T)" | tee -a "$O/verdicts-final.txt"
