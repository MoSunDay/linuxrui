#!/usr/bin/env bash
# Stop one M4 VM unit (and its qemu child).
# Usage: vm-stop.sh <deb12|fedora>
set -euo pipefail
NAME=${1:?usage: vm-stop.sh <deb12|fedora>}
systemctl stop "m4-vm-$NAME.service" 2>/dev/null || echo "unit not running"
echo "m4-vm-$NAME stopped"
