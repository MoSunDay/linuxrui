#!/bin/bash
# Clean-room reproduction of .github/workflows/ci.yml on ubuntu:24.04 with the
# pinned 1.97.1 toolchain, as the unprivileged user "runner" like GitHub.
# Phase A = ci.yml as of 71117ed (no system packages before cargo) -> expect FAIL.
# Phase B = fixed ci.yml (system packages first, ci-harness.sh driver) -> expect PASS.
set -u
export DEBIAN_FRONTEND=noninteractive PATH=/sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export CARGO_HOME=/cargo-home CARGO_TARGET_DIR=/target CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16
S=/out/summary.txt; : > "$S"
step() { # step <name> <cmd...>
  local name=$1 t0=$SECONDS; shift
  echo "[$(date +%T)] START $name"
  ( "$@" ) > "/out/$name.log" 2>&1; local rc=$?
  echo "STEP $name EXIT=$rc $(( SECONDS - t0 ))s" >> "$S"
  echo "[$(date +%T)] END   $name EXIT=$rc"
  return $rc
}
as_runner() { su - runner -c "cd /work && export PATH=$PATH CARGO_HOME=$CARGO_HOME CARGO_TARGET_DIR=$CARGO_TARGET_DIR CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=16 && $*"; }

echo "== image: $(. /etc/os-release && echo $PRETTY_NAME) kernel $(uname -r)"
sed -i 's|http://archive.ubuntu.com/ubuntu|http://mirrors.aliyun.com/ubuntu|; s|http://security.ubuntu.com/ubuntu|http://mirrors.aliyun.com/ubuntu|' /etc/apt/sources.list.d/ubuntu.sources
step A0-apt-baseline bash -c 'apt-get update -qq && apt-get install -y -qq gcc libc6-dev pkg-config'
mkdir -p /cargo-home /work && printf '[source.crates-io]\nreplace-with = "vendored-sources"\n[source.vendored-sources]\ndirectory = "/vendor"\n' > /cargo-home/config.toml
tar -C /src --exclude=./target -cf - . | tar -C /work -xf -
id runner >/dev/null 2>&1 || useradd -m -s /bin/bash runner
chown -R runner:runner /work /cargo-home /target /out
as_runner 'rustc --version; cargo clippy --version; cargo fmt --version; pkg-config --exists xkbcommon && echo "xkbcommon.pc: present" || echo "xkbcommon.pc: ABSENT (same as runner run #8)"; pkg-config --exists fontconfig && echo "fontconfig.pc: present" || echo "fontconfig.pc: ABSENT"' | tee /out/A-toolchain.log

echo "===== PHASE A: ci.yml @ 71117ed (expect clippy + release build to FAIL)"
step A1-fmt        as_runner 'cargo fmt --all --check'
step A2-clippy     as_runner 'cargo clippy --workspace --all-targets --locked --offline -- -D warnings'
step A3-build-rel  as_runner 'cargo build --workspace --release --locked --offline --bins'

echo "===== PHASE B: fixed ci.yml (system packages first, ci-harness.sh driver)"
step B0-apt        bash -c 'apt-get install -y -qq libxkbcommon-dev libfontconfig1-dev sway grim python3-pil dbus fonts-noto-cjk && command -v dbus-run-session && python3 -c "import PIL; print(\"PIL\", PIL.__version__)"'
step B1-fmt        as_runner 'cargo fmt --all --check'
step B2-clippy     as_runner 'cargo clippy --workspace --all-targets --locked --offline -- -D warnings'
step B3-test       as_runner 'cargo test --workspace --locked --offline'
grep -E '^test result' /out/B3-test.log | awk '{p+=$4; f+=$6} END {print "TEST_TOTAL passed=" p " failed=" f}' | tee -a "$S"
step B4-build-bins as_runner 'cargo build --workspace --locked --offline --bins'
echo "[$(date +%T)] START B5-harness"
as_runner 'bash scripts/ci-harness.sh target/debug target/ci-harness' > /out/B5-harness.log 2>&1; rc=$?
echo "STEP B5-harness EXIT=$rc" >> "$S"; echo "[$(date +%T)] END   B5-harness EXIT=$rc"
step B6-build-rel  as_runner 'cargo build --workspace --release --locked --offline --bins'
step B7-ldd        as_runner 'set -e; for b in target/release/m0-launcher target/release/m0-panel target/release/m0-settings; do echo "== ldd $b"; ldd "$b" | tee -a ldd.txt; if grep -E "libX11|libxcb|libXext|libXrender|libXfixes" ldd.txt; then echo "X11 client library leaked into $b" >&2; exit 1; fi; done; echo "LDD_GATE=PASS (no X11 client libs)"'
echo "RUN-DONE $(date +%T)"; cat "$S"
