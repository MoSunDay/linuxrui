#!/usr/bin/env bash
# Isolated headless Wayfire HiDPI (2880x1920 @ 1.5x) visual + unified font sync
# verification harness for M0 Frosted-Glass UI.
#
# Launches Wayfire in WLR_BACKENDS=headless inside an isolated XDG_RUNTIME_DIR,
# isolated XDG_CONFIG_HOME, M0_FONT_SYNC=files-only, and private D-Bus session
# (zero impact on any running X11/XFCE session or host gsettings), captures real
# grim PNG screenshots of HiDPI Kawase blur + unified 12pt -> 15pt live switch,
# verifies all 7 synced toolkit config files, and cleans up completely.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${1:-$REPO_ROOT/target/release}"
OUT_DIR="${2:-$REPO_ROOT/docs/evidence/2026-12-09-glass-wayfire-preview}"

mkdir -p "$OUT_DIR"
TMP_DIR="$(mktemp -d /tmp/m0-wf-verify.XXXXXX)"
export XDG_RUNTIME_DIR="$TMP_DIR/run"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export XDG_CONFIG_HOME="$TMP_DIR/cfg"
mkdir -p "$XDG_CONFIG_HOME/m0" "$XDG_CONFIG_HOME/foot" "$XDG_CONFIG_HOME/fcitx5/conf" "$XDG_CONFIG_HOME/terminator-rust"

# Prepare Wayfire config inside isolated $XDG_CONFIG_HOME so font_sync updates it live!
cp "$REPO_ROOT/deploy/wayfire/wayfire.ini" "$XDG_CONFIG_HOME/wayfire.ini"
sed -i '/^\[autostart\]/,$d' "$XDG_CONFIG_HOME/wayfire.ini"
cat >> "$XDG_CONFIG_HOME/wayfire.ini" <<'EOF'

[autostart]
autostart_wf_shell = false

[output:HEADLESS-1]
mode = 2880x1920@60000
scale = 1.5
EOF

cp "$REPO_ROOT/deploy/wayfire/m0-config.toml" "$XDG_CONFIG_HOME/m0/config.toml"
cp "$REPO_ROOT/deploy/wayfire/foot.ini" "$XDG_CONFIG_HOME/foot/foot.ini"
printf 'Font="Sans 14"\nMenuFont="Sans 10"\nTrayFont="Sans Bold 10"\n' > "$XDG_CONFIG_HOME/fcitx5/conf/classicui.conf"
printf '{"theme":"kanagawa-wave","settings":{"font_size":16.0},"font_size":16.0}\n' > "$XDG_CONFIG_HOME/terminator-rust/state.json"

