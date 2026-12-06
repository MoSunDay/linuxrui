#!/usr/bin/env bash
# deb12 VM install acceptance for the m0-shell candidate deb (semi-manual
# procedure of evidence 0025 packaging/vm-install-acceptance.log, driven as
# one script through `vm-ssh.sh deb12 "bash -s <expected panel sha256>"`).
# Every step prints its own verdict; the final marker is VM-ACCEPTANCE-DONE.
set -u
DEB=/home/m4/incoming/m0-shell-candidate.deb
EXPECT=${1:?expected /usr/bin/m0-panel sha256}
fail=0
step() { echo "== $*"; }
step precheck
if dpkg -s m0-shell >/dev/null 2>&1; then echo "PRE: m0-shell already installed - abort"; exit 3; fi
[ -s "$DEB" ] || { echo "PRE: missing $DEB"; exit 3; }
sudo dpkg --audit >/dev/null 2>&1; echo "PRE-DPKG-AUDIT-RC=$?"
step "sha256 of candidate deb (VM copy)"
sha256sum "$DEB"
step dpkg -i
sudo dpkg -i "$DEB" 2>&1 | sed -n '1,8p'
step "dpkg -s"
dpkg -s m0-shell | grep -E '^(Status|Version):'
dpkg -s m0-shell 2>/dev/null | grep -q '^Status: install ok installed' && echo "STATUS-OK" || { echo "STATUS-NOT-OK"; fail=1; }
step files
dpkg -L m0-shell | grep -c .
dpkg -L m0-shell | grep -x /usr/bin/m0-panel >/dev/null && echo "m0-panel listed" || { echo "m0-panel NOT listed"; fail=1; }
ls -l /usr/bin/m0-panel
step "reinstall over installed (upgrade path)"
sudo dpkg -i "$DEB" 2>&1 | sed -n '1,8p'
step "sha256 of installed vs expected"
got=$(sha256sum /usr/bin/m0-panel | cut -d' ' -f1)
echo "$got  /usr/bin/m0-panel"
echo "$EXPECT  expected"
if [ "$got" = "$EXPECT" ]; then echo "PANEL-SHA-MATCH"; else echo "PANEL-SHA-MISMATCH"; fail=1; fi
step "dpkg -r"
sudo dpkg -r m0-shell 2>&1 | sed -n '1,4p'
step "after remove"
dpkg -s m0-shell 2>&1 | grep -E '^Status:'
if [ -e /usr/bin/m0-panel ]; then echo "/usr/bin/m0-panel still present"; fail=1; else echo "/usr/bin/m0-panel gone"; fi
step "dpkg -P"
sudo dpkg -P m0-shell 2>&1 | sed -n '1,4p'
dpkg-query -W m0-shell 2>&1 | sed -n '1p'
step "dpkg --audit"
sudo dpkg --audit >/dev/null 2>&1; rc=$?
echo "DPKG-AUDIT-EXIT=$rc"; [ "$rc" -eq 0 ] || fail=1
svc=0
for f in /usr/share/dbus-1/services/org.freedesktop.Notifications.service; do [ -e "$f" ] && svc=$((svc+1)); done
echo "Notifications service files left: $svc"
left=$(ls /usr/bin/m0-* 2>/dev/null | wc -l)
echo "/usr/bin/m0-* : $left left"
[ "$svc" -eq 0 ] && [ "$left" -eq 0 ] || fail=1
if [ "$fail" -eq 0 ]; then echo "VM-ACCEPTANCE-DONE"; else echo "VM-ACCEPTANCE-FAILED"; exit 1; fi
