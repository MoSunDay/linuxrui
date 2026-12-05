#!/bin/bash
# Phase C (cont.): release build of the fixed tree + the ci.yml ldd gate with
# the container's real target dir (/target; the B7 step looked in /work/target).
set -u
export DEBIAN_FRONTEND=noninteractive PATH=/sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export CARGO_HOME=/cargo-home CARGO_TARGET_DIR=/target CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16
S=/out/summary-c.txt
step() { local name=$1 t0=$SECONDS; shift; echo "[$(date +%T)] START $name"; ( "$@" ) > "/out/$name.log" 2>&1; local rc=$?; echo "STEP $name EXIT=$rc $(( SECONDS - t0 ))s" >> "$S"; echo "[$(date +%T)] END   $name EXIT=$rc"; return $rc; }
as_runner() { su - runner -c "cd /work && export PATH=$PATH CARGO_HOME=$CARGO_HOME CARGO_TARGET_DIR=$CARGO_TARGET_DIR CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16 && $*"; }
tar -C /src --exclude=./target -cf - . | tar -C /work -xf -; chown -R runner:runner /work
echo "NOTE B7-ldd (earlier) looked for target/release under /work: vacuous; redone here against /target/release" >> "$S"
step C6-build-rel as_runner 'cargo build --workspace --release --locked --offline --bins'
step C7-ldd as_runner 'set -e; for b in m0-launcher m0-panel m0-settings; do echo "== ldd /target/release/$b"; test -x /target/release/$b; ldd /target/release/$b | tee -a /out/ldd-release.txt; if grep -E "libX11|libxcb|libXext|libXrender|libXfixes" /out/ldd-release.txt; then echo "X11 client library leaked into $b" >&2; exit 1; fi; done; echo "LDD_GATE=PASS (no X11 client libs)"'
echo "RUN-DONE $(date +%T)" >> "$S"; tail -4 "$S"
