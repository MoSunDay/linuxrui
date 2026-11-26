#!/usr/bin/env bash
# T6.4: locked offline release build INSIDE the fixed VM (plan §10.2).
# Usage: [M4_SRC=worktree] [M4_VENDOR_TGZ=<tarball>] vm-build.sh deb12|fedora
# Host steps: ship git-archive source + vendor tarball; guest builds
# with --locked --offline against the vendored registry. Source is HEAD
# by default; M4_SRC=worktree snapshots the uncommitted working tree
# through a temporary index (the real index is untouched) so a pre-tag
# measurement can run before the commit. The vendor tarball (default
# vendor-m4.tar.gz) is unpacked as ~/build/<its basename> and the guest
# cargo config points at that directory. The pull-back
# of binaries + ldd closure into /data/caches/m4/out-<name>/ is a
# SEPARATE step (scripts/m4/vm-pull.sh) so it never overlaps a measure run.
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"
NAME=${1:?usage: vm-build.sh <deb12|fedora>}
VEND=${M4_VENDOR_TGZ:-/data/caches/m4/vendor-m4.tar.gz}
[ -f "$VEND" ] || { echo "missing $VEND (run the vendor tar unit first)" >&2; exit 2; }
VNAME=$(basename "$VEND" .tar.gz)
if [ "${M4_SRC:-HEAD}" = worktree ]; then
  TMPIDX=$(mktemp)
  GIT_INDEX_FILE=$TMPIDX git -C "$REPO" read-tree HEAD
  GIT_INDEX_FILE=$TMPIDX git -C "$REPO" add -A
  SRC=$(GIT_INDEX_FILE=$TMPIDX git -C "$REPO" write-tree)
  rm -f "$TMPIDX"
else
  SRC=${M4_SRC:-HEAD}
fi
SRC_TREE=$(git -C "$REPO" rev-parse --verify "$SRC^{tree}")
git -C "$REPO" archive --format=tar -o /data/caches/m4/src.tar "$SRC"
OUT="/data/caches/m4/out-$NAME"; mkdir -p "$OUT"
LOG=/data/caches/m4/logs/build-$NAME.log
: > "$LOG"; echo "SRC_TREE=$SRC_TREE vendor=$VNAME" >> "$LOG"

systemd-run --unit="m4-build-$NAME" --collect bash -c "
set -e
ssh -i '$VM_KEYS/id_ed25519' -p $(vm_port "$NAME") \
  -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR m4@127.0.0.1 'mkdir -p incoming build'
scp -i '$VM_KEYS/id_ed25519' -P $(vm_port "$NAME") \
  -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR /data/caches/m4/src.tar '$VEND' m4@127.0.0.1:incoming/
\"$DIR/vm-ssh.sh\" $NAME 'VENDOR_NAME=$VNAME SRC_TREE=$SRC_TREE bash -s' < '$DIR/vm-build-vm.sh' >> '$LOG' 2>&1
echo BUILD-ORCHESTRATION-DONE rc=0 >> '$LOG'
" && echo "build unit m4-build-$NAME started (src tree $SRC_TREE, vendor $VNAME); log: $LOG"
