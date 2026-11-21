#!/usr/bin/env bash
# T2.3 + T3.2 verification: run m0-launcher (Slint software-rendered
# launcher on a wlr-layer-shell Overlay surface) inside a real sway
# headless session.
#
# Five runs against a fixture app dir:
#   A) --inject-keys "Down,Down,sleep1.2,Enter": proves the popup renders,
#      the selection band follows the Down keys (pixel bands move), Enter
#      launches the selection through launch-core (marker file + SPAWN_OK),
#      and the child is reaped before exit.
#   B) --inject-keys "Escape": proves dismissal closes the popup.
#   C) --inject-text "m3,sleep1.2,Enter": typing filters the list through
#      the T3.1 rank core (unique match), Enter launches it and records
#      frequency (FREQ_RECORDED, in-memory only).
#   D) two --query runs ("te" plain vs boosted): same-tier frequency
#      tie-break flips the order — the ranking semantics end to end.
#   E) --inject-text "preedit,fi,sleep1.0,Escape,sleep1.0,Escape": with a
#      composition open, the first Escape commits (popup stays visible)
#      and only the second closes it — the IME-safe dismissal contract.
#   F) singleton toggle cycle (T3.3, 5.3): a resident owner, a second
#      --toggle invocation that forwards (with a simulated compositor
#      token) and exits without stacking a surface, the owner closing via
#      the IME-safe path, and a third --toggle reopening the popup.
#   G) owner crash self-heal + token evidence (T3.3): kill -9 the owner,
#      the next --toggle recovers the stale socket and opens; a real
#      launch then logs TOKEN_INJECTED (with the target env carrying
#      XDG_ACTIVATION_TOKEN) or a diagnosable TOKEN_ABSENT reason, and
#      the target's recorded env must match the logged path.
#   H) terminal adapter + D-Bus name wrapper (T3.4, ADR 0007): a
#      Terminal=true entry launches through the configured M0_TERMINAL
#      fake terminal (recorded argv must be exactly the entry argv; the
#      token env must match the logged token path both ways), without
#      the adapter the plan is rejected with TERMINAL_ADAPTER_ABSENT and
#      exit 1; the --features dbus build registers org.m0.Launcher under
#      dbus-run-session (probed via NameHasOwner) and degrades cleanly
#      both without a bus (no-session-bus) and with the feature off
#      (feature-disabled). H bus branches need the dbus binary as arg 3.
#   I) application-side D-Bus activation (T3.6, ADR 0008): a
#      DBusActivatable entry with no Exec activates over the session bus —
#      I1 without a token (platform-data omits desktop-startup-id), I2 with
#      a forwarded singleton token (key present, length matches), I3 against
#      a hanging service (exactly one received call, FAILED reason=timeout
#      after the 5 s budget, no retry), I4 the default feature-off binary
#      visibly skipping (reason=feature-disabled, exit 1, no Exec fallback).
#      I1–I3 need the dbus binary as arg 3 plus its sibling mock-dbus-app.
#
#
# Usage: scripts/sway-headless-launcher.sh <binary> <outdir> [dbus-binary]
# Requires sway, swaymsg, grim, python3 with PIL, and libxkbcommon. The
# optional third binary (a --features dbus build) enables the run H bus
# branches; without it they report NA and the degraded branches only.
set -euo pipefail

BIN=${1:?usage: sway-headless-launcher.sh <binary> <outdir>}
OUTDIR=${2:?usage: sway-headless-launcher.sh <binary> <outdir>}
DBUS_BIN=${3:-}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"

# Single source of truth: popup geometry from the crate sources.
SRC_RUNNER="$(dirname "$0")/../crates/m0-launcher/src/runner.rs"
SRC_WAYLAND="$(dirname "$0")/../crates/m0-launcher/src/wayland.rs"
get_const() { sed -n "s/^pub const $2.*= \([0-9][0-9]*\);$/\1/p" "$1" | head -1; }
POPUP_W=$(get_const "$SRC_RUNNER" POPUP_W)
POPUP_H=$(get_const "$SRC_RUNNER" POPUP_H)
MARGIN_TOP=$(get_const "$SRC_WAYLAND" POPUP_MARGIN_TOP)
for v in "$POPUP_W" "$POPUP_H" "$MARGIN_TOP"; do
  [ -n "$v" ] || { echo "cannot extract popup geometry from crate sources" >&2; exit 1; }
done

OUT_W=1280
OUT_H=800

RUN=/tmp/m0-launcher-run-$$
mkdir -p "$RUN/xdg" "$RUN/apps"
chmod 700 "$RUN/xdg"
cp "$BIN" "$RUN/launcher"

