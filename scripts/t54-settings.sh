#!/usr/bin/env bash
# T5.4 verification: the m0-settings window inside a real headless sway
# session (same conventions as sway-headless-m3.sh / m2-harness-lib.sh).
#
#   singleton  first instance claims org.m0.Settings; a second instance
#              logs SETTINGS_SINGLETON_EXIT and exits 0 while the owner
#              keeps running; with no session bus the singleton degrades
#              and the window still opens.
#   keys       --inject-keys Down,Down,Enter,0.3,Escape drives the pure
#              reducer through the real compositor: ordered SETTINGS_
#              FOCUS/EDIT tokens, SETTINGS_QUIT, exit code 0.
#   i18n       M0_LANG=en vs M0_LANG=zh-CN screenshots: both languages
#              paint window ink (PIL), the frames differ (the labels are
#              localized, not tofu-duplicated) and zh ink clears a CJK
#              density floor.
#   save       a pre-written schema-v2 config (theme=light, panel
#              height 60) is edited via injected keys only (Enter on the
#              theme row -> dark, 5x Down to Save, Enter, Escape): the
#              app then re-loads the saved file through config-core
#              (CONFIG_LOADED theme=dark), and anchored greps confirm
#              schema_version 2 plus the untouched height/modules.
#
# usage: scripts/t54-settings.sh <binary> <outdir> [stage]
#   stage ∈ {singleton,keys,i18n,save,all} (default all)
# Requires sway, swaymsg, grim, python3 with PIL; root runs everything
# as the unprivileged m0run user, an unprivileged CI runner as itself
# (headless-session.sh convention; only hs_kill_tree is sourced from it).
set -euo pipefail

BIN=${1:?usage: t54-settings.sh <binary> <outdir> [singleton|keys|i18n|save|all]}
OUTDIR=${2:?outdir}
STAGE=${3:-all}
BIN=$(readlink -f "$BIN")
mkdir -p "$OUTDIR"
OUTDIR=$(readlink -f "$OUTDIR")

[ -x "$BIN" ] || { echo "missing binary $BIN" >&2; exit 1; }
# shellcheck source=scripts/headless-session.sh
. "$(dirname "$(readlink -f "$0")")/headless-session.sh"

RESULTS=()

# --------------------------------------------------------------- session ---
# One fresh sway + dbus-run-session per stage (m3 run_state convention):
# a run dir with private XDG_RUNTIME_DIR + XDG_CONFIG_HOME, a headless
# output and the settings window floating so the audit region is the
# centered 480x420 rect.
setup_session() { # setup_session <name>
  RUN=/tmp/t54-harness-$$-$1
  rm -rf "$RUN"
  mkdir -p "$RUN/xdg" "$RUN/cfg"
  chmod 700 "$RUN/xdg"
  cp "$BIN" "$RUN/m0-settings"
  cat > "$RUN/config" <<'CFG'
output HEADLESS-1 mode 1280x800
for_window [app_id="m0-settings"] floating enable
CFG
  if [ "$(id -u)" -eq 0 ]; then
    id m0run >/dev/null 2>&1 || useradd -m -s /usr/sbin/nologin m0run
    chown -R m0run:m0run "$RUN" "$OUTDIR"
    RU=(runuser -u m0run --)
  else
    RU=() # unprivileged already (CI runner): same session env, current user
  fi
  XDG="$RUN/xdg"
  SOCK="$XDG/sway-ipc.sock"
  WL_SOCK=""
  DBUS_ADDR=""
  as_user() {
    "${RU[@]}" env \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" WAYLAND_DISPLAY="$WL_SOCK" \
      DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" \
      "$@"
  }
  # Like as_user but with the session bus variable unset entirely (the
  # no-session-bus degrade probe must not see the real bus).
  as_user_nodbus() {
    "${RU[@]}" env -u DBUS_SESSION_BUS_ADDRESS \
      XDG_RUNTIME_DIR="$XDG" \
      WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
      SWAYSOCK="$SOCK" WAYLAND_DISPLAY="$WL_SOCK" \
      "$@"
  }
  as_user dbus-run-session -- bash -c \
    'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$1"; sleep 600' _ "$RUN/bus.addr" &
  BUS_PID=$!
  for _ in $(seq 1 60); do [ -s "$RUN/bus.addr" ] && break; sleep 0.25; done
  DBUS_ADDR=$(cat "$RUN/bus.addr")
  as_user sway --unsupported-gpu -c "$RUN/config" >"$OUTDIR/$1-sway.log" 2>&1 &
  SWAY_PID=$!
  for _ in $(seq 1 150); do [ -S "$SOCK" ] && break; sleep 0.1; done
  [ -S "$SOCK" ] || { echo "sway socket never appeared" >&2; return 1; }
  for _ in $(seq 1 50); do WL_SOCK=$(ls "$XDG" | grep -m1 '^wayland-' || true); [ -n "$WL_SOCK" ] && break; sleep 0.1; done
  [ -n "$WL_SOCK" ] || { echo "no wayland socket in $XDG" >&2; return 1; }
}

