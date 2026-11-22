#!/usr/bin/env bash
# M3-deferred settings page PSS detail on the fixed VM: home idle,
# row navigation, diagnostics page open, diagnostics closed again.
# A FRESH settings instance per state (Escape quits the app, so
# in-place navigation across quit boundaries is not a thing); each
# snapshot is a settled smaps_rollup of the live process.
# Usage (in VM, as root): m4-settings-pages.sh <m0-settings> <outdir>
set -euo pipefail
[ "$(id -u)" -eq 0 ] || { echo "must run as root"; exit 1; }
SETTINGS=$(readlink -f "${1:?settings}")
OUTDIR=$(readlink -f "${2:?outdir}"); mkdir -p "$OUTDIR"
DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=headless-session.sh
. "$DIR/../headless-session.sh"

hs_init "$OUTDIR" 1920x1080 m4-set-$$ m4-set-$$
XDG="$HS_XDG"; SOCK="$HS_SOCK"
DBUS_ADDR_FILE="$HS_RUN/bus.addr"
# Bus as the session user (m2 pattern): a root-owned dbus socket is
# unreachable for m0run and the panel then silently degrades to
# no-session-bus — the WRONG scene for §9.2 (SNI/notifyd must be up).
rm -f "$DBUS_ADDR_FILE"
hs_as_user dbus-run-session -- bash -c \
  'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1"; sleep 900' _ "$DBUS_ADDR_FILE" \
  >/dev/null 2>&1 &
for _ in $(seq 1 100); do [ -s "$DBUS_ADDR_FILE" ] && break; sleep 0.1; done
[ -s "$DBUS_ADDR_FILE" ] || { echo "session bus never appeared" > "$OUTDIR/bus-fail.txt"; exit 1; }
export HS_EXTRA_ENV=("DBUS_SESSION_BUS_ADDRESS=$(cat "$DBUS_ADDR_FILE")")
cleanup() { pkill -u m0run -x dbus-run-session 2>/dev/null || true; pkill -u m0run -x dbus-daemon 2>/dev/null || true; hs_stop; pkill -u m0run -x m0-settings 2>/dev/null || true; }
trap cleanup EXIT
hs_start "$OUTDIR/sway.log" >/dev/null
export WL_SOCK=${HS_WL_SOCK:?}
hs_register_comms m0-settings

pss() { awk '/^Pss:/{s+=$2}END{print s}' /proc/$1/smaps_rollup; }
rss() { awk '/^Rss:/{s+=$2}END{print s}' /proc/$1/smaps_rollup; }

live() {  # live <label> <keys> <settle_s>: spawn, wait READY, settle, snap
  local label=$1 keys=$2 settle=$3 log="$OUTDIR/settings-$1.log"
  hs_as_user "$SETTINGS" --inject-keys "$keys" --inject-delay-ms 500 \
    > "$log" 2>&1 &
  for _ in $(seq 1 150); do grep -q SETTINGS_READY "$log" && break; sleep 0.1; done
  if ! grep -q SETTINGS_READY "$log"; then
    echo "$label SETTINGS_READY_missing" >> "$OUTDIR/anomalies.txt"
    return 0
  fi
  sleep "$settle"
  local sp; sp=$({ pgrep -u m0run -x m0-settings || true; } | head -1)
  if [ -z "$sp" ]; then
    echo "$label process_gone_before_snapshot" >> "$OUTDIR/anomalies.txt"
    return 0
  fi
  echo "$label pss_kib=$(pss "$sp") rss_kib=$(rss "$sp") threads=$(ls /proc/$sp/task | wc -l)" | tee -a "$OUTDIR/pages.txt"
  cp "/proc/$sp/smaps_rollup" "$OUTDIR/smaps-$label.txt"
  pkill -u m0run -x m0-settings 2>/dev/null || true
  sleep 0.5
}

live home-idle "5" 2            # no keys: map + settle
live nav-rows "0.5,Down,Down,Down,Tab,Down" 2
live diag-open "0.5,d" 2
live diag-open-back "0.5,d,0.5,d" 2
{ echo "-- per-state PSS (KiB, settled)"; cat "$OUTDIR/pages.txt" 2>/dev/null
  [ -f "$OUTDIR/anomalies.txt" ] && { echo "-- anomalies"; cat "$OUTDIR/anomalies.txt"; }; } > "$OUTDIR/verdict.txt"
cat "$OUTDIR/verdict.txt"
echo "M4-SETTINGS-PAGES DONE"
