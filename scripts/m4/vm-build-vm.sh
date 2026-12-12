#!/usr/bin/env bash
# Runs INSIDE the VM as m4 (stdin from vm-build.sh). Locked offline
# release build + dependency-closure record.
set -euo pipefail
. "$HOME/.cargo/env"
# VENDOR_NAME (from vm-build.sh): directory the vendor tarball unpacks to.
V=${VENDOR_NAME:-vendor-m4}
cd ~/build
rm -rf src "$V"
mkdir -p src/.cargo
tar xf ~/incoming/src.tar -C src
tar xzf ~/incoming/"$V".tar.gz
printf '\n' >> src/.cargo/config.toml
cat >> src/.cargo/config.toml <<CFG
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/home/m4/build/$V"
CFG
cd src
echo "== source tree ${SRC_TREE:-HEAD} vendor $V =="
echo "== rustc/cargo =="; rustc --version; cargo --version
echo "== build start $(date -Is) =="
# One invocation per package on purpose: cargo unifies dependency
# features across everything built together, and m0-panel's zbus "tokio"
# feature (D1 route A, ADR 0013) would otherwise hand tokio to
# m0-settings and m0-launcher too (+2.4 MiB PSS / +2 threads for
# settings, +12 % binary). Built alone they keep the async-io zbus they
# always had; the panel's own feature set is unchanged either way.
for pkg in m0-panel m0-settings m0-launcher; do
  echo "== cargo build -p $pkg $(date -Is) =="
  time cargo build --release --locked --offline -p "$pkg" 2>&1 | tail -40
done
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
