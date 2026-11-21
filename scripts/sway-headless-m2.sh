#!/usr/bin/env bash
# M2 harness segments (task-per-segment; sway-headless-panel.sh keeps the
# M1/T2.2 bar regression, this script carries the M2 acceptance flows).
#
# Usage: sway-headless-m2.sh <segment> <panel-bin> <client-bin> <outdir> [extra-bin]
#   (menu: extra-bin = m2-sni-item; notify: extra-bin = m2-notify-client)
# Segments:
#   tasklist   T4.2: wlr-foreign-toplevel adapter — appearance/disappearance,
#             chip pixels, geometry reconfigure, output hot-plug.
#   sni        T4.3: StatusNotifierWatcher/Host — watcher own, tray chip
#             pixels, item reaping, second-panel host, watcher-death
#             takeover with mock re-registration.
#   menu       T4.4: DBusMenu subset — tray-chip press opens the popup
#             (pixels + MENU_OPENED), hover band paints, disabled rows
#             refuse clicks, activation reaches the mock's Event.
#   notify     T4.5: org.freedesktop.Notifications — popup pixels,
#             action invoke + desktop-entry activation, same/foreign
#             sender replace/close, truncation, flood + eviction,
#             expiry, name-conflict notify-only grace exit, crash
#             reactivation on a second bus.
# Requires: sway, swaymsg, grim, python3 with PIL, root (m0run) like the
# other headless scripts.
set -euo pipefail

SEGMENT=${1:?usage: sway-headless-m2.sh <segment> <panel-bin> <client-bin> <outdir>}
PANEL_BIN=${2:?panel binary}
CLIENT_BIN=${3:?m2-toplevel-client binary}
OUTDIR=${4:?output dir}
PANEL_BIN=$(readlink -f "$PANEL_BIN")
CLIENT_BIN=$(readlink -f "$CLIENT_BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")
PANEL_H=42

RUN=/tmp/m2-harness-$$
mkdir -p "$RUN/xdg"
chmod 700 "$RUN/xdg"
cp "$PANEL_BIN" "$RUN/panel"
cp "$CLIENT_BIN" "$RUN/client"
# Segment-local copies carry the harness pid in their comm names so
# pkill -x can target exactly this run's processes on a shared box.
PANEL_A="$RUN/pa$$"
PANEL_B="$RUN/pb$$"
SNI_ITEM_BIN="$RUN/itm$$"
USR=m0run
[ "$(id -u)" -eq 0 ] || USR=$(id -un)
cat > "$RUN/config" <<'CFG'
output HEADLESS-1 mode 1280x800
CFG

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"
DISPLAY_NAME="m2-sway-$$"

if [ "$(id -u)" -eq 0 ]; then
  id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
  chown -R m0run:m0run "$RUN" "$OUTDIR"
  as_user() {
    runuser -u m0run -- env \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-$DISPLAY_NAME}" \
      "$@"
  }
else
  as_user() {
    env XDG_RUNTIME_DIR="$XDG" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman SWAYSOCK="$SOCK" WAYLAND_DISPLAY="${WL_SOCK:-$DISPLAY_NAME}" "$@"
  }
fi

cleanup() {
  kill "${PANEL_PID:-0}" "${PANEL_B_PID:-0}" "${ITEM_PID:-0}" \
    "${ITEM2_PID:-0}" "${DBUS_PID:-0}" "${DBUS2_PID:-0}" "${CLI1_PID:-0}" \
    "${CLI2_PID:-0}" "${NCA_PID:-0}" "${NCB_PID:-0}" \
    "${CURSOR_PID:-0}" 2>/dev/null || true
  pkill -u "$USR" -x "pa$$" 2>/dev/null || true
  pkill -u "$USR" -x "pb$$" 2>/dev/null || true
  pkill -u "$USR" -x "itm$$" 2>/dev/null || true
  pkill -u "$USR" -x "nca$$" 2>/dev/null || true
  pkill -u "$USR" -x "ncb$$" 2>/dev/null || true
  as_user swaymsg -q exit 2>/dev/null || true
  sleep 1
  rm -rf "$RUN"
}
trap cleanup EXIT

as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
SWAY_PID=$!
for _ in $(seq 1 150); do [ -S "$SOCK" ] && break; sleep 0.1; done
[ -S "$SOCK" ] || { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; exit 1; }
WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
[ -n "$WL_SOCK" ] || { echo "no wayland socket" | tee -a "$OUTDIR/summary.txt"; exit 1; }

# Shared harness helpers (log waits, screenshots, pixel audits).
# shellcheck source=scripts/m2-harness-lib.sh
. "$(dirname "$(readlink -f "$0")")/m2-harness-lib.sh"