# Fixture entries. Names are chosen so the marker app sits at row index 2:
# two Down presses move the selection onto it, Enter must spawn `touch`.
fixture() {
  cat > "$RUN/apps/$1.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$1
Exec=$2
EOF
}
fixture Alacritty "alacritty"
fixture Calculator "gnome-calculator"
fixture M3Marker "touch $RUN/marker-hit"
fixture Terminal "xterm"
fixture TextEditor "kwrite"
fixture Zed "zedit"
# Run G target: a real child whose full environment lands in a file, so
# the token injection (or its diagnosable absence) is provable.
fixture TokenProbe "sh -c \"env > $RUN/token-env.txt\""
# Run H target: Terminal=true, launched through the fake terminal below.
# The name avoids the substrings other runs type ("te", "m3", "tok", "fi")
# and sorts after every existing row, so run A's row index and runs C/E/G
# filters are untouched.
cat > "$RUN/apps/zwrap.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=ZWrap
Exec=wrap-child --flag one
Terminal=true
EOF
# Run I target: DBusActivatable with no Exec (spec-legal). The desktop ID
# maps to the bus name org.m0.MockApp; the Name sorts after ZWrap so run
# A's row indices and every typed filter above are untouched.
cat > "$RUN/apps/org.m0.MockApp.desktop" <<'FIXEOF'
[Desktop Entry]
Type=Application
Name=ZzDbus
Exec=
DBusActivatable=true
FIXEOF
# The configured terminal (M0_TERMINAL): records its own argv (which must
# be exactly the wrapped entry argv — the adapter prefix is argv[0]) and
# its full environment, then exits 0.
cat > "$RUN/fake-term" <<EOF
#!/bin/sh
printf '%s\n' "\$@" > "$RUN/term-argv.txt"
env > "$RUN/term-env.txt"
EOF
chmod 755 "$RUN/fake-term"

echo "output HEADLESS-1 mode ${OUT_W}x${OUT_H}" > "$RUN/config"

XDG="$RUN/xdg"
SOCK="$XDG/sway-ipc.sock"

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
      WAYLAND_DISPLAY="${WL_SOCK:-wayland-0}" \
      "$@"
  }
else
  as_user() {
    env \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless \
      WLR_LIBINPUT_NO_DEVICES=1 \
      WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" \
      WAYLAND_DISPLAY="${WL_SOCK:-wayland-0}" \
      "$@"
  }
fi

cleanup() {
  kill "${LAUNCHER_PID:-0}" 2>/dev/null || true
  [ -n "${SWAY_PID:-}" ] && kill "$SWAY_PID" 2>/dev/null || true
  sleep 1
  rm -rf "$RUN"
}
trap cleanup EXIT

as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/sway.log" 2>&1 &
SWAY_PID=$!
for _ in $(seq 1 150); do
  [ -S "$SOCK" ] && break
  sleep 0.1
done
[ -S "$SOCK" ] || { echo "sway socket never appeared" | tee "$OUTDIR/summary.txt"; cat "$OUTDIR/sway.log" >&2; exit 1; }
WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true)
[ -n "$WL_SOCK" ] || { echo "no wayland socket in $XDG" | tee "$OUTDIR/summary.txt"; exit 1; }

shot() { # shot <outfile>
  as_user grim -o HEADLESS-1 "$1" 2>>"$OUTDIR/sway.log"
}

# ---- Run A: navigate Down, Down, Enter ------------------------------------
LAUNCHER_PID=""
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "Down,Down,sleep1.2,Enter" --inject-delay-ms 2500 \
  >"$OUTDIR/launcher-a.log" 2>&1 &
LAUNCHER_PID=$!
A0=$(date +%s.%N)
sleep_until() { # sleep_until <offset-seconds-from-A0>
  local d
  d=$(echo "$A0 + $1 - $(date +%s.%N)" | bc)
  if [ "$(echo "$d > 0" | bc)" -eq 1 ]; then sleep "$d"; fi
}
sleep_until 1.5 && shot "$OUTDIR/a-initial.png"
sleep_until 3.0 && shot "$OUTDIR/a-selected.png"
wait "$LAUNCHER_PID" || true
RC_A=$?
# Captured before run B's cleanup wipes the marker again.
MARKER=no; [ -f "$RUN/marker-hit" ] && MARKER=yes

# ---- Run B: Escape dismisses ----------------------------------------------
rm -f "$RUN/marker-hit"
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "Escape" --inject-delay-ms 2000 \
  >"$OUTDIR/launcher-b.log" 2>&1 &
LAUNCHER_PID=$!
sleep 1.2
shot "$OUTDIR/b-visible.png" || true
wait "$LAUNCHER_PID" || true
RC_B=$?
shot "$OUTDIR/b-after-exit.png" || true

# ---- Run C: type to filter, Enter launches the match ----------------------
rm -f "$RUN/marker-hit"
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "m3,sleep1.2,Enter" --inject-delay-ms 2500 \
  >"$OUTDIR/launcher-c.log" 2>&1 &
LAUNCHER_PID=$!
C0=$(date +%s.%N)
sleep_until_c() { # sleep_until_c <offset-seconds-from-C0>
  local d
  d=$(echo "$C0 + $1 - $(date +%s.%N)" | bc)
  if [ "$(echo "$d > 0" | bc)" -eq 1 ]; then sleep "$d"; fi
}
sleep_until_c 1.5 && shot "$OUTDIR/c-initial.png"
sleep_until_c 3.6 && shot "$OUTDIR/c-filtered.png"
RC_C=0; wait "$LAUNCHER_PID" || RC_C=$?
MARKER_C=no; [ -f "$RUN/marker-hit" ] && MARKER_C=yes