teardown_session() {
  # Tree kill: the bus wrapper's dbus-daemon and `sleep 600` must not
  # outlive the stage (see hs_kill_tree).
  [ -n "${SWAY_PID:-}" ] && hs_kill_tree "$SWAY_PID" || true
  [ -n "${BUS_PID:-}" ] && hs_kill_tree "$BUS_PID" || true
  if [ "$(id -u)" -eq 0 ]; then
    pkill -9 -u m0run -f 'm0-settings' 2>/dev/null || true
    pkill -9 -u m0run sway 2>/dev/null || true
    pkill -9 -u m0run dbus 2>/dev/null || true
    pkill -9 -u m0run sleep 2>/dev/null || true
  fi
  sleep 0.3
}
trap teardown_session EXIT

wait_token() { # wait_token <pattern> <file> [tries]
  local pat=$1 file=$2 tries=${3:-80}
  for _ in $(seq 1 "$tries"); do
    grep -q -F "$pat" "$file" 2>/dev/null && return 0
    sleep 0.25
  done
  return 1
}

# Ordered-token gate: each argument must appear strictly after the
# previous one (line-number comparison on the app log).
tokens_in_order() { # tokens_in_order <log> <token>...
  local log=$1 last=0 line
  shift
  for tok in "$@"; do
    line=$(grep -n -F -- "$tok" "$log" 2>/dev/null | head -1 | cut -d: -f1)
    [ -n "$line" ] || return 1
    [ "$line" -gt "$last" ] || return 1
    last=$line
  done
  return 0
}

record() { # record <stage> <verdict> [detail]
  RESULTS+=("$1=$2${3:+ ($3)}")
  echo "STAGE $1: $2${3:+ — $3}" | tee -a "$OUTDIR/summary.txt"
}

# Bounded wait for a background app: sets WAIT_RC to its exit status, or
# returns 1 after <seconds> (then kills it) so a wedged window can never
# hang the harness.
wait_exit() { # wait_exit <pid> <seconds>
  local pid=$1 secs=$2 i
  for ((i = 0; i < secs * 4; i++)); do
    if ! kill -0 "$pid" 2>/dev/null; then
      WAIT_RC=0
      wait "$pid" || WAIT_RC=$?
      return 0
    fi
    sleep 0.25
  done
  hs_kill_tree "$pid"
  sleep 0.5
  hs_kill_tree "$pid" KILL
  wait "$pid" 2>/dev/null || true
  WAIT_RC=-1
  return 1
}

# ------------------------------------------------------------- singleton ---
stage_singleton() {
  local name=singleton
  setup_session "$name"
  local log="$OUTDIR/$name.log"
  # Owner: stays alive (no injection), maps its window.
  as_user "$RUN/m0-settings" >"$log" 2>&1 &
  local owner=$!
  wait_token "SETTINGS_SINGLETON_OWNER" "$log" || { hs_kill_tree "$owner"; record "$name" fail "owner never claimed"; return; }
  wait_token "SETTINGS_READY" "$log" || { hs_kill_tree "$owner"; record "$name" fail "owner never mapped"; return; }
  # Challenger: must exit 0 by itself (bounded: a broken singleton that
  # opens a second window would otherwise hang the stage), owner untouched.
  local log2="$OUTDIR/$name-second.log" second_rc=0
  as_user "$RUN/m0-settings" >"$log2" 2>&1 &
  local second=$!
  if wait_exit "$second" 25; then second_rc=$WAIT_RC; else second_rc=-1; fi
  local ok=yes
  grep -q -F "SETTINGS_SINGLETON_EXIT name=org.m0.Settings" "$log2" || ok="no EXIT token"
  [ "$second_rc" -eq 0 ] || ok="second rc=$second_rc"
  kill -0 "$owner" 2>/dev/null || ok="owner died"
  # Degrade probe: no session bus variable at all — the window must
  # still open (singleton unenforced, never a hard failure).
  local log3="$OUTDIR/$name-nodbus.log"
  as_user_nodbus "$RUN/m0-settings" >"$log3" 2>&1 &
  local probe=$!
  local ok3
  if wait_token "SETTINGS_SINGLETON_DEGRADED name=org.m0.Settings reason=no-session-bus" "$log3" 40 \
     && wait_token "SETTINGS_READY" "$log3"; then ok3=yes; else ok3="no degrade/map"; fi
  hs_kill_tree "$probe"
  hs_kill_tree "$owner"
  wait "$owner" 2>/dev/null || true
  teardown_session
  if [ "$ok" = yes ] && [ "$ok3" = yes ]; then
    record "$name" pass "owner lived, second exited 0, nodbus degraded+mapped"
  else
    record "$name" fail "claim=$ok probe=$ok3"
  fi
}

