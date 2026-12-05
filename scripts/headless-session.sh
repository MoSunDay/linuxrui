#!/usr/bin/env bash
# headless-session.sh — the single sway headless session bootstrap shared
# by the sway-headless-*.sh harness scripts (T6.3: five ~50-line copies
# deduplicated into one source-only library). Sourcing it has no effect;
# call the hs_* functions in order:
#
#   . "$(dirname "$(readlink -f "$0")")/headless-session.sh"
#   hs_init "$OUTDIR"                 # temp dir + config + m0run user
#   as_user() { hs_as_user "$@"; }    # thin alias for the harness body
#   trap hs_stop EXIT                 # idempotent teardown
#   hs_start "$OUTDIR/sway.log"       # sway up; then WL_SOCK=$HS_WL_SOCK
#   hs_register_pids "$APP_PID"       # hs_stop kills these + their children
#   hs_register_comms "pa$$"          # hs_stop pkill -u <user> -x these
#   hs_shot out.png                   # grim -o HEADLESS-1
#
# API:
#   hs_init <outdir> [mode] [run-name] [display-name]
#       Build the /tmp run dir (xdg/ mode 700), write the sway config
#       ("output HEADLESS-1 mode <mode>", default 1280x800, settings
#       window floating — the m3/t54 audit region convention), create the
#       unprivileged m0run user when running as root (sway refuses root)
#       and chown the run dir + outdir to it. Sets the HS_* globals and
#       the pre-T6.3 compatibility aliases RUN/XDG/SOCK/USR/DISPLAY_NAME.
#   hs_as_user <cmd> [args...]
#       Exactly the old as_user wrapper: root -> "runuser -u m0run -- env
#       <session vars> ...", otherwise "env <session vars> ...". Session
#       vars: XDG_RUNTIME_DIR/WLR_BACKENDS=headless/WLR_LIBINPUT_NO_
#       DEVICES=1/WLR_RENDERER=pixman/SWAYSOCK/WAYLAND_DISPLAY. Optional
#       HS_EXTRA_ENV=(K=V ...) adds assignments (m3: XDG_CONFIG_HOME).
#   hs_start [sway-log]
#       Start "sway --unsupported-gpu" (stdout+stderr -> sway-log,
#       default /dev/null), wait up to 150x0.1s for the ipc socket, then
#       discover sway's wayland-N socket name. Sets HS_WL_SOCK/HS_SWAY_PID
#       and echoes the wayland socket name. Returns 1 when the ipc socket
#       never appears, 2 when no wayland-* socket is found, 0 on success.
#   hs_register_pids <pid...> / hs_register_comms <comm...>
#       Append to the teardown lists (empty arguments are ignored).
#   hs_stop
#       Kill the registered pids, pkill -x the registered comm names as
#       $HS_USER, "swaymsg -q exit", sleep 1, rm -rf the run dir.
#       Idempotent; safe on a trap and safe to call twice (m3 per state).
#   hs_shot <png> [errlog]
#       "grim -o HEADLESS-1 <png>"; stderr appends to errlog (default
#       $HS_OUTDIR/sway.log). Exit status is grim's.
#
# Globals provided: HS_RUN HS_XDG HS_SOCK HS_USER HS_DISPLAY_NAME HS_MODE
# HS_OUTDIR HS_NAME, plus HS_SWAY_PID/HS_WL_SOCK after hs_start. The
# compatibility aliases RUN XDG SOCK USR DISPLAY_NAME let the pre-T6.3
# harness bodies keep referencing the names they were written against.
# WL_SOCK itself stays a caller global (copy it from $HS_WL_SOCK) because
# hs_as_user intentionally re-evaluates it on every call.
# Knobs (set before the matching call): HS_WL_FALLBACK overrides the
# WAYLAND_DISPLAY default while the session boots (the launcher passes
# wayland-0); HS_EXTRA_ENV adds env assignments to every hs_as_user call.

hs_init() { # hs_init <outdir> [mode] [run-name] [display-name]
  local outdir=${1:?usage: hs_init <outdir> [mode] [run-name] [display-name]}
  local mode=${2:-1280x800}
  local name=${3:-}
  local display=${4:-}
  [ -n "$name" ] || name="$(basename "${BASH_SOURCE[1]:-headless-session}" .sh)-$$"
  [ -n "$display" ] || display=$name

  HS_OUTDIR=$outdir
  HS_MODE=$mode
  HS_NAME=$name
  HS_DISPLAY_NAME=$display
  HS_RUN="/tmp/$name"
  HS_XDG="$HS_RUN/xdg"
  HS_SOCK="$HS_XDG/sway-ipc.sock"
  HS_WL_SOCK=""
  HS_SWAY_PID=""
  HS_PIDS=""
  HS_COMMS=""

  mkdir -p "$HS_XDG"
  chmod 700 "$HS_XDG"
  cat > "$HS_RUN/config" <<CFG
output HEADLESS-1 mode $HS_MODE
for_window [app_id="m0-settings"] floating enable
CFG

  if [ "$(id -u)" -eq 0 ]; then
    # sway refuses to run as root; delegate the whole session to an
    # unprivileged user (bare-metal hosts run these harnesses as root).
    HS_USER=m0run
    id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
    chown -R m0run:m0run "$HS_RUN" "$HS_OUTDIR"
  else
    # CI runners are unprivileged already; run as the current user.
    HS_USER=$(id -un)
  fi

  # Compatibility aliases for the pre-T6.3 harness bodies.
  RUN=$HS_RUN
  XDG=$HS_XDG
  SOCK=$HS_SOCK
  USR=$HS_USER
  DISPLAY_NAME=$HS_DISPLAY_NAME
  return 0
}

