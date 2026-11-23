#!/usr/bin/env bash
# T6.4: locked offline release build INSIDE the fixed VM (plan §10.2).
# Usage: vm-build.sh deb12|fedora
# Host steps: ship git-archive source + vendor tarball; guest builds
# with --locked --offline against the vendored registry. The pull-back
# of binaries + ldd closure into /data/caches/m4/out-<name>/ is a
# SEPARATE step (scripts/m4/vm-pull.sh) so it never overlaps a measure run.
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"
NAME=${1:?usage: vm-build.sh <deb12|fedora>}
VEND=/data/caches/m4/vendor-m0.tar.gz
[ -f "$VEND" ] || { echo "missing $VEND (run the vendor tar unit first)" >&2; exit 2; }
OUT="/data/caches/m4/out-$NAME"; mkdir -p "$OUT"
LOG=/data/caches/m4/logs/build-$NAME.log

systemd-run --unit="m4-build-$NAME" --collect bash -c "
set -e
git -C '$REPO' archive HEAD -o /data/caches/m4/src.tar
ssh -i '$VM_KEYS/id_ed25519' -p $(vm_port "$NAME") \
  -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR m4@127.0.0.1 'mkdir -p incoming build'
scp -i '$VM_KEYS/id_ed25519' -P $(vm_port "$NAME") \
  -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR /data/caches/m4/src.tar '$VEND' m4@127.0.0.1:incoming/
\"$DIR/vm-ssh.sh\" $NAME 'bash -s' < '$DIR/vm-build-vm.sh' > '$LOG' 2>&1
echo BUILD-ORCHESTRATION-DONE rc=0 >> '$LOG'
" && echo "build unit m4-build-$NAME started; log: $LOG"