# ------------------------------------------------------------------ keys ---
stage_keys() {
  local name=keys
  setup_session "$name"
  local log="$OUTDIR/$name.log"
  # Down,Enter,Down: theme(0) -> blur(1, toggle on->off) -> opacity(2);
  # 0.3s pause proves bare fractional sleeps; Escape quits the process.
  XDG_CONFIG_HOME="$RUN/cfg" M0_FONT_SYNC=off M0_LANG=en as_user "$RUN/m0-settings" \
    --inject-keys "Down,Enter,Down,0.3,Escape" >"$log" 2>&1 &
  local pid=$!
  local rc=0
  if wait_exit "$pid" 60; then rc=$WAIT_RC; else rc=-1; fi
  local ok=yes
  tokens_in_order "$log" \
    "SETTINGS_START lang=en" \
    "SETTINGS_READY" \
    "SETTINGS_FOCUS row=1" \
    "SETTINGS_EDIT row=blur value=off" \
    "SETTINGS_FOCUS row=2" \
    "SETTINGS_QUIT" || ok="token order"
  [ "$rc" -eq 0 ] || ok="rc=$rc"
  # Focus must not leak past the walked rows.
  grep -q -F "SETTINGS_FOCUS row=3" "$log" && ok="unexpected row=3"
  teardown_session
  if [ "$ok" = yes ]; then record "$name" pass "ordered tokens, rc=0"
  else record "$name" fail "$ok"; fi
}

# ----------------------------------------------------------------- i18n ---
stage_i18n() {
  local name=i18n
  setup_session "$name"
  local ok=yes detail=""
  local lang runlog pid
  for lang in en zh-CN; do
    runlog="$OUTDIR/$name-$lang.log"
    # Escape lands 4s after the first frame: time for READY + shot.
    M0_LANG=$lang as_user "$RUN/m0-settings" --inject-delay-ms 4000 \
      --inject-keys "Escape" >"$runlog" 2>&1 &
    pid=$!
    wait_token "SETTINGS_READY" "$runlog" || { ok="no READY ($lang)"; break; }
    sleep 1.2
    as_user grim -o HEADLESS-1 "$OUTDIR/settings-$lang.png" >>"$OUTDIR/$name-sway.log" 2>&1 || ok="grim ($lang)"
    if ! wait_exit "$pid" 30; then ok="timeout ($lang)"; break; fi
    [ "$WAIT_RC" -eq 0 ] || { ok="rc=$WAIT_RC ($lang)"; break; }
  done
  teardown_session
  [ "$ok" = yes ] || { record "$name" fail "$ok"; return; }
  grep -q -F "SETTINGS_START lang=en fonts=" "$OUTDIR/$name-en.log" || ok="en START"
  grep -q -F "SETTINGS_START lang=zh-cn fonts=" "$OUTDIR/$name-zh-CN.log" || ok="zh START"
  [ "$ok" = yes ] || { record "$name" fail "$ok"; return; }
  detail=$(python3 - "$OUTDIR/settings-en.png" "$OUTDIR/settings-zh-CN.png" <<'PY'
import sys
from PIL import Image
en, zh = (Image.open(p).convert("RGB") for p in sys.argv[1:3])
w, h = en.size
# Floating window: centered glass card on the 1280x800 headless output.
x0, y0 = w // 2 - 260, h // 2 - 240
x1, y1 = x0 + 520, y0 + 480
text, dim = (242, 245, 250), (165, 177, 198)
def near(c, ref, tol=36):
    return all(abs(a - b) <= tol for a, b in zip(c, ref))
def is_accent(c):
    r, g, b = c
    return b > r + 40 and b > 120
def is_dark_glass(c):
    r, g, b = c
    return r < 54 and g < 60 and b < 74 and b >= r
def census(im):
    ink = header = acc = fill = 0
    for y in range(y0, y1):
        for x in range(x0, x1, 2):
            c = im.getpixel((x, y))
            if near(c, text) or near(c, dim):
                ink += 1
                if y < y0 + 64:
                    header += 1
            elif is_accent(c):
                acc += 1
            elif is_dark_glass(c):
                fill += 1
    return ink, header, acc, fill
ein, eh, eacc, efill = census(en)
zin, zh_, zacc, zfill = census(zh)
diff = sum(
    1
    for y in range(y0, y1, 2)
    for x in range(x0, x1, 2)
    if en.getpixel((x, y)) != zh.getpixel((x, y))
)
checks = {
    "en_ink": ein > 200,       # labels + values drawn
    "en_header": eh > 20,      # the Settings title line
    "en_focus": eacc > 10,     # focus bar on row 0
    "en_window": efill > 5000, # background card actually mapped
    "zh_ink": zin > 150,       # CJK strokes are dense
    "zh_header": zh_ > 20,
    "localized": diff > 200,   # en/zh frames are not the same picture
}
verdict = "pass" if all(checks.values()) else "fail"
print(verdict + ":"
      + ",".join(f"{k}={'ok' if v else 'BAD'}" for k, v in checks.items())
      + f",en_ink_px={ein},zh_ink_px={zin},diff_px={diff}")
PY
  )
  case "$detail" in
    pass:*) record "$name" pass "$detail" ;;
    *) record "$name" fail "$detail" ;;
  esac
}

