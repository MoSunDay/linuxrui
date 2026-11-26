#!/usr/bin/env bash
# T6.7: regenerate the SBOM inputs committed under docs/sbom/.
#   cargo-tree.txt  cargo tree (needs the vendored CARGO_HOME or a
#                   network-enabled one; release used --offline)
#   licenses.txt    Cargo.lock x vendored-sources license join
# Usage: sbom-gen.sh [vendor-dir]   (default /data/caches/vendor-m4)
# The vendor dir also feeds cargo's source replacement for the tree, so
# the run does not depend on ~/.cargo/config.toml (which may point at a
# stale vendor dir).
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
VENDOR=${1:-/data/caches/vendor-m4}
OUT=$REPO/docs/sbom; mkdir -p "$OUT"
CARGO_HOME=${CARGO_HOME:-/data/caches/.cargo}

CARGO_HOME="$CARGO_HOME" cargo tree --locked --offline \
  --config "source.vendored-sources.directory=\"$VENDOR\"" -e normal \
  --target x86_64-unknown-linux-gnu --prefix depth --charset ascii \
  > "$OUT/cargo-tree.txt"

python3 - "$VENDOR" > "$OUT/licenses.txt" <<'PY'
import re, sys, collections
vendor = sys.argv[1]
lock = []
for blk in open('Cargo.lock').read().split('[[package]]'):
    nm = re.search(r'^name = "([^"]+)"', blk, re.M)
    vr = re.search(r'^version = "([^"]+)"', blk, re.M)
    if nm and vr:
        lock.append((nm.group(1), vr.group(1)))
rows, missing = [], []
for nm, vr in lock:
    try:
        t = open(f'{vendor}/{nm}-{vr}/Cargo.toml', errors='replace').read()
    except FileNotFoundError:
        missing.append(f'{nm}-{vr}'); continue
    li = re.search(r'^license\s*=\s*"([^"]+)"', t, re.M)
    rows.append((nm, vr, li.group(1) if li else 'NO-LICENSE-FIELD'))
print('# Per-crate license inventory — Cargo.lock x86_64-unknown-linux-gnu set')
print('# (all-features off; lock packages joined to vendored sources)')
print(f'# entries: {len(rows)}  vendor-dir-miss: {len(missing)}')
print('#')
for lic, n in collections.Counter(r[2] for r in rows).most_common():
    print(f'# {n:4d}  {lic}')
print('#')
print('# crate\tversion\tlicense')
for r in sorted(rows):
    print('\t'.join(r))
if missing:
    print('# MISSING FROM VENDOR:', *missing)
PY
echo "sbom regenerated: $OUT"
