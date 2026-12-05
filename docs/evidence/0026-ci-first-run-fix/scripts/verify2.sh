#!/bin/bash
# Phase C (snapshot of the clean-room container): the fixed code — popup
# destroy ordering, bc, harness portability (pkill user, t54 non-root,
# dbus-daemon/sleep tree kill) — through the fixed ci.yml steps as the
# unprivileged "runner": fmt, clippy -D warnings, test, build bins, 11 groups.
set -u
export DEBIAN_FRONTEND=noninteractive PATH=/sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export CARGO_HOME=/cargo-home CARGO_TARGET_DIR=/target CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16
S=/out/summary-c.txt; : > "$S"
step() { # step <name> <cmd...>
  local name=$1 t0=$SECONDS; shift
  echo "[$(date +%T)] START $name"
  ( "$@" ) > "/out/$name.log" 2>&1; local rc=$?
  echo "STEP $name EXIT=$rc $(( SECONDS - t0 ))s" >> "$S"
  echo "[$(date +%T)] END   $name EXIT=$rc"
  return $rc
}
as_runner() { su - runner -c "cd /work && export PATH=$PATH CARGO_HOME=$CARGO_HOME CARGO_TARGET_DIR=$CARGO_TARGET_DIR CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16 && $*"; }

echo "== image: $(. /etc/os-release && echo $PRETTY_NAME); sway $(sway --version)"
tar -C /src --exclude=./target -cf - . | tar -C /work -xf -
chown -R runner:runner /work /target /out
echo "== synced working tree:"; (cd /work && git status --short | head -20)

step C0-apt-bc     bash -c 'apt-get update -qq && apt-get install -y -qq bc && command -v bc'
step C1-fmt        as_runner 'cargo fmt --all --check'
step C2-clippy     as_runner 'cargo clippy --workspace --all-targets --locked --offline -- -D warnings'
step C3-test       as_runner 'cargo test --workspace --locked --offline'
grep -E '^test result' /out/C3-test.log | awk '{p+=$4; f+=$6} END {print "TEST_TOTAL passed=" p " failed=" f}' | tee -a "$S"
step C4-build-bins as_runner 'cargo build --workspace --locked --offline --bins'
echo "[$(date +%T)] START C5-harness"
as_runner 'bash scripts/ci-harness.sh /target/debug /target/ci-harness2' > /out/C5-harness.log 2>&1; rc=$?
echo "STEP C5-harness EXIT=$rc" >> "$S"; echo "[$(date +%T)] END   C5-harness EXIT=$rc"
echo "== leftover runner processes after the harness:"; ps -u runner -o pid,etime,args | grep -v grep | cut -c1-140
echo "RUN-DONE $(date +%T)"; cat "$S"