PIDS=()
cleanup() {
    for p in "${PIDS[@]}"; do
        kill "$p" 2>/dev/null || true
    done
    sleep 0.2
    for p in "${PIDS[@]}"; do
        kill -9 "$p" 2>/dev/null || true
    done
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT

unset DISPLAY WAYLAND_DISPLAY GDK_SCALE GDK_DPI_SCALE QT_SCALE_FACTOR QT_FONT_DPI
export WLR_BACKENDS=headless
export WLR_HEADLESS_OUTPUTS=1
if [ -r /dev/dri/renderD128 ]; then
    export WLR_RENDER_DRM_DEVICE=/dev/dri/renderD128
else
    export WLR_RENDERER_ALLOW_SOFTWARE=1
fi
export M0_CONFIG="$XDG_CONFIG_HOME/m0/config.toml"
export M0_FONT_SYNC="files-only"
export M0_LANG="zh_CN"
export M0_TERMINAL="foot -e"
export XDG_CURRENT_DESKTOP="m0-wayfire"

# Verify initial --sync-fonts fans out 12pt cleanly inside sandbox
"$BIN_DIR/m0-settings" --sync-fonts --config "$M0_CONFIG" >"$OUT_DIR/font-sync-12pt.log" 2>&1

dbus-run-session -- bash -euo pipefail -c '
    REPO_ROOT="'"$REPO_ROOT"'"
    BIN_DIR="'"$BIN_DIR"'"
    OUT_DIR="'"$OUT_DIR"'"

    wayfire -c "$XDG_CONFIG_HOME/wayfire.ini" >"$OUT_DIR/wayfire.log" 2>&1 &
    WF_PID=$!
    trap "kill $WF_PID 2>/dev/null || true" EXIT

    for _ in $(seq 1 60); do
        sock="$(ls "$XDG_RUNTIME_DIR"/wayland-* 2>/dev/null | grep -v "\.lock$" | head -n1 || true)"
        if [ -n "$sock" ]; then
            export WAYLAND_DISPLAY="$(basename "$sock")"
            break
        fi
        sleep 0.1
    done
    if [ -z "${WAYLAND_DISPLAY:-}" ]; then
        echo "ERROR: wayfire did not create WAYLAND_DISPLAY" >&2
        cat "$OUT_DIR/wayfire.log" >&2
        exit 1
    fi
    echo "WAYFIRE_READY WAYLAND_DISPLAY=$WAYLAND_DISPLAY (2880x1920 @ 1.5x)"

    swaybg -i "$REPO_ROOT/deploy/wayfire/wallpaper.png" -m fill >/dev/null 2>&1 &
    BG_PID=$!
    sleep 0.6

    "$BIN_DIR/m0-panel" >"$OUT_DIR/panel.log" 2>&1 &
    PANEL_PID=$!
    sleep 1.0

    foot -c "$XDG_CONFIG_HOME/foot/foot.ini" -T "终端 · M0 Glass (12pt)" sh -c "echo \"M0 Frosted Glass HiDPI 1.5x (2880x1920)\"; echo \"Unified Font: Noto Sans 12pt / DejaVu Sans Mono 12pt\"; sleep 30" >/dev/null 2>&1 &
    FOOT_PID=$!
    sleep 0.9

    gdbus call --session \
        --dest org.freedesktop.Notifications \
        --object-path /org/freedesktop/Notifications \
        --method org.freedesktop.Notifications.Notify \
        "M0 Desktop" 0 "" \
        "毛玻璃桌面 + 统一字号就绪 (12pt)" \
        "2880x1920 @ 1.5x 高分屏锐利渲染，全局统一字号同步 GTK / Qt / Wayfire / 终端 / fcitx5。" \
        "[\"open\", \"打开桌面设置\", \"dismiss\", \"知道了\"]" \
        "{}" 18000 >/dev/null 2>&1 || true
    sleep 0.7

    grim "$OUT_DIR/01-desktop-panel-notify.png"
    echo "CAPTURED 01-desktop-panel-notify.png"

    "$BIN_DIR/m0-launcher" >"$OUT_DIR/launcher.log" 2>&1 &
    LAUNCHER_PID=$!
    sleep 1.2
    grim "$OUT_DIR/02-launcher-glass.png"
    echo "CAPTURED 02-launcher-glass.png"
    kill "$LAUNCHER_PID" 2>/dev/null || true
    wait "$LAUNCHER_PID" 2>/dev/null || true
    sleep 0.4

    "$BIN_DIR/m0-settings" --lang zh_CN >"$OUT_DIR/settings-dark.log" 2>&1 &
    SET_PID=$!
    sleep 1.0
    grim "$OUT_DIR/03-settings-dark-glass.png"
    echo "CAPTURED 03-settings-dark-glass.png"
    kill "$SET_PID" 2>/dev/null || true
    wait "$SET_PID" 2>/dev/null || true
    sleep 0.4

    # Switch to Light Glass + 15pt unified font via --save-once (live reloads m0-panel + Wayfire + syncs all 7 toolkit configs!)
    "$BIN_DIR/m0-settings" --save-once --config "$M0_CONFIG" --set theme=light --set opacity=80 --set blur=1 --set font_size=15 >"$OUT_DIR/save-once.log" 2>&1
    sleep 0.8

    # Assert every synced toolkit config reflects 15pt (20px logical for terminator-rust)
    grep -q "gtk-font-name=Noto Sans 15" "$XDG_CONFIG_HOME/gtk-3.0/settings.ini"
    grep -q "gtk-font-name=Noto Sans 15" "$XDG_CONFIG_HOME/gtk-4.0/settings.ini"
    grep -q "font = Noto Sans$" "$XDG_CONFIG_HOME/wayfire.ini"
    grep -q "title_height = 30" "$XDG_CONFIG_HOME/wayfire.ini"
    grep -q "DejaVu Sans Mono:size=15" "$XDG_CONFIG_HOME/foot/foot.ini"
    grep -q "Gtk/FontName \"Noto Sans 15\"" "$XDG_CONFIG_HOME/xsettingsd/xsettingsd.conf"
    grep -q "Font=\"Noto Sans 15\"" "$XDG_CONFIG_HOME/fcitx5/conf/classicui.conf"
    grep -q "\"font_size\":20.0" "$XDG_CONFIG_HOME/terminator-rust/state.json"
    echo "FONT_SYNC_ASSERTIONS_PASS (all 7 toolkit configs synced to 15pt / 20px)"

    "$BIN_DIR/m0-settings" --lang zh_CN >"$OUT_DIR/settings-light.log" 2>&1 &
    SET2_PID=$!
    sleep 1.0
    grim "$OUT_DIR/04-settings-light-glass.png"
    echo "CAPTURED 04-settings-light-glass.png"

    kill "$SET2_PID" "$FOOT_PID" "$PANEL_PID" "$BG_PID" "$WF_PID" 2>/dev/null || true
    sleep 0.3
'

ls -lh "$OUT_DIR"/*.png
