#!/usr/bin/env bash
# T6.4: pull the locked-build artifacts of one fixed VM back into
# /data/caches/m4/out-<name>/ (the three release binaries + ldd-all.txt
# written by vm-build-vm.sh), verifying sha256 on both sides. Kept apart
# from vm-build.sh on purpose: never run it while a measurement suite is
# in progress in that VM (scp I/O would perturb the numbers, §9.1).
# Usage: vm-pull.sh <deb12|fedora>
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"
NAME=${1:?usage: vm-pull.sh <deb12|fedora>}
vm_ssh_key
PORT=$(vm_port "$NAME")
REL=/home/m4/build/src/target/release
OUT="$VM_ROOT/out-$NAME"
BINS="m0-launcher m0-panel m0-settings"
opts=(-i "$VM_KEYS/id_ed25519" -o StrictHostKeyChecking=no
      -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)

for f in $BINS ldd-all.txt; do
  "$DIR/vm-ssh.sh" "$NAME" "test -e $REL/$f" \
    || { echo "vm-pull: $REL/$f missing in $NAME (run vm-build.sh first)" >&2; exit 2; }
done
mkdir -p "$OUT"
# ldd-all.txt is part of the pulled evidence set (the §10.2
# no-X11-client gate reads it), so it is checksummed with the binaries
# instead of being copied on trust.
"$DIR/vm-ssh.sh" "$NAME" "cd $REL && sha256sum $BINS ldd-all.txt" > "$OUT/SHA256SUMS.vm"
for f in $BINS ldd-all.txt; do
  scp -P "$PORT" "${opts[@]}" "m4@127.0.0.1:$REL/$f" "$OUT/$f"
done
(cd "$OUT" && sha256sum -c SHA256SUMS.vm)
echo "vm-pull: $BINS + ldd-all.txt -> $OUT (sha256 verified against the VM)"
