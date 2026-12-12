#!/bin/sh
# Runs INSIDE the Debian 12 VM as user m4 (uploaded+executed by
# vm-provision.sh). Idempotent: safe to re-run.
set -e
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends \
  build-essential pkg-config libxkbcommon-dev libfontconfig1-dev \
  libwayland-client0 libwayland-cursor0 \
  sway grim jq python3 dbus sysstat psmisc fonts-dejavu-core \
  linux-perf bpftrace curl ca-certificates xz-utils git rsync
if [ ! -x "$HOME/.cargo/bin/rustc" ]; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y \
    --default-toolchain 1.100.1 --profile minimal
fi
. "$HOME/.cargo/env"
rustc --version
if ! command -v hyperfine >/dev/null 2>&1; then
  curl -sSL https://github.com/sharkdp/hyperfine/releases/download/v1.19.0/hyperfine-v1.19.0-x86_64-unknown-linux-gnu.tar.gz \
    | tar xz -C /tmp
  sudo install -m755 /tmp/hyperfine-v1.19.0-x86_64-unknown-linux-gnu/hyperfine /usr/local/bin/hyperfine
fi
hyperfine --version
sway --version
echo PROVISION-DONE
