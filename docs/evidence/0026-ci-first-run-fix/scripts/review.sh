#!/bin/bash
# Phase R (review re-run): F1 applied in popup.rs (destroy = buffers + drop(layer);
# the former explicit wl_surface.destroy() was a silent no-op on a dead proxy).
# Mirrors the ci.yml gates + 11 harness groups + release build + real-path ldd, as
# the unprivileged runner, on the ci-repro-snap:b0 image (sway 1.9 / wlroots 0.17.1).
set -u
export DEBIAN_FRONTEND=noninteractive PATH=/sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export CARGO_HOME=/cargo-home CARGO_TARGET_DIR=/target CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16
S=/out/summary-r.txt; : > "$S"
step() { local name=$1 t0=$SECONDS; shift; echo "[$(date +%T)] START $name"; ( "$@" ) > "/out/$name.log" 2>&1; local rc=$?; echo "STEP $name EXIT=$rc $(( SECONDS - t0 ))s" >> "$S"; echo "[$(date +%T)] END   $name EXIT=$rc"; return 0; }
as_runner() { su - runner -c "cd /work && export PATH=$PATH CARGO_HOME=$CARGO_HOME CARGO_TARGET_DIR=$CARGO_TARGET_DIR CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16 && $*"; }
rm -rf /work && mkdir -p /work
tar -C /src --exclude=./target -cf - . | tar -C /work -xf -; chown -R runner:runner /work
{ echo "date=$(date -Is)"; sway --version; sha256sum /work/crates/m0-panel/src/popup.rs; echo "explicit surface.destroy() calls in popup.rs: $(grep -c 'self.surface.destroy()' /work/crates/m0-panel/src/popup.rs)"; } > /out/R0-tree.txt 2>&1
# The b0 snapshot predates Phase C's runtime apt of bc (verify2.sh C0): install it again.
step R0-apt-bc     bash -c 'apt-get update -qq && apt-get install -y -qq bc && command -v bc'
step R1-fmt        as_runner 'cargo fmt --all --check'
step R2-clippy     as_runner 'cargo clippy --workspace --all-targets --locked --offline -- -D warnings'
step R3-test       as_runner 'cargo test --workspace --locked --offline'
grep -E '^test result' /out/R3-test.log | awk '{p+=$4; f+=$6} END {print "TEST_TOTAL passed=" p " failed=" f}' | tee -a "$S"
step R4-build-bins as_runner 'cargo build --workspace --locked --offline --bins'
H=/target/ci-harness-review; rm -rf "$H"; mkdir -p "$H"; chown runner:runner "$H"
step R5-harness    as_runner "bash scripts/ci-harness.sh /target/debug $H"
cp "$H/verdicts.txt" /out/R5-verdicts.txt 2>/dev/null
step R6-build-rel  as_runner 'cargo build --workspace --release --locked --offline --bins'
rm -f /out/R7-ldd-release.txt
step R7-ldd        as_runner 'set -e; for b in m0-launcher m0-panel m0-settings; do echo "== ldd /target/release/$b"; test -x /target/release/$b; ldd /target/release/$b | tee -a /out/R7-ldd-release.txt; if grep -E "libX11|libxcb|libXext|libXrender|libXfixes" /out/R7-ldd-release.txt; then echo "X11 client library leaked into $b" >&2; exit 1; fi; done; echo "LDD_GATE=PASS (no X11 client libs)"'
echo "RUN-DONE $(date +%T)" >> "$S"
tail -12 "$S"