hs_as_user() { # hs_as_user <cmd> [args...] — session env wrapper (m0run if root)
  # shellcheck disable=SC2086  # HS_EXTRA_ENV is a deliberate word list
  if [ "$(id -u)" -eq 0 ]; then
    runuser -u "$HS_USER" -- env \
      XDG_RUNTIME_DIR="$HS_XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$HS_SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-${HS_WL_FALLBACK:-$HS_DISPLAY_NAME}}" \
      ${HS_EXTRA_ENV[@]+"${HS_EXTRA_ENV[@]}"} \
      "$@"
  else
    env \
      XDG_RUNTIME_DIR="$HS_XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$HS_SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-${HS_WL_FALLBACK:-$HS_DISPLAY_NAME}}" \
      ${HS_EXTRA_ENV[@]+"${HS_EXTRA_ENV[@]}"} \
      "$@"
  fi
}

hs_start() { # hs_start [sway-log] — 0 ok (echoes wayland sock), 1 no ipc, 2 no wayland
  local log=${1:-/dev/null} i
  # headless+pixman never touches the GPU, but sway refuses to start on
  # hosts with the proprietary nvidia driver unless told we know best.
  hs_as_user sway --unsupported-gpu -c "$HS_RUN/config" >"$log" 2>&1 &
  HS_SWAY_PID=$!
  hs_register_pids "$HS_SWAY_PID"
  for i in $(seq 1 150); do
    [ -S "$HS_SOCK" ] && break
    sleep 0.1
  done
  [ -S "$HS_SOCK" ] || return 1
  # sway names its wayland socket wayland-N; discover the actual name so
  # clients connect to the compositor the session really created.
  HS_WL_SOCK=$(ls "$HS_XDG" | grep -m1 '^wayland-' || true)
  [ -n "$HS_WL_SOCK" ] || return 2
  echo "$HS_WL_SOCK"
}

hs_register_pids() { # hs_register_pids <pid...> — hs_stop will kill these
  local p
  for p in "$@"; do
    [ -n "$p" ] && HS_PIDS="$HS_PIDS $p"
  done
  return 0
}

hs_register_comms() { # hs_register_comms <comm...> — hs_stop will pkill -x these
  local c
  for c in "$@"; do
    [ -n "$c" ] && HS_COMMS="$HS_COMMS $c"
  done
  return 0
}

hs_kill_tree() { # hs_kill_tree <pid> [signal=TERM] — signal a pid and every descendant, leaves first
  # A plain `kill $BUS_PID` on `dbus-run-session -- bash -c '...; sleep 600'`
  # orphans the dbus-daemon and the sleep (reparented to init, never reaped
  # by a later pkill in the unprivileged path); walking /proc's ppid links
  # reaches them whatever runuser/env/exec did to the process tree.
  local pid=$1 sig=${2:-TERM} c
  for c in $(pgrep -P "$pid" 2>/dev/null); do
    hs_kill_tree "$c" "$sig"
  done
  kill -s "$sig" "$pid" 2>/dev/null || true
}

hs_stop() { # hs_stop — idempotent teardown: kills, swaymsg exit, rm -rf run dir
  local p c
  # shellcheck disable=SC2086  # HS_PIDS/HS_COMMS are deliberate word lists
  for p in $HS_PIDS; do
    hs_kill_tree "$p"
  done
  # shellcheck disable=SC2086
  for c in $HS_COMMS; do
    pkill -u "$HS_USER" -x "$c" 2>/dev/null || true
  done
  hs_as_user swaymsg -q exit 2>/dev/null || true
  sleep 1
  [ -n "${HS_RUN:-}" ] && rm -rf "$HS_RUN"
  HS_PIDS=""
  HS_COMMS=""
  return 0
}

hs_shot() { # hs_shot <png> [errlog] — grim screenshot of HEADLESS-1
  hs_as_user grim -o HEADLESS-1 "$1" 2>>"${2:-$HS_OUTDIR/sway.log}"
}
