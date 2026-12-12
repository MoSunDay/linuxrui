#!/usr/bin/env bash
# Stage 1 zero-risk nested preview of M0 Frosted-Glass Desktop inside the live XFCE session.
#
# Runs Wayfire in a single floating X11 window (WLR_BACKENDS=x11) with an isolated
# temporary XDG_CONFIG_HOME, isolated XDG_RUNTIME_DIR, isolated D-Bus session, and
# M0_FONT_SYNC=files-only. Launches the user's real terminator-rust terminal natively
# on Wayland, uses modern Papirus icons, and hides XFCE-only desktop entries.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_DIR="$REPO_ROOT/target/release"
WF_DIR="$REPO_ROOT/deploy/wayfire"

for bin in m0-panel m0-launcher m0-settings; do
    if [ ! -x "$RELEASE_DIR/$bin" ]; then
        echo "preview-in-window: missing $RELEASE_DIR/$bin — build release binaries first" >&2
        exit 1
    fi
done

if [ -z "${DISPLAY:-}" ]; then
    echo "preview-in-window: DISPLAY is not set (run this from inside your XFCE desktop)" >&2
    exit 1
fi

TMP="$(mktemp -d -t m0-glass-preview.XXXXXX)"
cleanup() {
    rm -rf "$TMP"
}
trap cleanup EXIT INT TERM

ORIG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
mkdir -p "$TMP/run" "$TMP/m0" "$TMP/foot" "$TMP/gtk-3.0" "$TMP/gtk-4.0" "$TMP/xsettingsd" "$TMP/terminator-rust" "$TMP/xdg-desktop-portal"
chmod 700 "$TMP/run"

cp "$WF_DIR/m0-config.toml" "$TMP/m0/config.toml"
cp "$WF_DIR/foot.ini" "$TMP/foot/foot.ini"
cp "$WF_DIR/m0-wayfire-portals.conf" "$TMP/xdg-desktop-portal/m0-wayfire-portals.conf"
cp "$WF_DIR/wallpaper.png" "$TMP/m0/wallpaper.png"
if [ -f "$HOME/.config/terminator-rust/state.json" ]; then
    cp "$HOME/.config/terminator-rust/state.json" "$TMP/terminator-rust/state.json"
fi
if [ -d "$HOME/.config/fcitx5" ]; then
    cp -a "$HOME/.config/fcitx5" "$TMP/fcitx5"
fi

if [ -x /opt/terminator-rust/current/bin/terminator-rust ]; then
    TERM_CMD="/opt/terminator-rust/current/bin/terminator-rust"
else
    TERM_CMD="foot -c $TMP/foot/foot.ini"
fi

cat > "$TMP/wayfire.ini" <<EOF
[core]
plugins = alpha animate autostart blur command expo fast-switcher foreign-toplevel grid gtk-shell m0-decor move place resize switcher window-rules wm-actions xdg-activation
close_top_view = <alt> KEY_F4 | <super> KEY_Q
preferred_decoration_mode = server
xwayland = false
background_color = \#0d1220ff

[output:X11-1]
scale = 1.5

[input]
cursor_theme = Adwaita
cursor_size = 24

[blur]
method = kawase
kawase_offset = 2.0
kawase_degrade = 6
kawase_iterations = 2
saturation = 1.0
blur_by_default = (type is "toplevel" | type is "panel" | type is "overlay" | type is "popup" | type is "menu" | app_id is "m0-panel" | app_id is "m0-launcher" | app_id is "m0-menu" | app_id is "m0-notify" | app_id is "m0-power" | app_id is "m0-popover" | app_id is "m0-settings" | app_id is "foot") & !(app_id is "m0-dismiss" | app_id is "wechat" | app_id is "WeChatAppEx" | app_id is "WeChatAppEx.real")

[workarounds]
dynamic_repaint_delay = true

[m0-decor]
title_height = 28
border_size = 2
font_size = 13
dark = true
opacity = 78
blur = true
icon_theme = Papirus-Dark
ignore_views = app_id is "m0-settings" | app_id is "m0-launcher"

[animate]
open_animation = fade
close_animation = fade
duration = 90
enabled_for = type is "toplevel"

[place]
mode = center

[move]
activate = <alt> BTN_LEFT

[resize]
activate = <alt> BTN_RIGHT

[wm-actions]
toggle_maximize = <alt> KEY_F10 | <super> KEY_UP
minimize = <alt> KEY_F9 | <super> KEY_H

[fast-switcher]
activate = <alt> KEY_TAB
activate_backward = <alt> <shift> KEY_TAB

[window-rules]
rule_glass_alpha = on created if type is "toplevel" & !(app_id is "foot" | app_id is "m0-settings" | app_id is "m0-launcher" | app_id is "terminator-rust" | app_id is "mpv" | app_id is "vlc" | app_id is "wechat" | app_id is "WeChatAppEx" | app_id is "WeChatAppEx.real") then set alpha 0.87

