#!/usr/bin/env bash
# Shared configuration for the M4 fixed-VM harness (plan §9.1/§10.2).
#
# All VM state (images, seeds, keys, logs) lives OUTSIDE the repo under
# /data/caches/m4 so no large or credential-bearing artifact can be
# committed accidentally. Keys are generated locally and never leave
# this directory; scripts/m4/* references paths only.
set -euo pipefail

export VM_ROOT=${VM_ROOT:-/data/caches/m4}
export VM_KEYS="$VM_ROOT/keys"
export VM_LOGS="$VM_ROOT/logs"

# §9.1 fixed environment: x86_64, 4 vCPU, 8 GiB.
VM_SMP=${VM_SMP:-4}
VM_MEM_MB=${VM_MEM_MB:-8192}
VM_DISK_GIB=${VM_DISK_GIB:-30}

vm_ssh_key() {  # ensure a dedicated keypair exists (idempotent)
  mkdir -p "$VM_KEYS" "$VM_LOGS"
  chmod 700 "$VM_KEYS"
  [ -f "$VM_KEYS/id_ed25519" ] || ssh-keygen -q -t ed25519 -N '' \
    -C m4-vm -f "$VM_KEYS/id_ed25519" >/dev/null
}

vm_port() {  # name -> forwarded ssh port on 127.0.0.1
  case "$1" in
    deb12) echo 2222 ;;
    fedora) echo 2223 ;;
    *) echo "unknown vm name '$1' (deb12|fedora)" >&2; return 2 ;;
  esac
}

vm_wait_ssh() {  # name [timeout_s] — poll until the guest answers ssh
  local name=$1 timeout=${2:-600} port deadline
  port=$(vm_port "$name")
  deadline=$((SECONDS + timeout))
  while [ $SECONDS -lt $deadline ]; do
    if ssh -i "$VM_KEYS/id_ed25519" -p "$port" \
        -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=5 -o LogLevel=ERROR \
        m4@127.0.0.1 true 2>/dev/null; then
      return 0
    fi
    sleep 5
  done
  echo "vm_wait_ssh: '$name' did not answer within ${timeout}s" >&2
  return 1
}
