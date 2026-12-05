#!/bin/bash
# Host (sway 1.7 / wlroots 0.15) regression of the popup destroy fix + ci.yml steps,
# same cargo env as evidence 0025 gates/gates-host.sh; harness as the unprivileged m0run.
export CARGO_HOME=/data/caches/.cargo RUSTUP_HOME=/data/caches/.rustup CARGO_TARGET_DIR=/data/caches/opencoder-target
export PATH="$CARGO_HOME/bin:$PATH"
V='source.vendored-sources.directory="/data/caches/vendor-m4"'
OUT=/data/caches/ci-repro/host; S=$OUT/summary.txt; : > "$S"
cd /data2/linuxrui || exit 1
echo "HEAD=$(git rev-parse --short HEAD) dirty=$(git status --porcelain | wc -l) sway=$(sway --version) $(date -Is)" | tee -a "$S"
echo "toolchain: $(rustc --version) / $(cargo fmt --version) / $(cargo clippy --version)" | tee -a "$S"
step() { local name=$1 t0=$SECONDS; shift; ( "$@" ) > "$OUT/$name.log" 2>&1; local rc=$?; echo "STEP $name EXIT=$rc $(( SECONDS - t0 ))s" | tee -a "$S"; }
step fmt    cargo fmt --all --check
step clippy cargo clippy --workspace --all-targets --locked --offline --config "$V" -- -D warnings
step test   cargo test --workspace --locked --offline --config "$V"
grep -E '^test result' "$OUT/test.log" | awk '{p+=$4; f+=$6} END {print "TEST_TOTAL passed=" p " failed=" f}' | tee -a "$S"
step build  cargo build --workspace --locked --offline --config "$V" --bins
H=$OUT/ci-harness; rm -rf "$H"; mkdir -p "$H"; chown m0run:m0run "$H"
t0=$SECONDS
runuser -u m0run -- env PATH="$PATH" HOME=/home/m0run bash /data2/linuxrui/scripts/ci-harness.sh \
  /data/caches/opencoder-target/debug "$H" m2-menu m2-notify panel > "$OUT/harness.log" 2>&1; rc=$?
echo "STEP harness(m2-menu m2-notify panel, as m0run) EXIT=$rc $(( SECONDS - t0 ))s" | tee -a "$S"
cat "$H/verdicts.txt" 2>/dev/null | tee -a "$S"
echo "LEFTOVER m0run procs:"; ps -u m0run -o pid,etime,args | grep -v grep | cut -c1-130
echo "HOST-RUN-DONE $(date +%T)" | tee -a "$S"
