#!/usr/bin/env bash
# T5.1 verification: runtime config wiring in a real sway headless
# session. Per state, m0-panel must load $XDG_CONFIG_HOME/m0/config.toml
# (or fall back to the dark defaults) and paint the matching theme:
#
#   light   valid light-theme config -> CONFIG_LOADED + light strip pixels
#   corrupt broken TOML              -> CONFIG_FALLBACK kind=parse, dark
#                                       defaults, panel stays alive
#   future  schema_version = 99      -> CONFIG_FALLBACK kind=future, dark
#                                       defaults, file left untouched
#   clock12 v1 file (hour12 + legacy -> migrated to schema v2 in-process:
#           animation.duration_ms)      CONFIG_LOADED (no fallback), 12h
#                                       clock ink in the right-hand zone
#   live-theme dark config at start, -> a light document swapped in
#           then a cp+mv light swap     atomically mid-session: CONFIG_
#           (the settings save shape)   RELOADED theme=light within 3s,
#                                       light pixels on the next shot,
#                                       REDUCED_MOTION exactly once
#
# Usage: scripts/sway-headless-m3.sh <panel-bin> <outdir> <state>
#   state ∈ {light, corrupt, future, clock12, live-theme, all}
# Requires sway, swaymsg, grim, python3 with PIL; root runs as m0run
# (same conventions as sway-headless-panel.sh / m2-harness-lib.sh).
set -euo pipefail

BIN=${1:?usage: sway-headless-m3.sh <panel-bin> <outdir> <state>}
OUTDIR=${2:?outdir}
STATE=${3:?state: light|corrupt|future|all}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")

# Single source of truth for the bar height (also the fallback height in
# main.rs): extract PANEL_HEIGHT from the panel source, m2-style.
SRC_MAIN="$(dirname "$0")/../crates/m0-panel/src/main.rs"
PANEL_H=$(sed -n 's/^const PANEL_HEIGHT: u32 = \([0-9][0-9]*\);$/\1/p' "$SRC_MAIN" | head -1)
[ -n "$PANEL_H" ] || { echo "cannot extract PANEL_HEIGHT from $SRC_MAIN" >&2; exit 1; }

# Shared harness helpers (log waits, screenshots).
# shellcheck source=scripts/m2-harness-lib.sh
. "$(dirname "$(readlink -f "$0")")/m2-harness-lib.sh"

FAIL=0

# ---------------------------------------------------------------- state ---
run_state() { # run_state <light|corrupt|future|clock12|live-theme>
  local state=$1
  local run=/tmp/m3-harness-$$-$state
  mkdir -p "$run/xdg" "$run/cfg/m0"
  chmod 700 "$run/xdg"
  cp "$BIN" "$run/panel"

  # Per-run XDG_CONFIG_HOME so the panel resolves exactly this file.
  local xdg="$run/xdg" cfg_home="$run/cfg" cfg_file="$run/cfg/m0/config.toml"
  case "$state" in
    light)   printf 'schema_version = 1\n[appearance]\ntheme = "light"\n' > "$cfg_file" ;;
    corrupt) printf 'schema_version = 1\n[appearance\ntheme = ' > "$cfg_file" ;;
    future)  printf 'schema_version = 99\n[panel]\nheight_px = 42\n' > "$cfg_file" ;;
    # Deliberately a v1 document: the panel must exercise the T5.2
    # migration (duration_ms rename + [clock] section) on the way in.
    clock12) printf 'schema_version = 1\n[clock]\nhour12 = true\n[animation]\nenable_animations = true\nduration_ms = 250\n' > "$cfg_file" ;;
    # T5.5 live apply: start dark with animations off (REDUCED_MOTION=on
    # fires exactly once, at startup), then swap in a light document
    # atomically once the panel is up — same cp+mv shape as a settings
    # save — and demand CONFIG_RELOADED theme=light + light pixels.
    # Both documents are written by m0-settings --save-once itself: the
    # v2 loader is strict, and the swap file being byte-shaped like a
    # real save is the point of the state.
    live-theme)
      local set_bin; set_bin="$(dirname "$BIN")/m0-settings"
      [ -x "$set_bin" ] || { echo "missing $set_bin (build it next to the panel)" >&2; exit 1; }
      "$set_bin" --save-once --config "$cfg_file" --set theme=dark --set animations=0 >/dev/null
      "$set_bin" --save-once --config "$run/light.toml" --set theme=light --set animations=0 >/dev/null
      ;;
  esac
  # Read-only protection evidence: hash before the panel ever opens it.
  local sha_before=""
  [ "$state" = future ] && sha_before=$(sha256sum "$cfg_file" | cut -d' ' -f1)

  cat > "$run/config" <<CFG
