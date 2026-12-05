#!/bin/bash
# Rerun only the harness step in the snapshotted container (apt state kept), with the fixed driver.
set -u
export PATH=/sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
cp /src/scripts/ci-harness.sh /work/scripts/ci-harness.sh && chown runner:runner /work/scripts/ci-harness.sh
chmod +x /out; chown runner:runner /out
t0=$SECONDS
su - runner -c "cd /work && export PATH=$PATH CARGO_HOME=/cargo-home CARGO_TARGET_DIR=/target CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16 && bash scripts/ci-harness.sh /target/debug /target/ci-harness" > /out/B5-harness.log 2>&1; rc=$?
echo "STEP B5-harness(rerun) EXIT=$rc $(( SECONDS - t0 ))s" | tee -a /out/summary.txt
tail -15 /out/B5-harness.log