# ---- Run D: same-tier frequency flip (headless --query seam) --------------
TE_PLAIN=$("$RUN/launcher" --apps-dir "$RUN/apps" --query te | head -2 | tr '\n' ' ')
TE_BOOST=$("$RUN/launcher" --apps-dir "$RUN/apps" --query te --boost TextEditor.desktop | head -2 | tr '\n' ' ')
FLIP=0
case "$TE_PLAIN" in
  "Terminal.desktop"*) case "$TE_BOOST" in
    "TextEditor.desktop"*) FLIP=1 ;;
  esac ;;
esac

# ---- Run E: IME guard, first Escape commits, second closes ----------------
# The gap after the FIRST Escape is 1.5s so the e-after-first-esc shot at
# E0+4.2 sits safely inside the "committed but still open" interval
# (first frame + 3.0s .. + 4.5s) even when the first frame lands fast.
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "preedit,fi,sleep1.0,Escape,sleep1.5,Escape" --inject-delay-ms 2000 \
  >"$OUTDIR/launcher-e.log" 2>&1 &
LAUNCHER_PID=$!
E0=$(date +%s.%N)
sleep_until_e() { # sleep_until_e <offset-seconds-from-E0>
  local d
  d=$(echo "$E0 + $1 - $(date +%s.%N)" | bc)
  if [ "$(echo "$d > 0" | bc)" -eq 1 ]; then sleep "$d"; fi
}
sleep_until_e 3.0 && shot "$OUTDIR/e-composing.png"
sleep_until_e 4.2 && shot "$OUTDIR/e-after-first-esc.png"
RC_E=0; wait "$LAUNCHER_PID" || RC_E=$?
shot "$OUTDIR/e-after-exit.png" || true

# ---- Run F: singleton toggle cycle (T3.3, §5.3) ----------------------------
# F1: a resident owner (kept alive by one long sleep step).
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "sleep14" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-f1.log" 2>&1 &
F1_PID=$!
sleep 2.0
shot "$OUTDIR/f-open.png" || true
# F2: a second --toggle invocation forwards the toggle intent plus a
# simulated compositor-injected token to the owner and exits 0, without
# stacking a second surface.
as_user env XDG_ACTIVATION_TOKEN=fwd-harness-token \
  "$RUN/launcher" --apps-dir "$RUN/apps" --toggle \
  >"$OUTDIR/launcher-f2.log" 2>&1 &
F2_PID=$!
RC_F2=0; wait "$F2_PID" || RC_F2=$?
# The owner must close through the IME-safe dismissal path and exit 0.
RC_F1=0; wait "$F1_PID" || RC_F1=$?
shot "$OUTDIR/f-closed.png" || true
# F3: with the owner gone, the next --toggle opens the popup again.
# sleep3 keeps the popup open for the screenshot, then Escape closes it
# through the normal dismissal path so the owner exits on its own.
as_user "$RUN/launcher" --apps-dir "$RUN/apps" --toggle \
  --inject-keys "sleep3,Escape" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-f3.log" 2>&1 &
F3_PID=$!
sleep 2.0
shot "$OUTDIR/f-reopened.png" || true
RC_F3=0; wait "$F3_PID" || RC_F3=$?

# ---- Run G: owner crash self-heal + token evidence (T3.3) ------------------
# G1: owner killed with SIGKILL — no socket unlink. The next invocation
# must probe the dead socket, recover it and open.
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "sleep10" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-g1.log" 2>&1 &
G1_PID=$!
sleep 2.0
pkill -9 -u m0run -f "$RUN/launcher" 2>/dev/null || true
wait "$G1_PID" 2>/dev/null || true
sleep 0.5
as_user "$RUN/launcher" --apps-dir "$RUN/apps" --toggle \
  --inject-keys "sleep2,Escape" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-g2.log" 2>&1 &
G2_PID=$!
sleep 1.8
shot "$OUTDIR/g-stale-reopened.png" || true
RC_G2=0; wait "$G2_PID" || RC_G2=$?
# G3: a real launch through the token path. Headless seats carry no input
# serial, so the expected evidence is TOKEN_ABSENT reason=no-input-serial
# (a compositor with a real keyboard would show TOKEN_REQUESTED +
# TOKEN_INJECTED and the env file would carry XDG_ACTIVATION_TOKEN).
rm -f "$RUN/token-env.txt"
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "tok,sleep1.2,Enter" --inject-delay-ms 2000 \
  >"$OUTDIR/launcher-g3.log" 2>&1 &
G3_PID=$!
RC_G3=0; wait "$G3_PID" || RC_G3=$?

# ---- Run H: terminal adapter + D-Bus name wrapper (T3.4, ADR 0007) --------
# H1: Terminal=true through the configured adapter; the wrap must be
# adapter_argv ++ entry_argv (fake-term's "$@" == the entry argv) and the
# recorded environment must match the logged token path in both directions.
as_user env M0_TERMINAL="$RUN/fake-term" \
  "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "zwrap,sleep1.2,Enter" --inject-delay-ms 800 \
  >"$OUTDIR/launcher-h1.log" 2>&1 &
H1_PID=$!
RC_H1=0; wait "$H1_PID" || RC_H1=$?
# H1b: without an adapter the same entry keeps the diagnosable rejection
# (SPAWN_PLAN_REJECTED + TERMINAL_ADAPTER_ABSENT naming the env var) and
# exits 1.
as_user env -u M0_TERMINAL \
  "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "zwrap,sleep1.2,Enter" --inject-delay-ms 800 \
  >"$OUTDIR/launcher-h1b.log" 2>&1 &
