#!/usr/bin/env bash
# Runs INSIDE the VM as m4 (stdin from vm-build.sh). Locked offline
# release build + dependency-closure record.
set -euo pipefail
. "$HOME/.cargo/env"
cd ~/build
rm -rf src vendor-m0
mkdir -p src/.cargo
tar xf ~/incoming/src.tar -C src
tar xzf ~/incoming/vendor-m0.tar.gz
cat > src/.cargo/config.toml <<'CFG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/home/m4/build/vendor-m0"
CFG
cd src
echo "== rustc/cargo =="; rustc --version; cargo --version
echo "== build start $(date -Is) =="
time cargo build --release --locked --offline 2>&1 | tail -40
echo "== build end $(date -Is) =="
for b in m0-launcher m0-panel m0-settings; do
  test -x "target/release/$b"
done
echo "== artifacts =="
cd target/release
sha256sum m0-launcher m0-panel m0-settings
for b in m0-launcher m0-panel m0-settings; do
  echo "-- ldd $b"; ldd "$b"; echo
done > ldd-all.txt
echo "== versions =="
./m0-settings --help >/dev/null 2>&1 || true
echo BUILD-VM-DONE
