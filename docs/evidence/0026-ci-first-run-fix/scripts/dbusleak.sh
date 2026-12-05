#!/bin/bash
# Probe (run 2026-12-05 inside ci-repro-snap:b0, output = cleanroom/dbusleak.txt):
# Probe: what survives `kill $BUS_PID` when BUS_PID is a non-root `env ... dbus-run-session -- bash -c '...; sleep 600'`?
su - runner -c '
XDG=/tmp/leak.$$; mkdir -p -m 700 $XDG
env XDG_RUNTIME_DIR=$XDG dbus-run-session -- bash -c "printf %s \"\$DBUS_SESSION_BUS_ADDRESS\" > $XDG/dbus.addr; sleep 600" _ > /dev/null 2>&1 &
BP=$!
sleep 1
echo "BUS_PID=$BP"; ps -o pid,ppid,pgid,sid,stat,args --ppid $BP -p $BP 2>/dev/null | cut -c1-150
D=$(pgrep -P $BP -f "sleep 600" | head -1); echo "child matching sleep 600=$D"; ps -o pid,ppid,pgid,sid,stat,args --ppid $D -p $D 2>/dev/null | cut -c1-150
kill $BP; sleep 1
echo "--- after kill TERM ---"; ps -o pid,ppid,pgid,sid,stat,args -u runner | grep -E "dbus|sleep 600" | grep -v grep | cut -c1-150
# exact-name match (-x): -f "sleep 600" would also match this very su -c wrapper shell
pkill -9 -u runner -x sleep; pkill -9 -u runner -x dbus-daemon
rm -rf $XDG
'
