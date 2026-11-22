#!/usr/bin/env bash
# Build a NoCloud cloud-init seed ISO for one M4 VM.
# Usage: vm-seed.sh <deb12|fedora>
# Produces: $VM_ROOT/seed-<name>.iso  (label cidata: user-data + meta-data)
# The m4 user gets passwordless sudo + our locally generated ssh key.
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"

NAME=${1:?usage: vm-seed.sh <deb12|fedora>}
case "$NAME" in
  deb12)   ADM_GROUPS="sudo" ;;
  fedora)  ADM_GROUPS="wheel" ;;
  *) echo "unknown vm '$NAME'" >&2; exit 2 ;;
esac

vm_ssh_key
PUB=$(cat "$VM_KEYS/id_ed25519.pub")
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT

cat > "$STAGE/user-data" <<UD
#cloud-config
hostname: m4-$NAME
ssh_pwauth: false
disable_root: true
users:
  - name: m4
    groups: [$ADM_GROUPS]
    sudo: ALL=(ALL) NOPASSWD:ALL
    shell: /bin/bash
    lock_passwd: true
    ssh_authorized_keys:
      - $PUB
# first-boot housekeeping: grow rootfs to the resized disk (handled by
# cc_growpart default), then dump the §9.1 environment record.
write_files:
  - path: /usr/local/bin/m4-env-record
    permissions: '0755'
    content: |
      #!/bin/sh
      mkdir -p /var/log/m4
      { date -Is; cat /etc/os-release; uname -a
        echo "cpu: $(nproc)x $(grep -m1 'model name' /proc/cpuinfo)"
        grep MemTotal /proc/meminfo
        systemctl is-system-running || true
        lsb_release -ds 2>/dev/null || true
      } > /var/log/m4/env.txt 2>&1
runcmd:
  - [m4-env-record]
UD
printf 'instance-id: m4-%s-001\nlocal-hostname: m4-%s\n' "$NAME" "$NAME" \
  > "$STAGE/meta-data"

genisoimage -quiet -output "$VM_ROOT/seed-$NAME.iso" -volid cidata \
  -joliet -rock "$STAGE/user-data" "$STAGE/meta-data"
echo "seed ready: $VM_ROOT/seed-$NAME.iso"
