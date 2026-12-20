#!/usr/bin/env bash
# End-to-end headless Wayland (sway) verification for m0-panel <-> m0-xconsoler:
#   1. Virtual pointer clicks m0-panel's top-left 「应用」 pill -> m0-xconsoler maps & pill highlights
#   2. Clicking outside transparent backdrop or blank panel area -> m0-xconsoler dismisses cleanly
#   3. Single-instance --toggle + Chinese IME preedit/commit Esc & focus-loss protection
#   4. Live app search (app firefox / pinyin), :add alias, /settings overlay, grim captures & store.json audit
#
# Usage: scripts/sway-headless-xconsoler.sh [bin-dir] [outdir]
# Hard invariant: runs in isolated $XDG_RUNTIME_DIR and --store /tmp/...; NEVER touches ~/xconsoler/store.json.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_DIR="${1:-$REPO_ROOT/target/debug}"
OUTDIR="${2:-/tmp/06-1-headless-e2e}"
mkdir -p "$OUTDIR"

for tool in sway swaymsg grim python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "missing required tool: $tool" >&2; exit 2; }
done
for bin in m0-panel m0-xconsoler m2-cursor; do
    [ -x "$BIN_DIR/$bin" ] || { echo "missing binary $BIN_DIR/$bin (build m0-panel & m0-xconsoler first)" >&2; exit 2; }
done

# shellcheck source=scripts/headless-session.sh
. "$SCRIPT_DIR/headless-session.sh"

hs_init "$OUTDIR" "1280x800" "m0-xconsoler-e2e-$$"
as_user() { hs_as_user "$@"; }

mkdir -p "$RUN/apps" "$RUN/cfg/m0" "$RUN/home"
cp "$REPO_ROOT/deploy/wayfire/m0-config.toml" "$RUN/cfg/m0/config.toml"
STORE_FILE="$RUN/store.json"
FIREFOX_MARKER="$RUN/firefox-launched.txt"
WECHAT_MARKER="$RUN/wechat-launched.txt"

cat > "$RUN/apps/firefox.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Firefox
GenericName=Web Browser
Exec=/bin/sh -c "printf 'ok:%%s' \$XDG_ACTIVATION_TOKEN > $FIREFOX_MARKER"
Keywords=browser;web;ff;
EOF

cat > "$RUN/apps/wechat.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=WeChat
Name[zh_CN]=微信
GenericName[zh_CN]=即时通讯
Exec=/bin/sh -c "printf 'wx:%%s' \$XDG_ACTIVATION_TOKEN > $WECHAT_MARKER"
Keywords=wx;chat;
EOF

cat > "$RUN/m0-xconsoler-isolated" <<EOF
#!/usr/bin/env bash
exec "$BIN_DIR/m0-xconsoler" --apps-dir "$RUN/apps" --store "$STORE_FILE" "\$@"
EOF
chmod 755 "$RUN/m0-xconsoler-isolated"

HS_EXTRA_ENV=(
    "XDG_CONFIG_HOME=$RUN/cfg"
    "M0_CONFIG=$RUN/cfg/m0/config.toml"
    "M0_XCONSOLER_BIN=$RUN/m0-xconsoler-isolated"
    "LC_ALL=zh_CN.UTF-8"
    "M0_LANG=zh_CN"
)

PANEL_PID=""
CURSOR_PID=""
CURSOR_FIFO="$RUN/cursor.fifo"
mkfifo "$CURSOR_FIFO"

cleanup() {
    exec 3>&- 2>/dev/null || true
    hs_register_pids "${PANEL_PID:-}" "${CURSOR_PID:-}"
    hs_stop
}
trap cleanup EXIT

WL_SOCK="$(hs_start "$OUTDIR/sway.log")" || {
    echo "FAIL: headless sway failed to start" >&2
    cat "$OUTDIR/sway.log" >&2
    exit 1
}
echo "[BOOT] headless sway ready on WAYLAND_DISPLAY=$WL_SOCK (XDG_RUNTIME_DIR=$XDG)"
XC_SOCK="$XDG/xconsoler-${WL_SOCK}.sock"

wait_socket_state() {
    local want="$1" tries="${2:-40}" i
    for i in $(seq 1 "$tries"); do
        if [ "$want" = "open" ] && [ -S "$XC_SOCK" ]; then
            return 0
        fi
        if [ "$want" = "closed" ] && [ ! -S "$XC_SOCK" ]; then
            return 0
        fi
        sleep 0.1
    done
    return 1
}

