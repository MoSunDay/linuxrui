#!/bin/bash
# M4.1 closeout: plan §10.2 commands on the working tree (final run 2026-11-26 07:49 CST on HEAD 7ec05fc + T7 working tree = src tree 8fe59cfa for code), outputs -> /data/caches/m4/i1/gates-m41/
cd /data2/linuxrui || exit 1
export CARGO_HOME=/data/caches/.cargo RUSTUP_HOME=/data/caches/.rustup CARGO_TARGET_DIR=/data/caches/opencoder-target
export PATH="$CARGO_HOME/bin:$PATH"
OUT=/data/caches/m4/i1/gates-m41; mkdir -p "$OUT"
V='source.vendored-sources.directory="/data/caches/vendor-m4"'
echo "HEAD=$(git rev-parse HEAD) dirty=$(git status --porcelain | wc -l) $(date -Is)"
echo "toolchain: $(rustc --version) / $(cargo --version) / $(cargo fmt --version) / $(cargo clippy --version)"
t0=$(date +%s)
cargo fmt --all --check > "$OUT/fmt-check.log" 2>&1; echo "FMT_EXIT=$?"
cargo clippy --workspace --all-targets --locked --offline --config "$V" -- -D warnings > "$OUT/clippy.log" 2>&1; echo "CLIPPY_EXIT=$?"
cargo test --workspace --locked --offline --config "$V" > "$OUT/test-ws.log" 2>&1; echo "TEST_EXIT=$?"
grep -E "^test result" "$OUT/test-ws.log" | awk '{p+=$4; f+=$6} END {print "TEST_TOTAL passed=" p " failed=" f}'
/data/caches/m4/tools/audit/cargo-audit-x86_64-unknown-linux-musl-v0.23.0/cargo-audit audit \
  --db /data/caches/m4/cargo-home/advisory-db --no-fetch --file Cargo.lock > "$OUT/audit.log" 2>&1; echo "AUDIT_EXIT=$?"
CARGO_HOME=/data/caches/m4/cargo-deny-home /data/caches/m4/tools/deny/cargo-deny-0.22.0-x86_64-unknown-linux-musl/cargo-deny \
  --config deny.toml check bans licenses sources > "$OUT/deny.log" 2>&1; echo "DENY_BANS_LICENSES_SOURCES_EXIT=$?"
cargo tree --locked --offline -e features,normal,build --config "$V" > "$OUT/cargo-tree.txt" 2>"$OUT/cargo-tree.err"; echo "TREE_EXIT=$? lines=$(wc -l < "$OUT/cargo-tree.txt")"
for b in m0-launcher m0-panel m0-settings; do echo "== ldd $b"; ldd /data/caches/m4/out-deb12/$b; done > "$OUT/ldd-out-deb12.txt" 2>&1; echo "LDD_EXIT=$?"
echo "X11_HITS=$(grep -cE 'libX11|libxcb|libXext|libXrender|libXfixes' "$OUT/ldd-out-deb12.txt")"
diff /tmp/Cargo.lock.base Cargo.lock > "$OUT/lock-diff.txt"; echo "LOCK_DIFF_EXIT=$? (+lines=$(grep -c '^>' "$OUT/lock-diff.txt") -lines=$(grep -c '^<' "$OUT/lock-diff.txt"))"
echo "elapsed=$(( $(date +%s) - t0 ))s"
echo GATES-DONE
