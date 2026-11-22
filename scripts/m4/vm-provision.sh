#!/usr/bin/env bash
# Provision the Debian 12 VM for M4 build+measure (guest script runs
# under a host systemd unit so slow apt/rustup survive tool calls).
# Usage: vm-provision.sh deb12|fedora
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
NAME=${1:?usage: vm-provision.sh <deb12|fedora>}
case "$NAME" in
  deb12) GUEST=vm-provision-deb12-vm.sh ;;
  *) echo "provision script for '$NAME' not defined yet" >&2; exit 2 ;;
esac
LOG=/data/caches/m4/logs/provision-$NAME.log
systemd-run --unit="m4-provision-$NAME" --collect \
  bash -c "\"$DIR/vm-ssh.sh\" $NAME 'bash -s' < \"$DIR/$GUEST\" > '$LOG' 2>&1; echo rc=\$? >> '$LOG'"
echo "provision unit m4-provision-$NAME started; log: $LOG"