H1B_PID=$!
RC_H1B=0; wait "$H1B_PID" || RC_H1B=$?

# H2 (needs the dbus binary): under a real session bus the owner registers
# org.m0.Launcher — probed live through the bus itself; H3b: the same
# binary with no bus address degrades with reason=no-session-bus and still
# runs its UI lifecycle. Payload files keep the nested env quoting sane.
H_BUS_NAME=NA
H_BUS_NOADDR=NA
if [ -n "$DBUS_BIN" ] && [ -x "$DBUS_BIN" ]; then
  cp "$DBUS_BIN" "$RUN/launcher-dbus"
  chmod 755 "$RUN/launcher-dbus"
  cat > "$RUN/h2-payload.sh" <<EOF
#!/bin/sh
"$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  --inject-keys "sleep8,Escape" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-h2.log" 2>&1 &
LP=\$!
# Probe NameHasOwner with retries: registration follows window setup, so a
# single sample can race it on a loaded host. Poll up to ~6 s while the
# owner lives (probe evidence, not the assertion itself).
i=0
while [ \$i -lt 12 ]; do
  sleep 0.5
  if busctl --user call org.freedesktop.DBus /org/freedesktop/DBus \
      org.freedesktop.DBus NameHasOwner s org.m0.Launcher \
      >"$OUTDIR/h2-name.txt" 2>&1; then
    grep -q 'b true' "$OUTDIR/h2-name.txt" && break
  fi
  i=\$((i+1))
done
wait \$LP
EOF
  chmod 755 "$RUN/h2-payload.sh"
  RC_H2=0
  as_user dbus-run-session -- sh "$RUN/h2-payload.sh" || RC_H2=$?
  H_BUS_NAME=0
  if [ "$RC_H2" = 0 ] \
    && grep -q '^DBUS_NAME_OK name=org.m0.Launcher$' "$OUTDIR/launcher-h2.log" \
    && grep -q 'true' "$OUTDIR/h2-name.txt"; then
    H_BUS_NAME=1
  fi
  cat > "$RUN/h3b-payload.sh" <<EOF
#!/bin/sh
unset DBUS_SESSION_BUS_ADDRESS
exec "$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  --inject-keys "sleep1.5,Escape" --inject-delay-ms 500
EOF
  chmod 755 "$RUN/h3b-payload.sh"
  RC_H3B=0
  as_user sh "$RUN/h3b-payload.sh" >"$OUTDIR/launcher-h3b.log" 2>&1 || RC_H3B=$?
  H_BUS_NOADDR=0
  if [ "$RC_H3B" = 0 ] \
    && grep -q '^DBUS_NAME_DEGRADED name=org.m0.Launcher reason=no-session-bus$' "$OUTDIR/launcher-h3b.log"; then
    H_BUS_NOADDR=1
  fi
fi
# H3a (always, needs only dbus-run-session): the default feature-off build
# under a bus degrades with reason=feature-disabled and still opens/closes.
H_BUS_FEATURE_DEGRADED=NA
if command -v dbus-run-session >/dev/null 2>&1; then
  cat > "$RUN/h3a-payload.sh" <<EOF
#!/bin/sh
exec "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-keys "sleep1.5,Escape" --inject-delay-ms 500
EOF
  chmod 755 "$RUN/h3a-payload.sh"
  RC_H3A=0
  as_user dbus-run-session -- sh "$RUN/h3a-payload.sh" >"$OUTDIR/launcher-h3a.log" 2>&1 || RC_H3A=$?
  H_BUS_FEATURE_DEGRADED=0
  if [ "$RC_H3A" = 0 ] \
    && grep -q '^DBUS_NAME_DEGRADED name=org.m0.Launcher reason=feature-disabled$' "$OUTDIR/launcher-h3a.log"; then
    H_BUS_FEATURE_DEGRADED=1
  fi
fi

# ---- Run I: application-side D-Bus activation (T3.6, ADR 0008) ------------
# I1–I3 run the --features dbus binary (and the mock-dbus-app sibling of
# arg 3) under dbus-run-session, so launcher + mock share one session bus
# while the popup still lives on the headless sway session.
MOCK_BIN="$(dirname "$DBUS_BIN")/mock-dbus-app"
I_ACTIVATE_NOTOKEN=NA
I_ACTIVATE_TOKEN=NA
I_ACTIVATE_TIMEOUT=NA
if [ -n "$DBUS_BIN" ] && [ -x "$DBUS_BIN" ] && [ -x "$MOCK_BIN" ]; then
  cp "$MOCK_BIN" "$RUN/mock-dbus-app"
  chmod 755 "$RUN/mock-dbus-app"

  # I1: no token anywhere (headless seats have no input serial), so the
  # activation platform-data must omit desktop-startup-id.
  cat > "$RUN/i1-payload.sh" <<I1EOF
#!/bin/sh
"$RUN/mock-dbus-app" --calls "$RUN/i1-calls.txt" &
MOCK=\$!
sleep 0.5
"$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  --inject-text "zzdbus,sleep1.2,Enter" --inject-delay-ms 800 \
  >"$OUTDIR/launcher-i1.log" 2>&1