case "$SEGMENT" in
tasklist)
  as_user "$RUN/panel" >"$OUTDIR/panel.log" 2>&1 &
  PANEL_PID=$!
  wait_log "TASKLIST_OK" "$OUTDIR/panel.log" 20 || { echo "FAIL: no TASKLIST_OK" | tee "$OUTDIR/summary.txt"; exit 2; }
  shot initial-empty
  EMPTY_AUDIT=$(audit_chips "$OUTDIR/initial-empty.png" none)

  # A: one window appears with a deterministic app_id.
  as_user "$RUN/client" --title "M2 WIN ALPHA" --app-id org.m0.alpha --hold-secs 120 >"$OUTDIR/client-a.log" 2>&1 &
  CLI1_PID=$!
  wait_log "TASKLIST_CHANGED n=1" "$OUTDIR/panel.log" 40 || { echo "FAIL: window A never arrived" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5  # settle: output_enter/state/done + one 50ms tick redraw
  shot one-window
  ONE_AUDIT=$(audit_chips "$OUTDIR/one-window.png" chips_underline)

  # B: second window -> two chips.
  as_user "$RUN/client" --title "M2 WIN BETA" --app-id org.m0.beta --hold-secs 120 >"$OUTDIR/client-b.log" 2>&1 &
  CLI2_PID=$!
  wait_log "TASKLIST_CHANGED n=2" "$OUTDIR/panel.log" 40 || { echo "FAIL: window B never arrived" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot two-windows
  TWO_AUDIT=$(audit_chips "$OUTDIR/two-windows.png" chips_underline)

  # C: first window disappears -> model drops it (a *second* n=1 line;
  # the first one came from window A's arrival).
  # Compositor-side close (xdg toplevel.close): swaymsg kill targets the
  # focused container, which is window A (headless: no focus moves).
  as_user swaymsg -q kill
  wait_log_count "TASKLIST_CHANGED n=1" "$OUTDIR/panel.log" 2 40 || { echo "FAIL: window A never disappeared" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot removed
  REMOVED_AUDIT=$(audit_chips "$OUTDIR/removed.png" chips_underline)

  # D: geometry reconfigure mid-session (output mode change).
  as_user swaymsg -q "output HEADLESS-1 mode --custom 640x400"
  sleep 2
  shot resized
  RESIZED_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)

  # E: output hot-plug mid-session.
  as_user swaymsg -q create_output
  sleep 2
  shot hotplug
  HOTPLUG_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)
  HOTPLUG_OK=$(grep -c "TASKLIST_OK" "$OUTDIR/panel.log")

  {
    echo "PROTOCOL_BOUND=$HOTPLUG_OK"
    echo "AUDIT_EMPTY=$EMPTY_AUDIT"
    echo "AUDIT_ONE=$ONE_AUDIT"
    echo "AUDIT_TWO=$TWO_AUDIT"
    echo "AUDIT_REMOVED=$REMOVED_AUDIT"
    echo "RESIZED_ALIVE=$RESIZED_ALIVE"
    echo "HOTPLUG_ALIVE=$HOTPLUG_ALIVE"
    echo "PANEL_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)"
  } | tee "$OUTDIR/summary.txt"

  [ "${EMPTY_AUDIT%%:*}" = pass ] && [ "${ONE_AUDIT%%:*}" = pass ] \
    && [ "${TWO_AUDIT%%:*}" = pass ] && [ "${REMOVED_AUDIT%%:*}" = pass ] \
    || { echo "FAIL: chip pixel audit"; exit 2; }
  [ "$RESIZED_ALIVE" = yes ] && [ "$HOTPLUG_ALIVE" = yes ] && [ "$HOTPLUG_OK" -ge 1 ] \
    || { echo "FAIL: geometry/hot-plug survival"; exit 2; }
  echo "PASS"
  ;;
sni)
  SNI_ITEM_SRC=${5:-"$(dirname "$PANEL_BIN")/m2-sni-item"}
  [ -x "$SNI_ITEM_SRC" ] || { echo "m2-sni-item binary not found ($SNI_ITEM_SRC)" | tee "$OUTDIR/summary.txt"; exit 1; }
  cp "$SNI_ITEM_SRC" "$SNI_ITEM_BIN"
  cp "$PANEL_BIN" "$PANEL_A"
  cp "$PANEL_BIN" "$PANEL_B"
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$SNI_ITEM_BIN" "$PANEL_A" "$PANEL_B" || true

  # One session bus shared by both panels and the mock items: the
  # watcher/host handover scenarios need them on the same bus.
  rm -f "$RUN/dbus.addr"
  as_user dbus-run-session -- bash -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1/dbus.addr"; sleep 600' _ "$RUN" &
  DBUS_PID=$!
  for _ in $(seq 1 100); do [ -s "$RUN/dbus.addr" ] && break; sleep 0.1; done
  [ -s "$RUN/dbus.addr" ] || { echo "session bus never appeared" | tee "$OUTDIR/summary.txt"; exit 1; }
  DBUS_ADDR=$(cat "$RUN/dbus.addr")
  # busctl runs as the panel user against the shared address.
  bus_prop() { # bus_prop <property>
    as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" busctl --user get-property \
      org.kde.StatusNotifierWatcher /StatusNotifierWatcher \
      org.kde.StatusNotifierWatcher "$1" 2>/dev/null || true
  }

  # A: fresh watcher own -> SNI_WATCHER_OK + host property true.
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$PANEL_A" >"$OUTDIR/panel.log" 2>&1 &
  PANEL_PID=$!
  wait_log "SNI_WATCHER_OK" "$OUTDIR/panel.log" 40 || { echo "FAIL: watcher own" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  HOST_PROP=$(bus_prop IsStatusNotifierHostRegistered)

  # B: mock item registers -> chip pixels in ACCENT ink.
  rm -f "$OUTDIR/sni-calls.txt"
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$SNI_ITEM_BIN" --id MOCKT \
    --calls "$OUTDIR/sni-calls.txt" >"$OUTDIR/item.log" 2>&1 &
  ITEM_PID=$!
  wait_log "MOCK_SNI_READY" "$OUTDIR/item.log" 40 || { echo "FAIL: mock item never ready" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "SNI_ITEM_ADDED n=1" "$OUTDIR/panel.log" 40 || { echo "FAIL: item never registered" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "SNI_ITEM_DISPLAY id=MOCKT" "$OUTDIR/panel.log" 60 || { echo "FAIL: display props never read" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot tray-item
  TRAY_AUDIT=$(audit_tray "$OUTDIR/tray-item.png" accent)
  REG_ITEMS=$(bus_prop RegisteredStatusNotifierItems)

  # C: item death -> watcher reaps it, chip zone empties.
  pkill -u "$USR" -x "itm$$" || true
  wait_log "SNI_ITEM_REMOVED" "$OUTDIR/panel.log" 40 || { echo "FAIL: item death not reaped" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot tray-gone
  GONE_AUDIT=$(audit_tray "$OUTDIR/tray-gone.png" none)

  # D: second panel binds as Host; watcher death -> takeover + mock
  # re-registration (scenario 4 of the M2 acceptance).
  rm -f "$OUTDIR/sni-calls-b.txt"
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$SNI_ITEM_BIN" --id MOCK2 \
    --re-register --calls "$OUTDIR/sni-calls-b.txt" >"$OUTDIR/item-b.log" 2>&1 &
  ITEM2_PID=$!
  wait_log "SNI_ITEM_DISPLAY id=MOCK2" "$OUTDIR/panel.log" 60 || { echo "FAIL: second item not shown" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$PANEL_B" >"$OUTDIR/panel-b.log" 2>&1 &
  PANEL_B_PID=$!
  wait_log "SNI_WATCHER_TAKEN" "$OUTDIR/panel-b.log" 40 || { echo "FAIL: panel-b never deferred" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "SNI_HOST_REGISTERED" "$OUTDIR/panel.log" 40 || { echo "FAIL: host never registered" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  pkill -u "$USR" -x "pa$$" || true
  wait_log "SNI_WATCHER_LOST" "$OUTDIR/panel-b.log" 40 || { echo "FAIL: watcher loss not seen" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "SNI_WATCHER_TAKEOVER" "$OUTDIR/panel-b.log" 120 || { echo "FAIL: no takeover" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "MOCK_SNI_REREGISTERED" "$OUTDIR/item-b.log" 80 || { echo "FAIL: mock never re-registered" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log_count "ok=true" "$OUTDIR/sni-calls-b.txt" 2 80 || { echo "FAIL: fewer than 2 registrations" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1
  REG_ITEMS_B=$(bus_prop RegisteredStatusNotifierItems)
  HOST_PROP_B=$(bus_prop IsStatusNotifierHostRegistered)

  {
    echo "HOST_PROP_A=$HOST_PROP"
    echo "AUDIT_TRAY=$TRAY_AUDIT"
    echo "REG_ITEMS_A=$REG_ITEMS"
    echo "AUDIT_TRAY_GONE=$GONE_AUDIT"
    echo "TAKEN_B=$(grep -c SNI_WATCHER_TAKEN "$OUTDIR/panel-b.log")"
    echo "TAKEOVER_B=$(grep -c SNI_WATCHER_TAKEOVER "$OUTDIR/panel-b.log")"
    echo "REG_ITEMS_B=$REG_ITEMS_B"
    echo "HOST_PROP_B=$HOST_PROP_B"
    echo "REGISTERS=$(grep -c "ok=true" "$OUTDIR/sni-calls-b.txt")"
    echo "PANEL_B_ALIVE=$(kill -0 "$PANEL_B_PID" 2>/dev/null && echo yes || echo no)"
  } | tee "$OUTDIR/summary.txt"

  [ "$HOST_PROP" = "b true" ] || { echo "FAIL: host property A"; exit 2; }
  [ "${TRAY_AUDIT%%:*}" = pass ] && [ "${GONE_AUDIT%%:*}" = pass ]     || { echo "FAIL: tray pixel audit"; exit 2; }
  echo "$REG_ITEMS" | grep -q "org.m0.mock.sni" || { echo "FAIL: registered items A"; exit 2; }
  echo "$REG_ITEMS_B" | grep -q "org.m0.mock.sni" || { echo "FAIL: registered items B"; exit 2; }
  [ "$HOST_PROP_B" = "b true" ] || { echo "FAIL: host property B"; exit 2; }
  [ "$(grep -c "ok=true" "$OUTDIR/sni-calls-b.txt")" -ge 2 ] || { echo "FAIL: re-register calls"; exit 2; }
  kill -0 "$PANEL_B_PID" 2>/dev/null || { echo "FAIL: panel-b died"; exit 2; }
  echo "PASS"
  ;;
menu)
  SNI_ITEM_SRC=${5:-"$(dirname "$PANEL_BIN")/m2-sni-item"}
  [ -x "$SNI_ITEM_SRC" ] || { echo "m2-sni-item binary not found ($SNI_ITEM_SRC)" | tee "$OUTDIR/summary.txt"; exit 1; }
  cp "$SNI_ITEM_SRC" "$SNI_ITEM_BIN"
  cp "$PANEL_BIN" "$PANEL_A"
  CURSOR_SRC="$(dirname "$PANEL_BIN")/m2-cursor"
  [ -x "$CURSOR_SRC" ] || { echo "m2-cursor binary not found ($CURSOR_SRC)" | tee "$OUTDIR/summary.txt"; exit 1; }
  cp "$CURSOR_SRC" "$RUN/cur$$"
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$SNI_ITEM_BIN" "$PANEL_A" "$RUN/cur$$" || true

  rm -f "$RUN/dbus.addr"
  as_user dbus-run-session -- bash -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1/dbus.addr"; sleep 600' _ "$RUN" &
  DBUS_PID=$!
  for _ in $(seq 1 100); do [ -s "$RUN/dbus.addr" ] && break; sleep 0.1; done
  [ -s "$RUN/dbus.addr" ] || { echo "session bus never appeared" | tee "$OUTDIR/summary.txt"; exit 1; }
  DBUS_ADDR=$(cat "$RUN/dbus.addr")

  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$PANEL_A" >"$OUTDIR/panel.log" 2>&1 &
  PANEL_PID=$!
  wait_log "SNI_WATCHER_OK" "$OUTDIR/panel.log" 40 || { echo "FAIL: watcher own" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  rm -f "$OUTDIR/menu-calls.txt"
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$SNI_ITEM_BIN" --id MOCKT \
    --menu /MenuBar --calls "$OUTDIR/menu-calls.txt" >"$OUTDIR/item.log" 2>&1 &
  ITEM_PID=$!
  wait_log "MOCK_SNI_READY" "$OUTDIR/item.log" 40 || { echo "FAIL: mock item never ready" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "SNI_ITEM_ADDED" "$OUTDIR/panel.log" 40 || { echo "FAIL: item never appeared" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  # Headless sway seats have no pointer capability (wlroots refuses
  # capability-less wl_pointer binds), so all injection goes through a
  # zwlr_virtual_pointer_v1 client that stays alive for the whole
  # segment: while it lives the seat has a pointer, and the panel binds
  # wl_pointer through the ordinary capability event.
  CURSOR_IN="$RUN/cursor.in"
  mkfifo "$CURSOR_IN"
  as_user "$RUN/cur$$" hold --extent 1280 800 <"$CURSOR_IN" >"$OUTDIR/cursor.log" 2>&1 &
  CURSOR_PID=$!
  exec 9>"$CURSOR_IN"
  wait_log "CURSOR_READY" "$OUTDIR/cursor.log" 40 || { echo "FAIL: cursor session never ready" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  # Give the panel a moment to see the capability and bind wl_pointer.
  sleep 1.2
  cursor() { # cursor <move|click|press|release> [x y]
    if [ "$1" = move ]; then echo "move $2 $3" >&9; else echo "$1" >&9; fi
  }

  sleep 1.5
  shot menu-0-tray
  TRAY_AUDIT=$(audit_tray "$OUTDIR/menu-0-tray.png" accent)
  [ "${TRAY_AUDIT%%:*}" = pass ] || { echo "FAIL: tray chip missing" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  CHIP_X=$(chip_x_of "$OUTDIR/menu-0-tray.png")
  [ "$CHIP_X" -ge 0 ] || { echo "FAIL: chip x not found" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  # 1: press the chip -> GetLayout + popup below the bar.
  cursor move "$CHIP_X" 21
  sleep 0.4
  cursor press button1
  cursor release button1
  wait_log "MENU_OPENED n=3" "$OUTDIR/panel.log" 40 || { echo "FAIL: no MENU_OPENED" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot menu-1-open
  AUDIT_OPEN=$(audit_menu "$OUTDIR/menu-1-open.png" open "$CHIP_X")

  # 2: press the disabled row -> no activation, popup stays.
  cursor move $((CHIP_X + 8)) 122
  sleep 0.4
  cursor press button1
  cursor release button1
  sleep 1.2
  shot menu-2-disabled
  AUDIT_STILL=$(audit_menu "$OUTDIR/menu-2-disabled.png" open "$CHIP_X")
  EVENTS_SO_FAR=$(grep -c "MENU_EVENT" "$OUTDIR/menu-calls.txt" || true)

  # 3: hover the second row -> ACCENT band.
  cursor move $((CHIP_X + 8)) 92
  sleep 0.8
  shot menu-3-hover
  AUDIT_HOVER=$(audit_menu "$OUTDIR/menu-3-hover.png" hover "$CHIP_X")

  # 4: press it -> Event("clicked") reaches the mock, popup closes.
  cursor press button1
  cursor release button1
  wait_log "MENU_EVENT id=20 event=clicked" "$OUTDIR/menu-calls.txt" 40 || { echo "FAIL: no MENU_EVENT id=20" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "MENU_ACTIVATED id=20" "$OUTDIR/panel.log" 40 || { echo "FAIL: no MENU_ACTIVATED" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot menu-4-gone
  AUDIT_GONE=$(audit_menu "$OUTDIR/menu-4-gone.png" none "$CHIP_X")

  PANEL_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)
  {
    echo "CHIP_X=$CHIP_X"
    echo "AUDIT_TRAY=$TRAY_AUDIT"
    echo "AUDIT_OPEN=$AUDIT_OPEN"
    echo "AUDIT_DISABLED_STILL_OPEN=$AUDIT_STILL"
    echo "MENU_EVENTS_AFTER_DISABLED_PRESS=$EVENTS_SO_FAR"
    echo "AUDIT_HOVER=$AUDIT_HOVER"
    echo "AUDIT_GONE=$AUDIT_GONE"
    echo "MENU_ACTIVATED=$(grep -c "MENU_ACTIVATED id=20" "$OUTDIR/panel.log")"
    echo "PANEL_ALIVE=$PANEL_ALIVE"
  } | tee "$OUTDIR/summary.txt"

  [ "${AUDIT_OPEN%%:*}" = pass ] || { echo "FAIL: open popup pixels"; exit 2; }
  [ "${AUDIT_STILL%%:*}" = pass ] || { echo "FAIL: popup vanished on disabled press"; exit 2; }
  [ "$EVENTS_SO_FAR" -eq 0 ] || { echo "FAIL: disabled row activated"; exit 2; }
  [ "${AUDIT_HOVER%%:*}" = pass ] || { echo "FAIL: hover band pixels"; exit 2; }
  [ "${AUDIT_GONE%%:*}" = pass ] || { echo "FAIL: popup close pixels"; exit 2; }
  kill -0 "$PANEL_PID" 2>/dev/null || { echo "FAIL: panel died"; exit 2; }
  echo "PASS"
  ;;
notify)
  NCLI_SRC=${5:-"$(dirname "$PANEL_BIN")/m2-notify-client"}
  [ -x "$NCLI_SRC" ] || { echo "m2-notify-client binary not found ($NCLI_SRC)" | tee "$OUTDIR/summary.txt"; exit 1; }
  cp "$NCLI_SRC" "$RUN/nca$$"
  cp "$NCLI_SRC" "$RUN/ncb$$"
  cp "$PANEL_BIN" "$PANEL_A"
  cp "$PANEL_BIN" "$PANEL_B"
  CURSOR_SRC="$(dirname "$PANEL_BIN")/m2-cursor"
  [ -x "$CURSOR_SRC" ] || { echo "m2-cursor binary not found ($CURSOR_SRC)" | tee "$OUTDIR/summary.txt"; exit 1; }
  cp "$CURSOR_SRC" "$RUN/cur$$"
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$RUN/nca$$" "$RUN/ncb$$" "$PANEL_A" "$PANEL_B" "$RUN/cur$$" || true

  # Desktop-entry fixture: S1's default action activates it and the
  # Exec line drops a marker file (quote-aware Exec tokenizer).
  mkdir -p "$RUN/data/applications"
  MARKER="$OUTDIR/notify-app-marker"
  rm -f "$MARKER"
  cat > "$RUN/data/applications/org.m0.NotifyTarget" <<DESK
[Desktop Entry]
Type=Application
Name=Notify Target
Exec=/bin/sh -c "printf x > $MARKER"
DESK
  [ "$(id -u)" -eq 0 ] && chown -R "$USR":"$USR" "$RUN/data" || true

  # Session bus #1: panel A owns org.freedesktop.Notifications here.
  rm -f "$RUN/dbus.addr"
  as_user dbus-run-session -- bash -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1/dbus.addr"; sleep 600' _ "$RUN" &
  DBUS_PID=$!
  for _ in $(seq 1 100); do [ -s "$RUN/dbus.addr" ] && break; sleep 0.1; done
  [ -s "$RUN/dbus.addr" ] || { echo "session bus never appeared" | tee "$OUTDIR/summary.txt"; exit 1; }
  DBUS_ADDR=$(cat "$RUN/dbus.addr")

  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" XDG_DATA_HOME="$RUN/data" "$PANEL_A" >"$OUTDIR/panel.log" 2>&1 &
  PANEL_PID=$!
  wait_log "NOTIFYD_OK" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFYD_OK" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  # Virtual pointer, same contract as the menu segment.
  CURSOR_IN="$RUN/cursor.in"
  mkfifo "$CURSOR_IN"
  as_user "$RUN/cur$$" hold --extent 1280 800 <"$CURSOR_IN" >"$OUTDIR/cursor.log" 2>&1 &
  CURSOR_PID=$!
  exec 9>"$CURSOR_IN"
  wait_log "CURSOR_READY" "$OUTDIR/cursor.log" 40 || { echo "FAIL: cursor session never ready" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.2
  cursor() { # cursor <move|press|release> [x y]
    if [ "$1" = move ]; then echo "move $2 $3" >&9; else echo "$1" >&9; fi
  }
  cursor move 200 300

  notify_bus() { # notify_bus <summary> <body> <expire-ms>  (bus #1)
    as_user busctl --address="$DBUS_ADDR" call org.freedesktop.Notifications \
      /org/freedesktop/Notifications org.freedesktop.Notifications Notify \
      susssasa{sv}i m2-busctl 0 "" "$1" "$2" 0 0 "$3" 2>/dev/null || true
  }

  # Client A: one process = one stable sender across S1-S8.
  NSA="$RUN/ncli-a.txt"
  : > "$NSA"
  na() { printf '%s\n' "$*" >> "$NSA"; }
  na 'send|0|0|MAIL ARRIVES|ONE NEW MESSAGE|default:OPEN;reply:REPLY|org.m0.NotifyTarget'
  na 'echo|A_S1_SENT'
  na 'wait-signal|ActionInvoked id=1 key=default'
  na 'wait-signal|NotificationClosed id=1 reason=2'
  na 'echo|A_S2_SIGNALS'
  # Gaps keep the model empty while the harness shoots its "gone"
  # audits; without them the next notification races the screenshot.
  na 'sleep|4000'
  na 'send|0|0|BETA ONE|BETA BODY|-|-'
  na 'send|2|0|BETA TWO|BETA BODY TWO|-|-'
  na 'echo|A_S3_SHOT'
  na 'sleep|2500'
  na 'close|2'
  na 'wait-signal|NotificationClosed id=2 reason=3'
  na 'echo|A_S6_DONE'
  na 'sleep|3000'
  na 'send|0|0|GAMMA OWNED|GAMMA BODY|-|-'
  na 'echo|A_S4_SENT'
  na 'sleep|9000'
  na 'echo|A_S4_LATE'
  printf 'send|0|0|%s|%s|a1:L1;a2:L2;a3:L3;a4:L4;a5:L5|-\n' \
    "$(printf 'T%.0s' $(seq 1 200))" "$(printf 'Y%.0s' $(seq 1 700))" >> "$NSA"
  na 'echo|A_S7_SHOT'
  na 'sleep|2500'
  na 'close|5'
  na 'echo|A_S7_CLOSED'
  na 'sleep|4000'
  for i in 1 2 3 4 5 6; do na "send|0|0|FLOOD $i|FLOOD BODY $i|-|-"; done
  na 'echo|A_FLOOD_DONE'
  na 'wait-signal|reason=4'
  na 'echo|A_EVICTION_SEEN'
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$NSA" || true
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$RUN/nca$$" "$NSA" >"$OUTDIR/client-a.log" 2>&1 &
  NCA_PID=$!
  wait_log "CLIENT_READY" "$OUTDIR/client-a.log" 40 || { echo "FAIL: client A never ready" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  # S1: notification arrives, popup card appears below the bar's right.
  wait_log "A_S1_SENT" "$OUTDIR/client-a.log" 40 || { echo "FAIL: A never sent S1" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_ADDED id=1" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_ADDED id=1" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.5
  shot notify-1-present
  A1=$(audit_notify "$OUTDIR/notify-1-present.png" present)

  # S2: hover the default action row (band), press -> ActionInvoked +
  # Closed(2) + desktop-entry activation writes the marker file.
  cursor move 1100 118
  sleep 0.8
  shot notify-2-hover
  A2H=$(audit_notify "$OUTDIR/notify-2-hover.png" hover)
  cursor press button1
  cursor release button1
  wait_log "NOTIFY_INVOKED id=1 key=default" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_INVOKED" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_APP_ACTIVATED entry=org.m0.NotifyTarget" "$OUTDIR/panel.log" 40 || { echo "FAIL: no activation token" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "A_S2_SIGNALS" "$OUTDIR/client-a.log" 60 || { echo "FAIL: caller never saw invoke/close" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  MARKED=no
  for _ in $(seq 1 20); do [ -f "$MARKER" ] && { MARKED=yes; break; }; sleep 0.25; done
  cursor move 200 300
  sleep 1.2
  shot notify-3-after-invoke
  A2G=$(audit_notify "$OUTDIR/notify-3-after-invoke.png" none)

  # S3: same-sender replace keeps the id; S6: owner CloseNotification
  # closes with reason 3.
  wait_log "A_S3_SHOT" "$OUTDIR/client-a.log" 40 || { echo "FAIL: no A_S3_SHOT" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_REPLACED id=2" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_REPLACED id=2" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  cursor move 200 300
  sleep 1.0
  shot notify-4-replaced
  A3=$(audit_notify "$OUTDIR/notify-4-replaced.png" present)
  wait_log "A_S6_DONE" "$OUTDIR/client-a.log" 60 || { echo "FAIL: no A_S6_DONE" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_CLOSED id=2" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_CLOSED id=2" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.0
  shot notify-5-closed
  A6=$(audit_notify "$OUTDIR/notify-5-closed.png" none)

  # S4/S5: client B (foreign sender) cannot close A's notification,
  # its replace of A's id mints a fresh id; B exits and the row
  # persists (no close-on-vanish), then a pointer press dismisses it.
  wait_log "A_S4_SENT" "$OUTDIR/client-a.log" 40 || { echo "FAIL: no A_S4_SENT" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  NSB="$RUN/ncli-b.txt"
  printf '%s\n' 'close|3' 'send|3|0|GAMMA INTRUDER|INTRUDER BODY|-|-' 'sleep|300' > "$NSB"
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$NSB" || true
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$RUN/ncb$$" "$NSB" >"$OUTDIR/client-b.log" 2>&1 &
  NCB_PID=$!
  wait_log "CLIENT_CLOSE_OK id=3" "$OUTDIR/client-b.log" 40 || { echo "FAIL: B close call" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_CLOSE_REJECTED id=3 sender=" "$OUTDIR/panel.log" 40 || { echo "FAIL: no rejection token" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_FOREIGN_REPLACE id=4" "$OUTDIR/panel.log" 40 || { echo "FAIL: no foreign replace token" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  B_GONE=no
  for _ in $(seq 1 40); do kill -0 "$NCB_PID" 2>/dev/null || { B_GONE=yes; break; }; sleep 0.2; done
  cursor move 200 300
  sleep 1.0
  shot notify-6-foreign
  A4=$(audit_notify "$OUTDIR/notify-6-foreign.png" present)
  cursor move 1100 72
  sleep 0.5
  cursor press button1
  cursor release button1
  wait_log "NOTIFY_DISMISSED id=4" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_DISMISSED id=4" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  # The foreign replace kept A's gamma row; dismiss it too so the
  # model drains and S7/S8 start from empty.
  sleep 0.5
  cursor press button1
  cursor release button1
  wait_log "NOTIFY_DISMISSED id=3" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_DISMISSED id=3" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  cursor move 200 300
  sleep 1.0
  shot notify-7-dismissed
  A4G=$(audit_notify "$OUTDIR/notify-7-dismissed.png" none)

  # S7: oversized summary/body + 5 action pairs -> truncation tokens,
  # capped layout, then owner close.
  wait_log "A_S7_SHOT" "$OUTDIR/client-a.log" 60 || { echo "FAIL: no A_S7_SHOT" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_TRUNCATED id=5" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_TRUNCATED" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_ACTIONS_DROPPED id=5 kept=3" "$OUTDIR/panel.log" 40 || { echo "FAIL: no ACTIONS_DROPPED kept=3" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  cursor move 200 300
  sleep 1.0
  shot notify-8-truncated
  A7P=$(audit_notify "$OUTDIR/notify-8-truncated.png" present)
  wait_log "A_S7_CLOSED" "$OUTDIR/client-a.log" 60 || { echo "FAIL: no A_S7_CLOSED" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_CLOSED id=5" "$OUTDIR/panel.log" 40 || { echo "FAIL: no NOTIFY_CLOSED id=5" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.0
  shot notify-9-trunc-closed
  A7G=$(audit_notify "$OUTDIR/notify-9-trunc-closed.png" none)

  # S8: six rapid sends from one sender -> per-sender cap drops two;
  # ten unique busctl senders overflow the global cap -> evictions with
  # reason 4 reaching the owner; the rows then age out.
  wait_log "A_FLOOD_DONE" "$OUTDIR/client-a.log" 40 || { echo "FAIL: no A_FLOOD_DONE" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log_count "NOTIFY_RATE_DROP" "$OUTDIR/panel.log" 2 20 || { echo "FAIL: rate drops < 2" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.0
  shot notify-10-flood
  A8P=$(audit_notify "$OUTDIR/notify-10-flood.png" present)
  : > "$OUTDIR/busctl-evict.txt"
  for i in $(seq 1 10); do
    notify_bus "EVICT $i" "EVICT BODY $i" 2000 >> "$OUTDIR/busctl-evict.txt"
  done
  wait_log_count "NOTIFY_EVICTED" "$OUTDIR/panel.log" 5 60 || { echo "FAIL: evictions < 5" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 0.5  # let the last eviction token flush before counting
  EVICTED=$(grep -c "NOTIFY_EVICTED" "$OUTDIR/panel.log" || true)
  wait_log_count "NOTIFY_EXPIRED" "$OUTDIR/panel.log" 5 80 || { echo "FAIL: busctl rows never expired" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "A_EVICTION_SEEN" "$OUTDIR/client-a.log" 60 || { echo "FAIL: owner never saw reason=4" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  cursor move 200 300
  sleep 1.2
  shot notify-11-empty
  A8G=$(audit_notify "$OUTDIR/notify-11-empty.png" none)

  # S9: expire -1 -> 5s default timeout, popup appears then leaves.
  # (busctl would eat a leading "-1" as a flag, so this caller is the
  # scripted client: its expire field takes -1 natively.)
  EXPIRED_SO_FAR=$(grep -c "NOTIFY_EXPIRED" "$OUTDIR/panel.log" || true)
  ADDED_SO_FAR=$(grep -c "NOTIFY_ADDED id=" "$OUTDIR/panel.log" || true)
  printf '%s\n' 'send|0|-1|EPHEMERAL|GONE IN 5|-|-' > "$RUN/ncli-c.txt"
  [ "$(id -u)" -eq 0 ] && chown "$USR":"$USR" "$RUN/ncli-c.txt" || true
  as_user env DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$RUN/ncb$$" "$RUN/ncli-c.txt" >"$OUTDIR/client-c.log" 2>&1 &
  NCB_PID=$!
  wait_log "CLIENT_SENT" "$OUTDIR/client-c.log" 40 || { echo "FAIL: ephemeral send" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log_count "NOTIFY_ADDED id=" "$OUTDIR/panel.log" "$((ADDED_SO_FAR + 1))" 40 || { echo "FAIL: ephemeral never added" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.0
  shot notify-12-ephemeral
  A9P=$(audit_notify "$OUTDIR/notify-12-ephemeral.png" present)
  wait_log_count "NOTIFY_EXPIRED" "$OUTDIR/panel.log" "$((EXPIRED_SO_FAR + 1))" 60 || { echo "FAIL: ephemeral never expired" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  cursor move 200 300
  sleep 1.0
  shot notify-13-ephemeral-gone
  A9G=$(audit_notify "$OUTDIR/notify-13-ephemeral-gone.png" none)

  # S10: a second panel in --notify-only mode on bus #1 must not grab
  # the taken name; it logs the owner, runs the grace clock and exits
  # while panel A keeps serving.
  as_user env -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" "$PANEL_B" --notify-only >"$OUTDIR/panel-b.log" 2>&1 &
  PANEL_B_PID=$!
  wait_log "PANEL_MODE mode=notify-only" "$OUTDIR/panel-b.log" 20 || { echo "FAIL: no PANEL_MODE in B" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFYD_NAME_TAKEN owner=" "$OUTDIR/panel-b.log" 40 || { echo "FAIL: no NAME_TAKEN in B" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "LIFECYCLE grace-started" "$OUTDIR/panel-b.log" 20 || { echo "FAIL: B never started grace" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "LIFECYCLE exit=grace-elapsed" "$OUTDIR/panel-b.log" 80 || { echo "FAIL: B never grace-exited" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  B_EXITED=no
  for _ in $(seq 1 40); do kill -0 "$PANEL_B_PID" 2>/dev/null || { B_EXITED=yes; break; }; sleep 0.25; done
  notify_bus "STILL ALIVE" "PANEL A INTACT" 4000 > /dev/null
  wait_log_count "NOTIFY_ADDED id=" "$OUTDIR/panel.log" 20 40 || { echo "FAIL: panel A stopped serving" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  sleep 1.2
  shot notify-14-panel-a-alive
  A10=$(audit_notify "$OUTDIR/notify-14-panel-a-alive.png" present)

  # S11: second session bus — notify-only owns the name, a request
  # inside the grace window revokes the exit, then it ages out; a
  # kill -9 releases the name and a relaunch serves again.
  rm -f "$RUN/dbus2.addr"
  as_user dbus-run-session -- bash -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1/dbus2.addr"; sleep 600' _ "$RUN" &
  DBUS2_PID=$!
  for _ in $(seq 1 100); do [ -s "$RUN/dbus2.addr" ] && break; sleep 0.1; done
  [ -s "$RUN/dbus2.addr" ] || { echo "second bus never appeared" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  DBUS2=$(cat "$RUN/dbus2.addr")
  notify_bus2() { # notify_bus2 <summary> <body> <expire-ms>  (bus #2)
    as_user busctl --address="$DBUS2" call org.freedesktop.Notifications \
      /org/freedesktop/Notifications org.freedesktop.Notifications Notify \
      susssasa{sv}i m2-busctl 0 "" "$1" "$2" 0 0 "$3" 2>/dev/null || true
  }
  as_user env -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS="$DBUS2" "$PANEL_B" --notify-only >"$OUTDIR/notify-only.log" 2>&1 &
  PANEL_B_PID=$!
  wait_log "NOTIFYD_OK" "$OUTDIR/notify-only.log" 40 || { echo "FAIL: notify-only never owned bus2" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "LIFECYCLE grace-started" "$OUTDIR/notify-only.log" 20 || { echo "FAIL: no initial grace" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  notify_bus2 "KEEPALIVE" "SHORT" 800 > /dev/null
  wait_log "LIFECYCLE exit-revoked" "$OUTDIR/notify-only.log" 40 || { echo "FAIL: no exit-revoked" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "NOTIFY_ADDED" "$OUTDIR/notify-only.log" 40 || { echo "FAIL: keepalive never added" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log_count "LIFECYCLE grace-started" "$OUTDIR/notify-only.log" 2 80 || { echo "FAIL: second grace never started" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  wait_log "LIFECYCLE exit=grace-elapsed" "$OUTDIR/notify-only.log" 80 || { echo "FAIL: notify-only never exited" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  NO_EXITED=no
  for _ in $(seq 1 40); do kill -0 "$PANEL_B_PID" 2>/dev/null || { NO_EXITED=yes; break; }; sleep 0.25; done

  as_user env -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS="$DBUS2" "$PANEL_B" --notify-only >"$OUTDIR/notify-only-2.log" 2>&1 &
  PANEL_B_PID=$!
  wait_log "NOTIFYD_OK" "$OUTDIR/notify-only-2.log" 40 || { echo "FAIL: relaunch never owned bus2" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  notify_bus2 "AFTER CRASH" "BACK AGAIN" 600 > /dev/null
  wait_log "NOTIFY_ADDED" "$OUTDIR/notify-only-2.log" 40 || { echo "FAIL: post-crash notify failed" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  # kill -9 on the wrapper pid would orphan the real panel (runuser's
  # child survives and keeps the name); target the comm name instead,
  # the same way cleanup does.
  pkill -u "$USR" -9 -x "pb$$" 2>/dev/null || true
  sleep 0.6
  as_user env -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS="$DBUS2" "$PANEL_B" --notify-only >"$OUTDIR/notify-only-3.log" 2>&1 &
  PANEL_B_PID=$!
  wait_log "NOTIFYD_OK" "$OUTDIR/notify-only-3.log" 40 || { echo "FAIL: no reactivation" | tee -a "$OUTDIR/summary.txt"; exit 2; }
  notify_bus2 "SECOND LIFE" "SERVING" 600 > /dev/null
  wait_log "NOTIFY_ADDED" "$OUTDIR/notify-only-3.log" 40 || { echo "FAIL: reactivated daemon not serving" | tee -a "$OUTDIR/summary.txt"; exit 2; }

  A_ALIVE=$(kill -0 "$PANEL_PID" 2>/dev/null && echo yes || echo no)
  {
    echo "AUDIT_S1_PRESENT=$A1"
    echo "AUDIT_S2_HOVER=$A2H"
    echo "S2_MARKER_FILE=$MARKED"
    echo "AUDIT_S2_GONE=$A2G"
    echo "AUDIT_S3_REPLACED=$A3"
    echo "AUDIT_S6_CLOSED=$A6"
    echo "S4_CLIENT_B_EXITED=$B_GONE"
    echo "AUDIT_S4_FOREIGN=$A4"
    echo "AUDIT_S4_DISMISSED=$A4G"
    echo "AUDIT_S7_TRUNCATED=$A7P"
    echo "AUDIT_S7_CLOSED=$A7G"
    echo "S8_RATE_DROPS=$(grep -c "NOTIFY_RATE_DROP" "$OUTDIR/panel.log" || true)"
    echo "AUDIT_S8_FLOOD=$A8P"
    echo "S8_EVICTIONS=$EVICTED"
    echo "AUDIT_S8_EMPTY=$A8G"
    echo "AUDIT_S9_EPHEMERAL=$A9P"
    echo "AUDIT_S9_GONE=$A9G"
    echo "S10_NAME_TAKEN=$(grep -c "NOTIFYD_NAME_TAKEN" "$OUTDIR/panel-b.log" || true)"
    echo "S10_PANEL_B_EXITED=$B_EXITED"
    echo "AUDIT_S10_PANEL_A=$A10"
    echo "S11_NOTIFY_ONLY_EXITED=$NO_EXITED"
    echo "S11_CRASH_REACTIVATION=$(grep -c "NOTIFY_ADDED" "$OUTDIR/notify-only-3.log" || true)"
    echo "PANEL_ALIVE=$A_ALIVE"
  } | tee "$OUTDIR/summary.txt"

  [ "${A1%%:*}" = pass ] || { echo "FAIL: S1 popup pixels"; exit 2; }
  [ "${A2H%%:*}" = pass ] || { echo "FAIL: S2 hover band pixels"; exit 2; }
  [ "$MARKED" = yes ] || { echo "FAIL: activation marker file"; exit 2; }
  [ "${A2G%%:*}" = pass ] || { echo "FAIL: S2 popup not gone"; exit 2; }
  [ "${A3%%:*}" = pass ] || { echo "FAIL: S3 replaced popup pixels"; exit 2; }
  [ "${A6%%:*}" = pass ] || { echo "FAIL: S6 popup not closed"; exit 2; }
  [ "$B_GONE" = yes ] || { echo "FAIL: client B never exited"; exit 2; }
  [ "${A4%%:*}" = pass ] || { echo "FAIL: S4 foreign popup pixels"; exit 2; }
  [ "${A4G%%:*}" = pass ] || { echo "FAIL: S4 popup not dismissed"; exit 2; }
  [ "${A7P%%:*}" = pass ] || { echo "FAIL: S7 truncated popup pixels"; exit 2; }
  [ "${A7G%%:*}" = pass ] || { echo "FAIL: S7 popup not closed"; exit 2; }
  [ "$(grep -c "NOTIFY_RATE_DROP" "$OUTDIR/panel.log" || true)" -eq 2 ] || { echo "FAIL: rate drop count"; exit 2; }
  [ "${A8P%%:*}" = pass ] || { echo "FAIL: S8 flood popup pixels"; exit 2; }
  [ "$EVICTED" -ge 5 ] || { echo "FAIL: eviction count"; exit 2; }
  [ "${A8G%%:*}" = pass ] || { echo "FAIL: S8 popup not empty"; exit 2; }
  [ "${A9P%%:*}" = pass ] || { echo "FAIL: S9 ephemeral popup pixels"; exit 2; }
  [ "${A9G%%:*}" = pass ] || { echo "FAIL: S9 popup not expired"; exit 2; }
  [ "${A10%%:*}" = pass ] || { echo "FAIL: panel A stopped painting"; exit 2; }
  [ "$B_EXITED" = yes ] || { echo "FAIL: panel B never exited"; exit 2; }
  [ "$NO_EXITED" = yes ] || { echo "FAIL: notify-only never exited"; exit 2; }
  [ "$(grep -c "NOTIFY_ADDED" "$OUTDIR/notify-only-3.log" || true)" -ge 1 ] || { echo "FAIL: no reactivated serving"; exit 2; }
  kill -0 "$PANEL_PID" 2>/dev/null || { echo "FAIL: panel died"; exit 2; }
  echo "PASS"
  ;;
*)
  echo "unknown segment: $SEGMENT" >&2; exit 64 ;;
esac
