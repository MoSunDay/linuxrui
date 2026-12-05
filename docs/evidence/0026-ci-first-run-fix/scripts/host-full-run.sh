#!/bin/bash
# Host (sway 1.7 / wlroots 0.15.1) full 11-group regression of this batch's working tree,
# same convention as evidence 0025 host-harness (whole driver as the unprivileged m0run).
OUT=/data/caches/ci-repro/host/full; mkdir -p "$OUT"
H=$OUT/ci-harness; rm -rf "$H"; mkdir -p "$H"; chown m0run:m0run "$H"
S=$OUT/summary.txt
echo "HEAD=$(git -C /data2/linuxrui rev-parse --short HEAD) dirty=$(git -C /data2/linuxrui status --porcelain | wc -l) sway=$(sway --version) $(date -Is)" > "$S"
t0=$SECONDS
runuser -u m0run -- env PATH="$PATH" HOME=/home/m0run bash /data2/linuxrui/scripts/ci-harness.sh \
  /data/caches/opencoder-target/debug "$H" > "$OUT/harness.log" 2>&1; rc=$?
echo "STEP harness(11 groups, as m0run) EXIT=$rc $(( SECONDS - t0 ))s" | tee -a "$S"
cat "$H/verdicts.txt" 2>/dev/null | tee -a "$S"
echo "LEFTOVER m0run procs:" | tee -a "$S"; ps -u m0run -o pid,etime,args | grep -v grep | cut -c1-130 | tee -a "$S"
echo "HOST-FULL-DONE $(date +%T)" | tee -a "$S"