RC=\$?
kill \$MOCK 2>/dev/null || true
exit \$RC
I1EOF
  chmod 755 "$RUN/i1-payload.sh"
  RC_I1=0
  as_user dbus-run-session -- sh "$RUN/i1-payload.sh" || RC_I1=$?
  I_ACTIVATE_NOTOKEN=0
  if [ "$RC_I1" = 0 ] \
    && grep -q '^DBUS_ACTIVATE_REQUESTED bus=org.m0.MockApp method=Activate startup-id=absent$' "$OUTDIR/launcher-i1.log" \
    && grep -q '^DBUS_ACTIVATE_OK bus=org.m0.MockApp$' "$OUTDIR/launcher-i1.log" \
    && [ "$(grep -c '^Activate startup-id=absent$' "$RUN/i1-calls.txt" || true)" = 1 ]; then
    I_ACTIVATE_NOTOKEN=1
  fi

  # I2: a forwarded singleton token (the vault consumes it once) must ride
  # platform-data as desktop-startup-id; the mock records its length.
  cat > "$RUN/i2-payload.sh" <<I2EOF
#!/bin/sh
"$RUN/mock-dbus-app" --calls "$RUN/i2-calls.txt" &
MOCK=\$!
sleep 0.5
"$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  --inject-text "sleep4,zzdbus,sleep1.2,Enter" --inject-delay-ms 500 \
  >"$OUTDIR/launcher-i2.log" 2>&1 &
LP=\$!
sleep 2
XDG_ACTIVATION_TOKEN=fwd-i2-harness-token \
  "$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  >"$OUTDIR/launcher-i2-fwd.log" 2>&1
wait \$LP
RC=\$?
kill \$MOCK 2>/dev/null || true
exit \$RC
I2EOF
  chmod 755 "$RUN/i2-payload.sh"
  RC_I2=0
  as_user dbus-run-session -- sh "$RUN/i2-payload.sh" || RC_I2=$?
  I_ACTIVATE_TOKEN=0
  if [ "$RC_I2" = 0 ] \
    && grep -q '^TOKEN_FORWARD_RECEIVED len=20$' "$OUTDIR/launcher-i2.log" \
    && grep -q '^SINGLETON_SHOW_DEDUP$' "$OUTDIR/launcher-i2.log" \
    && grep -q '^TOKEN_INJECTED source=forwarded$' "$OUTDIR/launcher-i2.log" \
    && grep -q '^DBUS_ACTIVATE_REQUESTED bus=org.m0.MockApp method=Activate startup-id=len:20$' "$OUTDIR/launcher-i2.log" \
    && grep -q '^DBUS_ACTIVATE_OK bus=org.m0.MockApp$' "$OUTDIR/launcher-i2.log" \
    && [ "$(grep -c '^Activate startup-id=len:20$' "$RUN/i2-calls.txt" || true)" = 1 ]; then
    I_ACTIVATE_TOKEN=1
  fi

  # I3: the service receives the call but never replies (--hang): exactly
  # one recorded call, the launcher fails visibly at its 5 s budget with
  # reason=timeout and exits 1. The single call line is the no-retry proof.
  cat > "$RUN/i3-payload.sh" <<I3EOF
#!/bin/sh
"$RUN/mock-dbus-app" --calls "$RUN/i3-calls.txt" --hang &
MOCK=\$!
sleep 0.5
"$RUN/launcher-dbus" --apps-dir "$RUN/apps" \
  --inject-text "zzdbus,sleep1.2,Enter" --inject-delay-ms 800 \
  >"$OUTDIR/launcher-i3.log" 2>&1
RC=\$?
kill -9 \$MOCK 2>/dev/null || true
exit \$RC
I3EOF
  chmod 755 "$RUN/i3-payload.sh"
  RC_I3=0
  as_user dbus-run-session -- sh "$RUN/i3-payload.sh" || RC_I3=$?
  MOCK_CALLS=$(grep -c '^Activate ' "$RUN/i3-calls.txt" || true)
  I_ACTIVATE_TIMEOUT=0
  if [ "$RC_I3" = 1 ] \
    && [ "$MOCK_CALLS" = 1 ] \
    && grep -q '^DBUS_ACTIVATE_FAILED bus=org.m0.MockApp reason=timeout$' "$OUTDIR/launcher-i3.log"; then
    I_ACTIVATE_TIMEOUT=1
  fi
fi

# I4 (always, needs only the default binary): a feature-off build meeting
# a DBusActivatable entry skips with reason=feature-disabled and exits 1 —
# the visible-failure, no-Exec-fallback clause (§6.1, ADR 0008 #5).
as_user "$RUN/launcher" --apps-dir "$RUN/apps" \
  --inject-text "zzdbus,sleep1.2,Enter" --inject-delay-ms 800 \
  >"$OUTDIR/launcher-i4.log" 2>&1 &
I4_PID=$!
RC_I4=0; wait "$I4_PID" || RC_I4=$?
I_FEATURE_SKIPPED=0
if [ "$RC_I4" = 1 ] \
  && grep -q '^DBUS_ACTIVATE_SKIPPED bus=org.m0.MockApp reason=feature-disabled$' "$OUTDIR/launcher-i4.log"; then
  I_FEATURE_SKIPPED=1