[command]
binding_launcher = <alt> KEY_F2 | <super> KEY_R
command_launcher = $RELEASE_DIR/m0-launcher --toggle --close-on-focus-loss
binding_terminal = <ctrl> <alt> KEY_T | <super> KEY_T | <super> KEY_ENTER
command_terminal = $TERM_CMD
binding_settings = <super> KEY_S
command_settings = $RELEASE_DIR/m0-settings
binding_taskmgr = <ctrl> <shift> KEY_ESC
command_taskmgr = pkill -USR1 -x m0-panel
binding_files = <super> KEY_E | <super> KEY_F
command_files = /usr/local/bin/m0-file-manager
binding_copyq_menu = <alt> KEY_S
command_copyq_menu = copyq -s m0preview menu
binding_copyq_toggle = <super> KEY_V
command_copyq_toggle = copyq -s m0preview toggle
binding_displays = <super> KEY_P | KEY_SWITCHVIDEOMODE
command_displays = wdisplays
binding_power_menu = <ctrl> <alt> KEY_DELETE
command_power_menu = pkill -USR2 -x m0-panel

[autostart]
autostart_wf_shell = false
wallpaper = swaybg -i $TMP/m0/wallpaper.png -m fill
panel = $RELEASE_DIR/m0-panel
ime = sh -c 'command -v fcitx5 >/dev/null && sleep 0.3 && exec env -u DISPLAY fcitx5 >$TMP/fcitx5.log 2>&1'
copyq = sh -c 'command -v copyq >/dev/null && sleep 1.0 && exec copyq -s m0preview'
terminal = sh -c 'sleep 0.6; exec $TERM_CMD'
settings = sh -c 'sleep 1.0; exec $RELEASE_DIR/m0-settings'
welcome = sh -c 'sleep 1.8; gdbus call --session --dest org.freedesktop.Notifications --object-path /org/freedesktop/Notifications --method org.freedesktop.Notifications.Notify "M0 Preview" 0 "" "毛玻璃沙箱已就绪 (Papirus + terminator-rust + IOR)" "已启用 Papirus 图标、隐藏 XFCE 项、加载 terminator-rust 与 fcitx5/IOR Wayland 输入法。" "[\"dismiss\", \"知道了\"]" "{}" 15000 >/dev/null 2>&1 || true'
EOF

# Pre-sync isolated preview files (GTK/Wayfire/foot/terminator-rust inside $TMP only; host untouched).
XDG_CONFIG_HOME="$TMP" M0_CONFIG="$TMP/m0/config.toml" M0_FONT_SYNC="files-only" \
    "$RELEASE_DIR/m0-settings" --sync-fonts >/dev/null 2>&1 || true

echo "== Starting isolated M0 Frosted-Glass nested preview (1.5x HiDPI, Papirus-Dark, terminator-rust) =="
echo "   Config sandbox : $TMP (host XFCE / gsettings / LightDM untouched)"
echo "   Close preview  : click the Wayfire window close button or stop this task"

XDG_DATA_DIRS="${XDG_DATA_DIRS:-/usr/local/share:/usr/share}:/var/lib/snapd/desktop"

# Resize, center, and raise the nested X11 window once wlroots maps it, then
# cleanly terminate Wayfire when the user closes that X11 window (avoiding NOOP-1 linger).
if command -v xdotool >/dev/null 2>&1; then
    (
        wid=""
        for _ in $(seq 1 40); do
            wid="$(DISPLAY="$DISPLAY" XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" xwininfo -root -tree 2>/dev/null | awk '/"wlroots - X11-/{print $1; exit}' || true)"
            if [ -n "$wid" ]; then
                DISPLAY="$DISPLAY" XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" xdotool windowsize "$wid" 2160 1350 windowmove "$wid" 360 220 windowraise "$wid" windowactivate "$wid" 2>/dev/null || true
                break
            fi
            sleep 0.15
        done
        if [ -n "$wid" ]; then
            while DISPLAY="$DISPLAY" XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" xwininfo -id "$wid" >/dev/null 2>&1; do
                sleep 0.5
            done
            for p in $(ps -eo pid,args | awk -v pat="$TMP/wayfire.ini" 'index($0, pat) && !/awk/ {print $1}'); do
                kill "$p" 2>/dev/null || true
            done
        fi
    ) &
fi

dbus-run-session -- env \
    -u GDK_SCALE \
    -u GDK_DPI_SCALE \
    -u QT_SCALE_FACTOR \
    -u QT_FONT_DPI \
    -u GTK_IM_MODULE \
    -u WAYLAND_DISPLAY \
    PATH="$RELEASE_DIR:$PATH" \
    DISPLAY="$DISPLAY" \
    XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" \
    WLR_BACKENDS=x11 \
    XDG_SESSION_TYPE="wayland" \
    XDG_CURRENT_DESKTOP="m0-wayfire" \
    XDG_DATA_DIRS="$XDG_DATA_DIRS" \
    XDG_RUNTIME_DIR="$TMP/run" \
    PIPEWIRE_RUNTIME_DIR="$ORIG_RUNTIME_DIR" \
    PULSE_RUNTIME_PATH="$ORIG_RUNTIME_DIR/pulse" \
    XDG_CONFIG_HOME="$TMP" \
    M0_CONFIG="$TMP/m0/config.toml" \
    M0_FONT_SYNC="files-only" \
    M0_LANG="zh_CN" \
    M0_TERMINAL="foot -c $TMP/foot/foot.ini -e" \
    XCURSOR_THEME=Adwaita \
    XCURSOR_SIZE=24 \
    QT_QPA_PLATFORMTHEME=gtk3 \
    QT_IM_MODULE=fcitx \
    XMODIFIERS="@im=fcitx" \
    GDK_BACKEND=wayland \
    wayfire -c "$TMP/wayfire.ini"