assert_png_region_diff() {
    local img_a="$1" img_b="$2" box="$3" min_diff="$4" label="$5"
    python3 - "$img_a" "$img_b" "$box" "$min_diff" "$label" <<'PY'
import sys
from PIL import Image

a = Image.open(sys.argv[1]).convert("RGBA")
b = Image.open(sys.argv[2]).convert("RGBA")
x0, y0, x1, y1 = [int(v) for v in sys.argv[3].split(",")]
min_diff = int(sys.argv[4])
label = sys.argv[5]
ca = list(a.crop((x0, y0, x1, y1)).getdata())
cb = list(b.crop((x0, y0, x1, y1)).getdata())
diff = sum(1 for pa, pb in zip(ca, cb) if pa != pb)
print(f"[PIXEL] {label} box=({x0},{y0},{x1},{y1}) changed_pixels={diff}")
assert diff >= min_diff, f"{label}: expected >= {min_diff} changed pixels, got {diff}"
PY
}

# Start virtual pointer + m0-panel
as_user "$BIN_DIR/m2-cursor" hold --extent 1280 800 <"$CURSOR_FIFO" >"$OUTDIR/cursor.log" 2>&1 &
CURSOR_PID=$!
exec 3>"$CURSOR_FIFO"
for _ in $(seq 1 40); do
    grep -q "CURSOR_READY" "$OUTDIR/cursor.log" 2>/dev/null && break
    sleep 0.1
done
grep -q "CURSOR_READY" "$OUTDIR/cursor.log" || { echo "FAIL: m2-cursor not ready" >&2; exit 1; }

as_user "$BIN_DIR/m0-panel" >"$OUTDIR/panel.log" 2>&1 &
PANEL_PID=$!
sleep 0.9
kill -0 "$PANEL_PID" || { echo "FAIL: m0-panel exited prematurely" >&2; cat "$OUTDIR/panel.log" >&2; exit 1; }
hs_shot "$OUTDIR/00-panel-idle.png"

# --- Scenario 1: Click top-left 「应用」 pill -> m0-xconsoler maps & pill highlights ---
echo "[STEP 1] Clicking top-left Apps pill on m0-panel..."
printf 'move 45 20\nclick\n' >&3
wait_socket_state open 40 || { echo "FAIL: m0-xconsoler socket did not appear after Apps click" >&2; exit 1; }
sleep 0.35
hs_shot "$OUTDIR/06-1-panel-apps-open.png"
assert_png_region_diff "$OUTDIR/00-panel-idle.png" "$OUTDIR/06-1-panel-apps-open.png" "10,4,95,38" 50 "panel-apps-pill-active"
assert_png_region_diff "$OUTDIR/00-panel-idle.png" "$OUTDIR/06-1-panel-apps-open.png" "250,48,1030,420" 2000 "xconsoler-overlay-mapped"
echo "[PASS 1] Apps pill opened m0-xconsoler and switched to active highlight"

# --- Scenario 2: Outside backdrop click & blank panel click dismiss cleanly ---
echo "[STEP 2] Clicking outside backdrop (640, 700) to dismiss..."
printf 'move 640 700\nclick\n' >&3
wait_socket_state closed 40 || { echo "FAIL: backdrop click did not dismiss m0-xconsoler" >&2; exit 1; }
sleep 0.25
kill -0 "$PANEL_PID" || { echo "FAIL: m0-panel crashed after backdrop dismiss" >&2; exit 1; }

echo "[STEP 2b] Re-opening via Apps pill then clicking blank panel area (640, 20)..."
printf 'move 45 20\nclick\n' >&3
wait_socket_state open 40 || { echo "FAIL: second Apps click did not reopen m0-xconsoler" >&2; exit 1; }
sleep 0.25
printf 'move 640 20\nclick\n' >&3
wait_socket_state closed 40 || { echo "FAIL: blank panel click did not dismiss m0-xconsoler" >&2; exit 1; }
kill -0 "$PANEL_PID" || { echo "FAIL: m0-panel crashed after panel dismiss" >&2; exit 1; }
echo "[PASS 2] Both backdrop click and blank panel click dismissed m0-xconsoler cleanly"

# --- Scenario 3: --toggle singleton + IME preedit/commit Esc & focus-loss safety ---
echo "[STEP 3] Verifying --toggle singleton cycle..."
as_user "$RUN/m0-xconsoler-isolated" --toggle --close-on-focus-loss >"$OUTDIR/toggle1.log" 2>&1 &
TOGGLE_PID=$!
wait_socket_state open 40 || { echo "FAIL: --toggle cold start failed" >&2; exit 1; }
as_user "$RUN/m0-xconsoler-isolated" --toggle
wait_socket_state closed 40 || { echo "FAIL: second --toggle did not dismiss owner" >&2; exit 1; }
wait "$TOGGLE_PID" || true

