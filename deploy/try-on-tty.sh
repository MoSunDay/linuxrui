#!/usr/bin/env bash
# Launch a TRUE full-screen hardware-accelerated M0 Frosted-Glass (Wayfire) session
# on a secondary Linux VT (e.g. Ctrl+Alt+F3) WITHOUT logging out of XFCE on Ctrl+Alt+F7.
#
# Uses an isolated dbus-run-session so m0-panel notifications and fcitx5/IOR run natively
# on this VT without colliding with XFCE's xfce4-notifyd / fcitx5 on tty7.
set -euo pipefail

if [ -n "${DISPLAY:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; then
    echo "m0-try-tty: 请先按 Ctrl+Alt+F3 切到纯文本终端登录，再运行 m0-try-tty。" >&2
    echo "            (如果在当前 XFCE 里窗口预览，请运行: /home/m/linuxrui/deploy/preview-in-window.sh)" >&2
    exit 1
fi

echo "== Starting full-screen M0 Glass Desktop (Wayfire) on TTY${XDG_VTNR:-?} =="
echo "   切回原 XFCE 桌面 : Ctrl + Alt + F7"
echo "   切回本新桌面     : Ctrl + Alt + F${XDG_VTNR:-3}"
echo "   退出本次体验     : Ctrl + Alt + Backspace (或右上角电源菜单 -> 注销会话)"

exec dbus-run-session -- env \
    -u DISPLAY \
    -u WAYLAND_DISPLAY \
    M0_ISOLATED_DBUS="1" \
    M0_FONT_SYNC="files-only" \
    COPYQ_SESSION="m0-tty" \
    /usr/local/bin/m0-glass-session
