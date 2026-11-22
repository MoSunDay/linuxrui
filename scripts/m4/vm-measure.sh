#!/usr/bin/env bash
# Host orchestrator: ship measure scripts into the VM, run the full M4
# suite, pull back the evidence tar — ALL inside one systemd unit, so
# no step depends on a tool-call process surviving.
# Usage: vm-measure.sh deb12
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"
NAME=${1:?usage: vm-measure.sh <deb12>}
RUNNER=$VM_ROOT/run-measure-$NAME.sh
{
  echo '#!/usr/bin/env bash'
  echo 'set -euo pipefail'
  echo "KEY='$VM_KEYS/id_ed25519'; NAME='$NAME'; PORT=$(vm_port "$NAME"); REPO='$REPO'; DIR='$DIR'"
  cat <<'BODY'
SSH=(ssh -i "$KEY" -p "$PORT" -o StrictHostKeyChecking=no
     -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=15)
"${SSH[@]}" m4@127.0.0.1 'mkdir -p ~/m4-scripts-incoming ~/m4-scripts ~/m4-measure'
scp -i "$KEY" -P "$PORT" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR \
  "$REPO"/scripts/m1-measure.sh "$REPO"/scripts/m2-measure.sh "$REPO"/scripts/m3-measure.sh \
  "$REPO"/scripts/headless-session.sh \
  "$DIR"/m4-idle-600.sh "$DIR"/m4-cycles-100.sh "$DIR"/m4-settings-pages.sh \
  "$DIR"/idle-attribution.py \
  m4@127.0.0.1:m4-scripts-incoming/
"${SSH[@]}" m4@127.0.0.1 'cp ~/m4-scripts-incoming/* ~/m4-scripts/ && chmod +x ~/m4-scripts/*.sh && sed -i s/1280x800/1920x1080/ ~/m4-scripts/m1-measure.sh ~/m4-scripts/m2-measure.sh ~/m4-scripts/m3-measure.sh'
"${SSH[@]}" m4@127.0.0.1 'sudo bash -s' < "$DIR/vm-measure-vm.sh"
"${SSH[@]}" m4@127.0.0.1 'cat ~/m4-measure.tar.gz' > /data/caches/m4/measure-$NAME.tar.gz
echo MEASURE-ORCHESTRATION-DONE
BODY
} > "$RUNNER"
chmod +x "$RUNNER"
LOG="$VM_LOGS/measure-$NAME.log"
systemd-run --unit="m4-measure-$NAME" --collect bash "$RUNNER" > "$LOG" 2>&1
echo "measure unit started; log: $LOG"