output HEADLESS-1 mode 1280x800
CFG

  local sock="$xdg/sway-ipc.sock" display="m0-sway-$$-$state"
  if [ "$(id -u)" -eq 0 ]; then
    id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
    chown -R m0run:m0run "$run" "$OUTDIR"
    as_user() {
      runuser -u m0run -- env \
        XDG_RUNTIME_DIR="$xdg" \
        XDG_CONFIG_HOME="$cfg_home" \
        WLR_BACKENDS=headless \
        WLR_LIBINPUT_NO_DEVICES=1 \
        WLR_RENDERER=pixman \
        SWAYSOCK="$sock" \
        WAYLAND_DISPLAY="${WL_SOCK:-$display}" \
        "$@"
    }
  else
    as_user() {
      env \
        XDG_RUNTIME_DIR="$xdg" \
        XDG_CONFIG_HOME="$cfg_home" \
        WLR_BACKENDS=headless \
        WLR_LIBINPUT_NO_DEVICES=1 \
        WLR_RENDERER=pixman \
        SWAYSOCK="$sock" \
        WAYLAND_DISPLAY="${WL_SOCK:-$display}" \
        "$@"
    }
  fi

  local panel_pid=0 sway_pid=0
  cleanup_state() {
    kill "$panel_pid" 2>/dev/null || true
    as_user swaymsg -q exit 2>/dev/null || true
    sleep 1
    rm -rf "$run"
  }

  as_user sway --unsupported-gpu -c "$run/config" >"$OUTDIR/sway-$state.log" 2>&1 &
  sway_pid=$!
  local i
  for i in $(seq 1 150); do [ -S "$sock" ] && break; sleep 0.1; done
  if [ ! -S "$sock" ]; then
    echo "state=$state verdict=fail reason=no-sway-socket" | tee -a "$OUTDIR/summary.txt"
    cleanup_state; FAIL=1; return
  fi
  WL_SOCK=$(ls "$xdg" | grep -m1 '^wayland-' || true)
  if [ -z "$WL_SOCK" ]; then
    echo "state=$state verdict=fail reason=no-wayland-socket" | tee -a "$OUTDIR/summary.txt"
    cleanup_state; FAIL=1; return
  fi

  as_user "$run/panel" >"$OUTDIR/panel-$state.log" 2>&1 &
  panel_pid=$!

  # Wait for the state's startup token before anything else.
  local want_token token_ok=no
  case "$state" in
    light)   want_token="CONFIG_LOADED" ;;
    corrupt) want_token="CONFIG_FALLBACK kind=parse" ;;
    future)  want_token="CONFIG_FALLBACK kind=future" ;;
    clock12) want_token="CONFIG_LOADED" ;;
    live-theme) want_token="CONFIG_LOADED" ;;
  esac
  if wait_log "$want_token" "$OUTDIR/panel-$state.log" 60; then token_ok=yes; fi

  # live-theme: once startup settles, swap in the light document exactly
  # the way settings saves (cp sibling + atomic mv over the path) and
  # demand a CONFIG_RELOADED within ~3 s.
  local reload_ok=n/a
  if [ "$state" = live-theme ]; then
    sleep 1
    as_user cp "$run/light.toml" "$cfg_home/m0/.config.toml.harness"
    as_user mv "$cfg_home/m0/.config.toml.harness" "$cfg_file"
    reload_ok=no
    if wait_log "CONFIG_RELOADED theme=light" "$OUTDIR/panel-$state.log" 12; then
      reload_ok=yes
    fi
  fi

  # clock12 must render from the migrated file, never the fallback path.
  local fallback=no
  if [ "$state" = clock12 ] && grep -q "CONFIG_FALLBACK" "$OUTDIR/panel-$state.log"; then
    fallback=yes
    FAIL=1
  fi

  # Let the bar map and paint a few frames, then screenshot.
  sleep 2
  local shot=no
  as_user grim -o HEADLESS-1 "$OUTDIR/$state.png" 2>>"$OUTDIR/sway-$state.log" && shot=yes

  # Alive >= 1.5s after the token (corrupt config must not crash us).
  sleep 1.5
  local alive=no
  kill -0 "$panel_pid" 2>/dev/null && alive=yes

  local audit="audit=skipped" readonly_note=""
  if [ "$shot" = yes ]; then
    audit=$(python3 - "$OUTDIR/$state.png" "$state" "$PANEL_H" <<'PY'
import sys
from PIL import Image
png, state, panel_h = sys.argv[1], sys.argv[2], int(sys.argv[3])
im = Image.open(png).convert("RGB")
w, h = im.size
light_bg, dark_bg, accent = (245, 246, 248), (22, 24, 29), (54, 104, 158)
def near(c, ref, tol):
    return all(abs(a - b) <= tol for a, b in zip(c, ref))
# The strip the bar occupies (top PANEL_H rows; the fallback/top-bar
# geometry every state here uses).
strip = [(x, y) for y in range(0, min(panel_h, h)) for x in range(0, w, 2)]
# tol 10 per the acceptance spec for the dominant background...
light_n = sum(1 for x, y in strip if near(im.getpixel((x, y)), light_bg, 10))
# ...but the light theme's text ink (29,33,38) itself sits within tol 10
# of the dark bg, so the "no dark strip" check uses tol 6: an unthemed
# bar paints exact (22,24,29) and is still caught wholesale.
dark_n = sum(1 for x, y in strip if near(im.getpixel((x, y)), dark_bg, 6))
dark_wide = sum(1 for x, y in strip if near(im.getpixel((x, y)), dark_bg, 10))
accent_row = sum(1 for x in range(0, w, 2)
                 if near(im.getpixel((x, panel_h - 2)), accent, 10))
if state == "light" or state == "live-theme":
    checks = {"light_px": light_n > 1000, "no_dark_strip": dark_n < 25,
              "accent_row": accent_row > 200}
    extra = f"light_px={light_n},dark_px={dark_n},accent_px={accent_row}"
elif state == "clock12":
    # The migrated [clock] hour12=true renders the right-hand clock in
    # dim ink; the theme defaults stay dark (no [appearance] in the file).
    dim = (140, 145, 155)
    clock_ink = sum(1 for y in range(0, panel_h - 4)
                    for x in range(w - 160, w - 2)
                    if near(im.getpixel((x, y)), dim, 10))
    checks = {"dark_px": dark_wide > 1000, "no_light_strip": light_n < 25,
              "clock_ink": clock_ink > 0}
    extra = f"dark_px={dark_wide},light_px={light_n},clock_ink={clock_ink}"
else:
    checks = {"dark_px": dark_wide > 1000, "no_light_strip": light_n < 25}
    extra = f"dark_px={dark_wide},light_px={light_n}"
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":" + extra + "," + ",".join(f"{k}={v}" for k, v in checks.items()))
PY
    )
  fi

  # Future files are read-only: the panel must not rewrite what it
  # cannot understand.
  if [ "$state" = future ]; then
    local sha_after
    sha_after=$(sha256sum "$cfg_file" | cut -d' ' -f1)
    if [ "$sha_before" = "$sha_after" ]; then
      readonly_note=" readonly=ok"
    else
      readonly_note=" readonly=CHANGED"
      FAIL=1
    fi
  fi

  # live-theme side tokens: REDUCED_MOTION fires once (startup, the
  # dark file has animations off; the light file keeps them off, so the
  # reload must not re-emit it) and the reload must not degrade.
  local motion_note="" reload_err=""
  if [ "$state" = live-theme ]; then
    local motion_n
    motion_n=$(grep -c "REDUCED_MOTION" "$OUTDIR/panel-$state.log" 2>/dev/null || true)
    [ "${motion_n:-0}" -eq 1 ] || motion_note=" motion_count=${motion_n:-0}"
    grep -q "CONFIG_RELOAD_ERR" "$OUTDIR/panel-$state.log" 2>/dev/null && reload_err=" reload_err=yes"
  fi

  local verdict=fail why=""
  if [ "$token_ok" != yes ]; then
    why=" token=missing"
  elif [ "$fallback" = yes ]; then
    why=" fallback=yes"
  elif [ "$reload_ok" = no ]; then
    why=" reload=missing"
  elif [ "$alive" != yes ]; then
    why=" alive=no"
  elif [ "$shot" != yes ]; then
    why=" shot=missing"
  else
    verdict=${audit%%:*}
  fi
  [ -z "$motion_note$reload_err" ] || { verdict=fail; why="$why$motion_note$reload_err"; }
  [ "$verdict" = pass ] || FAIL=1
  echo "state=$state verdict=$verdict token=$token_ok alive=$alive reload=$reload_ok${why} ${audit#*:}$readonly_note" \
    | tee -a "$OUTDIR/summary.txt"

  cleanup_state
}

case "$STATE" in
  light|corrupt|future|clock12|live-theme) run_state "$STATE" ;;
  all) for s in light corrupt future clock12 live-theme; do run_state "$s"; done ;;
  *) echo "unknown state '$STATE' (light|corrupt|future|clock12|live-theme|all)" >&2; exit 2 ;;
esac

if [ "$FAIL" -ne 0 ]; then
  echo "M3-HARNESS FAIL (see $OUTDIR/summary.txt)" >&2
  exit 1
fi
echo "M3-HARNESS PASS"