fi

# Raw I-section evidence (the mock's call records live in the wiped $RUN);
# copy them into OUTDIR next to the launcher logs.
for f in "$RUN"/i1-calls.txt "$RUN"/i2-calls.txt "$RUN"/i3-calls.txt; do
  [ -f "$f" ] && cp "$f" "$OUTDIR/"
done

# ---- Evidence collection ---------------------------------------------------
SPAWN_OK=$(grep -c '^SPAWN_OK program=touch' "$OUTDIR/launcher-a.log" || true)
REAP=$(grep -c '^SPAWNED=1 REAPED=1' "$OUTDIR/launcher-a.log" || true)
INJECT_PLAN=$(grep -c '^INJECT_PLAN keys=3' "$OUTDIR/launcher-a.log" || true)
FREQ_RECORDED=$(grep -c '^FREQ_RECORDED M3Marker.desktop=1$' "$OUTDIR/launcher-c.log" || true)
TEXT_PLAN_C=$(grep -c '^INJECT_TEXT_PLAN steps=3' "$OUTDIR/launcher-c.log" || true)
SPAWN_OK_C=$(grep -c '^SPAWN_OK program=touch' "$OUTDIR/launcher-c.log" || true)
TEXT_PLAN_E=$(grep -c '^INJECT_TEXT_PLAN steps=6' "$OUTDIR/launcher-e.log" || true)
F_FORWARD_LINE=$(grep -c '^SINGLETON_FORWARDED intent=toggle' "$OUTDIR/launcher-f2.log" || true)
F_TOGGLE_RECEIVED=$(grep -c '^SINGLETON_TOGGLE_RECEIVED' "$OUTDIR/launcher-f1.log" || true)
F_TOKEN_FORWARD=$(grep -c '^TOKEN_FORWARD_RECEIVED len=17' "$OUTDIR/launcher-f1.log" || true)
G_STALE_RECOVERED=$(grep -c '^SINGLETON_STALE_RECOVERED=1' "$OUTDIR/launcher-g2.log" || true)
TOKEN_INJECTED_G3=$(grep -c '^TOKEN_INJECTED' "$OUTDIR/launcher-g3.log" || true)
TOKEN_ABSENT_G3=$(grep -c '^TOKEN_ABSENT reason=' "$OUTDIR/launcher-g3.log" || true)
TOKEN_ENV_HIT=0
if [ -f "$RUN/token-env.txt" ] && grep -q '^XDG_ACTIVATION_TOKEN=' "$RUN/token-env.txt"; then
  TOKEN_ENV_HIT=1
