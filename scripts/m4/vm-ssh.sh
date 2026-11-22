#!/usr/bin/env bash
# ssh into one M4 VM (batch mode, no host-key prompts).
# Usage: vm-ssh.sh <deb12|fedora> [command...]
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"
NAME=${1:?usage: vm-ssh.sh <deb12|fedora> [command...]}; shift
vm_ssh_key
exec ssh -i "$VM_KEYS/id_ed25519" -p "$(vm_port "$NAME")" \
  -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR -o BatchMode=yes m4@127.0.0.1 "$@"