# ----------------------------------------------------------------- save ---
stage_save() {
  local name=save
  setup_session "$name"
  local log="$OUTDIR/$name.log"
  local cfg_home="$RUN/cfg"
  local cfg_file="$cfg_home/m0/config.toml"
  mkdir -p "$cfg_home/m0"
  # Light theme + a non-default panel height: the height row is never
  # touched by the injected keys, so 60 surviving the save proves the
  # untouched sections round-trip. PanelConfig's fields are all
  # serde-required (no section defaults), so the fixture carries the
  # complete [panel] table.
  cat > "$cfg_file" <<'TOML'
schema_version = 2

[appearance]
theme = "light"

[panel]
position = "top"
height_px = 60
modules = ["clock"]
TOML
  [ "$(id -u)" -eq 0 ] && chown -R m0run:m0run "$RUN" || true
  # Enter (theme light->dark), 17x Down (Save row=17), Enter, Escape.
  XDG_CONFIG_HOME="$cfg_home" M0_FONT_SYNC=off M0_LANG=en as_user "$RUN/m0-settings" \
    --inject-keys "Enter,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Down,Enter,Escape" >"$log" 2>&1 &
  local pid=$!
  local rc=0
  if wait_exit "$pid" 60; then rc=$WAIT_RC; else rc=-1; fi
  local ok=yes
  grep -q -F "CONFIG_LOADED path=$cfg_file theme=light" "$log" || ok="CONFIG_LOADED"
  tokens_in_order "$log" \
    "SETTINGS_EDIT row=theme value=dark" \
    "SETTINGS_FOCUS row=17" \
    "SETTINGS_SAVED" \
    "SETTINGS_SAVE_OK path=$cfg_file" \
    "SETTINGS_QUIT" || ok="save token order"
  [ "$rc" -eq 0 ] || ok="rc=$rc"
  # Re-read the saved file through the app's own parser plus anchored greps
  # confirming v2->v3 migration kept the untouched panel fields intact.
  local vlog="$OUTDIR/$name-reload.log" vrc=0
  if [ "$ok" = yes ]; then
    M0_CONFIG="$cfg_file" M0_FONT_SYNC=off M0_LANG=en as_user "$RUN/m0-settings" \
      --inject-keys "Escape" --inject-delay-ms 300 >"$vlog" 2>&1 &
    local vpid=$!
    if ! wait_exit "$vpid" 30; then vrc=-1; fi
    grep -q -F "CONFIG_LOADED path=$cfg_file theme=dark" "$vlog" || ok="reload parse/theme"
    grep -q -E '^schema_version = 3$' "$cfg_file" || ok="schema_version"
    grep -q -E '^height_px = 60$' "$cfg_file" || ok="height_px kept"
    grep -q -E '^modules = \["clock"\]$' "$cfg_file" || ok="modules kept"
  fi
  teardown_session
  [ "$ok" = yes ] || { record "$name" fail "$ok"; return; }
  record "$name" pass "theme light->dark saved, schema v3, height+modules kept, reload parses"
}

# ------------------------------------------------------------------ main ---
case "$STAGE" in
  singleton) stage_singleton ;;
  keys)      stage_keys ;;
  i18n)      stage_i18n ;;
  save)      stage_save ;;
  all)       stage_singleton; stage_keys; stage_i18n; stage_save ;;
  *) echo "unknown stage '$STAGE'" >&2; exit 1 ;;
esac

{
  echo "binary=$BIN"
  for r in "${RESULTS[@]}"; do echo "T54 $r"; done
  if grep -q "=fail" <(printf '%s\n' "${RESULTS[@]}"); then
    echo "T54-HARNESS FAIL"
  else
    echo "T54-HARNESS PASS"
  fi
} | tee "$OUTDIR/verdict.txt"

grep -q -F "T54-HARNESS PASS" "$OUTDIR/verdict.txt"
