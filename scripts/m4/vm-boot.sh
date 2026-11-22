#!/usr/bin/env bash
# Boot one M4 fixed VM under a transient systemd unit (survives tool
# calls; supervisor reaps plain background children — see M4 plan).
# Usage: vm-boot.sh <deb12|fedora> <base-image.qcow2>
# Disk layout: a qcow2 overlay on the pristine base, grown to 30G
# (cloud-init growpart expands the rootfs on first boot).
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-lib.sh
. "$DIR/vm-lib.sh"

NAME=${1:?usage: vm-boot.sh <deb12|fedora> <base-image.qcow2>}
BASE=${2:?usage: vm-boot.sh <deb12|fedora> <base-image.qcow2>}
BASE=$(readlink -f "$BASE")
PORT=$(vm_port "$NAME")
DISK="$VM_ROOT/disk-$NAME.qcow2"
SEED="$VM_ROOT/seed-$NAME.iso"
[ -f "$SEED" ] || "$DIR/vm-seed.sh" "$NAME"

if [ ! -f "$DISK" ]; then
  qemu-img create -f qcow2 -F qcow2 -b "$BASE" "$DISK" "${VM_DISK_GIB}G"
fi

systemd-run --unit="m4-vm-$NAME" --collect \
  qemu-system-x86_64 \
    -enable-kvm -machine q35 -cpu host \
    -smp "$VM_SMP" -m "$VM_MEM_MB" \
    -drive "file=$DISK,if=virtio,format=qcow2,discard=unmap" \
    -drive "file=$SEED,if=virtio,format=raw,readonly=on" \
    -netdev "user,id=n0,hostfwd=tcp:127.0.0.1:$PORT-:22" \
    -device virtio-net-pci,netdev=n0 \
    -display none -vga none -monitor none \
    -serial "file:$VM_LOGS/console-$NAME.log" \
    -name "m4-vm-$NAME"
echo "unit m4-vm-$NAME started (ssh port $PORT)"