fi
# The logged token path and the target environment must agree either way.
TOKEN_CONSISTENT=0
if [ "$TOKEN_INJECTED_G3" = 1 ] && [ "$TOKEN_ENV_HIT" = 1 ]; then TOKEN_CONSISTENT=1; fi
if [ "$TOKEN_ABSENT_G3" = 1 ] && [ "$TOKEN_ENV_HIT" = 0 ]; then TOKEN_CONSISTENT=1; fi
BINDINGS_DOC=no
if [ -f "$(dirname "$0")/../docs/bindings/compositor-keybindings.md" ]; then BINDINGS_DOC=yes; fi
# Run H evidence: wrap argv, token-env consistency in both directions,
# diagnosable adapter absence, and the three bus branches.
H_TERM_ARGV=0
if [ -f "$RUN/term-argv.txt" ] \
  && [ "$(cat "$RUN/term-argv.txt")" = "wrap-child
--flag
one" ]; then
  H_TERM_ARGV=1
fi
H1_INJECTED=$(grep -c '^TOKEN_INJECTED' "$OUTDIR/launcher-h1.log" || true)
H1_ABSENT=$(grep -c '^TOKEN_ABSENT reason=' "$OUTDIR/launcher-h1.log" || true)
H1_SID_LOG=$(grep -c '^STARTUP_ID_EXPORTED len=' "$OUTDIR/launcher-h1.log" || true)
H1_ENV_TOKEN=0
H1_ENV_SID=0
if [ -f "$RUN/term-env.txt" ]; then
  grep -q '^XDG_ACTIVATION_TOKEN=' "$RUN/term-env.txt" && H1_ENV_TOKEN=1
  grep -q '^DESKTOP_STARTUP_ID=' "$RUN/term-env.txt" && H1_ENV_SID=1
fi
H_TERM_ENV_CONSISTENT=0
if [ "$H1_INJECTED" = 1 ] && [ "$H1_ENV_TOKEN" = 1 ] && [ "$H1_ENV_SID" = 1 ] \
  && [ "$H1_SID_LOG" = 1 ]; then H_TERM_ENV_CONSISTENT=1; fi
if [ "$H1_ABSENT" = 1 ] && [ "$H1_ENV_TOKEN" = 0 ] && [ "$H1_ENV_SID" = 0 ] \
  && [ "$H1_SID_LOG" = 0 ]; then H_TERM_ENV_CONSISTENT=1; fi
H_TERM_ABSENT_LOG=0
if [ "$RC_H1B" = 1 ] \
  && grep -q '^SPAWN_PLAN_REJECTED' "$OUTDIR/launcher-h1b.log" \
  && grep -q '^TERMINAL_ADAPTER_ABSENT env=M0_TERMINAL entry=zwrap.desktop$' "$OUTDIR/launcher-h1b.log"; then
  H_TERM_ABSENT_LOG=1
fi

AUDIT=unknown
if [ -f "$OUTDIR/a-initial.png" ] && [ -f "$OUTDIR/a-selected.png" ]; then
  AUDIT=$(python3 - "$OUTDIR" "$POPUP_W" "$POPUP_H" "$MARGIN_TOP" "$OUT_W" <<'PY'
import sys, os
from PIL import Image

outdir, pw, ph, margin, ow = sys.argv[1], *map(int, sys.argv[2:6])
x0 = (ow - pw) // 2
bg, header, accent = (29, 33, 39), (35, 40, 51), (54, 104, 158)
text_color = (232, 234, 240)

def near(c, ref, tol=14):
    return all(abs(a - b) <= tol for a, b in zip(c, ref))

def accent_band(path):
    """Return (y0, y1) of the accent selection band inside the popup.

    The header divider is accent-colored too but only 2px tall; the
    selection row is a 44px run, so only runs at least 20px tall count.
    """
    im = Image.open(path).convert("RGB")
    runs = []
    run = None
    for y in range(margin, margin + ph):
        hit = any(near(im.getpixel((x, y)), accent) for x in range(x0 + 40, x0 + pw - 40, 6))
        if hit:
            run = [y, y] if run is None else [run[0], y]
        else:
            if run and run[1] - run[0] >= 20:
                runs.append(tuple(run))
            run = None
    if run and run[1] - run[0] >= 20:
        runs.append(tuple(run))
    return runs[0] if len(runs) == 1 else None

def has_text_ink(path):
    im = Image.open(path).convert("RGB")
    hits = 0
    for y in range(margin + 40, margin + ph):
        for x in range(x0, x0 + pw, 4):
            if near(im.getpixel((x, y)), text_color, tol=40):
                hits += 1
    return hits >= 20

def popup_visible(path):
    im = Image.open(path).convert("RGB")
    return near(im.getpixel((x0 + pw // 2, margin + ph // 2)), bg)

a1 = accent_band(os.path.join(outdir, "a-initial.png"))
a2 = accent_band(os.path.join(outdir, "a-selected.png"))
checks = {
    "initial_band": a1 is not None,
    "selected_band": a2 is not None,
    # Two Down presses move the band down by two 48px rows; allow one row of
    # slack for capture timing but require a real move.
    "band_moved_two_rows": a1 is not None and a2 is not None and (a2[0] - a1[0]) >= 44,
    "text_ink": has_text_ink(os.path.join(outdir, "a-initial.png")),
    "popup_b_visible": popup_visible(os.path.join(outdir, "b-visible.png")),
    "popup_b_closed": not popup_visible(os.path.join(outdir, "b-after-exit.png")),
}
# T3.2 runs: filtered popup still renders a single selection band; during
# run E the popup must still be open right after the FIRST Escape (the
# composition was committed, not discarded) and gone after the second.
c_band = accent_band(os.path.join(outdir, "c-filtered.png"))
checks["c_filtered_band"] = c_band is not None
checks["c_text_ink"] = has_text_ink(os.path.join(outdir, "c-filtered.png"))
checks["e_first_esc_open"] = popup_visible(os.path.join(outdir, "e-after-first-esc.png"))
checks["e_after_exit_closed"] = not popup_visible(os.path.join(outdir, "e-after-exit.png"))
# T3.3 runs: the toggle closes the owner (no surface), the third call
# reopens it, and the stale-socket recovery run maps a popup again.
checks["f_closed"] = not popup_visible(os.path.join(outdir, "f-closed.png"))
checks["f_reopened"] = popup_visible(os.path.join(outdir, "f-reopened.png"))
checks["g_stale_reopened"] = popup_visible(os.path.join(outdir, "g-stale-reopened.png"))
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + ",".join(f"{k}={v}" for k, v in checks.items()))
PY
  )
fi

{
  echo "RC_A=$RC_A"
  echo "RC_B=$RC_B"
  echo "MARKER=$MARKER"
  echo "SPAWN_OK=$SPAWN_OK"
  echo "REAPED=$REAP"
  echo "INJECT_PLAN=$INJECT_PLAN"
  echo "RC_C=$RC_C"
  echo "MARKER_C=$MARKER_C"
  echo "FREQ_RECORDED=$FREQ_RECORDED"
  echo "TEXT_PLAN_C=$TEXT_PLAN_C"
  echo "SPAWN_OK_C=$SPAWN_OK_C"
  echo "TE_PLAIN=$TE_PLAIN"
  echo "TE_BOOST=$TE_BOOST"
  echo "FLIP=$FLIP"
  echo "RC_E=$RC_E"
  echo "TEXT_PLAN_E=$TEXT_PLAN_E"
  echo "RC_F1=$RC_F1"
  echo "RC_F2=$RC_F2"
  echo "F_FORWARD=$F_FORWARD_LINE"
  echo "F_TOGGLE_RECEIVED=$F_TOGGLE_RECEIVED"
  echo "F_TOKEN_FORWARD=$F_TOKEN_FORWARD"
  echo "RC_F3=$RC_F3"
  echo "G_STALE_RECOVERED=$G_STALE_RECOVERED"
  echo "RC_G2=$RC_G2"
  echo "RC_G3=$RC_G3"
  echo "TOKEN_INJECTED_G3=$TOKEN_INJECTED_G3"
  echo "TOKEN_ABSENT_G3=$TOKEN_ABSENT_G3"
  echo "TOKEN_ENV_HIT=$TOKEN_ENV_HIT"
  echo "TOKEN_CONSISTENT=$TOKEN_CONSISTENT"
  echo "BINDINGS_DOC=$BINDINGS_DOC"
  echo "RC_H1=$RC_H1"
  echo "H_TERM_ARGV=$H_TERM_ARGV"
  echo "H_TERM_ENV_CONSISTENT=$H_TERM_ENV_CONSISTENT"
  echo "RC_H1B=$RC_H1B"
  echo "H_TERM_ABSENT_LOG=$H_TERM_ABSENT_LOG"
  echo "H_BUS_NAME=$H_BUS_NAME"
  echo "H_BUS_FEATURE_DEGRADED=$H_BUS_FEATURE_DEGRADED"
  echo "H_BUS_NOADDR=$H_BUS_NOADDR"
  echo "I_ACTIVATE_NOTOKEN=$I_ACTIVATE_NOTOKEN"
  echo "I_ACTIVATE_TOKEN=$I_ACTIVATE_TOKEN"
  echo "I_ACTIVATE_TIMEOUT=$I_ACTIVATE_TIMEOUT"
  echo "I_FEATURE_SKIPPED=$I_FEATURE_SKIPPED"
  echo "PIXEL_AUDIT=$AUDIT"
} | tee "$OUTDIR/summary.txt"

case "$AUDIT" in
  pass*) ;;
  *) echo "FAIL: pixel audit did not pass" >&2; exit 2 ;;
esac
[ "$RC_A" = 0 ] && [ "$RC_B" = 0 ] && [ "$MARKER" = yes ] \
  && [ "$SPAWN_OK" = 1 ] && [ "$REAP" = 1 ] && [ "$INJECT_PLAN" = 1 ] \
  || { echo "FAIL: T2.3 behavior checks did not pass" >&2; exit 3; }
[ "$RC_C" = 0 ] && [ "$MARKER_C" = yes ] && [ "$FREQ_RECORDED" = 1 ] \
  && [ "$TEXT_PLAN_C" = 1 ] && [ "$SPAWN_OK_C" = 1 ] \
  || { echo "FAIL: T3.2 query filter checks did not pass" >&2; exit 4; }
[ "$FLIP" = 1 ] \
  || { echo "FAIL: frequency flip check did not pass" >&2; exit 5; }
[ "$RC_E" = 0 ] && [ "$TEXT_PLAN_E" = 1 ] \
  || { echo "FAIL: IME guard run did not pass" >&2; exit 6; }
[ "$RC_F1" = 0 ] && [ "$RC_F2" = 0 ] && [ "$F_FORWARD_LINE" = 1 ] \
  && [ "$F_TOGGLE_RECEIVED" = 1 ] && [ "$F_TOKEN_FORWARD" = 1 ] \
  && [ "$RC_F3" = 0 ] && [ "$BINDINGS_DOC" = yes ] \
  || { echo "FAIL: T3.3 singleton toggle run did not pass" >&2; exit 7; }
[ "$G_STALE_RECOVERED" = 1 ] && [ "$RC_G2" = 0 ] && [ "$RC_G3" = 0 ] \
  && [ "$TOKEN_CONSISTENT" = 1 ] \
  || { echo "FAIL: T3.3 crash self-heal / token evidence run did not pass" >&2; exit 8; }
[ "$RC_H1" = 0 ] && [ "$H_TERM_ARGV" = 1 ] && [ "$H_TERM_ENV_CONSISTENT" = 1 ] \
  && [ "$H_TERM_ABSENT_LOG" = 1 ] \
  || { echo "FAIL: T3.4 terminal adapter run did not pass" >&2; exit 9; }
{ [ "$H_BUS_NAME" = 1 ] || [ "$H_BUS_NAME" = NA ]; } \
  && { [ "$H_BUS_FEATURE_DEGRADED" = 1 ] || [ "$H_BUS_FEATURE_DEGRADED" = NA ]; } \
  && { [ "$H_BUS_NOADDR" = 1 ] || [ "$H_BUS_NOADDR" = NA ]; } \
  || { echo "FAIL: T3.4 D-Bus name wrapper branches did not pass" >&2; exit 10; }
{ [ "$I_ACTIVATE_NOTOKEN" = 1 ] || [ "$I_ACTIVATE_NOTOKEN" = NA ]; }   && { [ "$I_ACTIVATE_TOKEN" = 1 ] || [ "$I_ACTIVATE_TOKEN" = NA ]; }   && { [ "$I_ACTIVATE_TIMEOUT" = 1 ] || [ "$I_ACTIVATE_TIMEOUT" = NA ]; }   && [ "$I_FEATURE_SKIPPED" = 1 ]   || { echo "FAIL: T3.6 D-Bus activation branches did not pass" >&2; exit 11; }
echo "PASS"