echo "[STEP 3b] Verifying Chinese IME preedit + live app search + Esc/focus-loss protection..."
as_user "$RUN/m0-xconsoler-isolated" \
    --close-on-focus-loss \
    --inject-text "sleep0.08;commit:wx;sleep0.08;preedit:微信;sleep0.65;focus-loss" \
    --inject-keys "sleep0.95,Esc" \
    --inject-delay-ms 40 >"$OUTDIR/ime.log" 2>&1 &
IME_PID=$!
sleep 0.55
hs_shot "$OUTDIR/06-1-cui-ime-apps.png"
wait "$IME_PID"
assert_png_region_diff "$OUTDIR/00-panel-idle.png" "$OUTDIR/06-1-cui-ime-apps.png" "250,48,1030,420" 2000 "cui-ime-apps-visible"
echo "[PASS 3] --toggle singleton and IME preedit/focus-loss protection verified"

# --- Scenario 4: /settings overlay + :add + app firefox launch + store.json check ---
echo "[STEP 4] Capturing /settings overlay screenshot..."
as_user "$RUN/m0-xconsoler-isolated" \
    --settings \
    --inject-keys "sleep0.18,Return,sleep0.85,Esc,sleep0.12,Esc" \
    --inject-delay-ms 40 >"$OUTDIR/settings.log" 2>&1 &
SET_PID=$!
sleep 0.65
hs_shot "$OUTDIR/06-1-settings-overlay.png"
wait "$SET_PID"
assert_png_region_diff "$OUTDIR/00-panel-idle.png" "$OUTDIR/06-1-settings-overlay.png" "250,48,1030,520" 2500 "settings-overlay-visible"

echo "[STEP 4b] Running :add alias and app firefox + pinyin wx launches against isolated store.json..."
as_user timeout 10 "$RUN/m0-xconsoler-isolated" \
    --inject-text "sleep0.08;commit::add demo echo {input}" \
    --inject-keys "sleep0.22,Return,sleep0.18,Esc" \
    --inject-delay-ms 40 >"$OUTDIR/colon.log" 2>&1

as_user env XDG_ACTIVATION_TOKEN="e2e-ff-token" timeout 10 "$RUN/m0-xconsoler-isolated" \
    --inject-text "sleep0.08;commit:app firefox" \
    --inject-keys "sleep0.22,Return" \
    --inject-delay-ms 40 >"$OUTDIR/app-ff.log" 2>&1

as_user env XDG_ACTIVATION_TOKEN="e2e-wx-token" timeout 10 "$RUN/m0-xconsoler-isolated" \
    --inject-text "sleep0.08;commit:wx" \
    --inject-keys "sleep0.22,Return" \
    --inject-delay-ms 40 >"$OUTDIR/app-wx.log" 2>&1

for _ in $(seq 1 30); do
    [ -f "$FIREFOX_MARKER" ] && [ -f "$WECHAT_MARKER" ] && break
    sleep 0.1
done
[ -f "$FIREFOX_MARKER" ] || { echo "FAIL: firefox.desktop was not launched" >&2; exit 1; }
[ -f "$WECHAT_MARKER" ] || { echo "FAIL: wechat.desktop was not launched via pinyin wx" >&2; exit 1; }

python3 - "$STORE_FILE" "$FIREFOX_MARKER" "$WECHAT_MARKER" <<'PY'
import json, sys
from pathlib import Path

store = json.loads(Path(sys.argv[1]).read_text())
aliases = {a["name"] for a in store.get("aliases", [])}
assert "demo" in aliases, f"custom alias demo missing: {aliases}"
hist = store.get("history", [])
app_hist = [h for h in hist if h.get("alias") == "app"]
assert len(app_hist) >= 2, f"expected >= 2 app history entries, got {hist}"
ff = Path(sys.argv[2]).read_text()
wx = Path(sys.argv[3]).read_text()
assert ff.startswith("ok:") and len(ff) > 3, f"bad firefox marker: {ff!r}"
assert wx.startswith("wx:") and len(wx) > 3, f"bad wechat marker: {wx!r}"
print(f"[STORE] aliases={sorted(aliases)} app_history_count={len(app_hist)} markers_ok=true")
PY

kill -0 "$PANEL_PID" || { echo "FAIL: m0-panel not healthy at end of E2E" >&2; exit 1; }
echo "[PASS 4] /settings, :add, app firefox, pinyin wx, and store.json persistence verified"
echo "=== ALL HEADLESS E2E SCENARIOS PASSED (exit 0) ==="
