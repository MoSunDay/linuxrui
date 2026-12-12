#!/usr/bin/env bash
# Sequenced Wayland session initialization run by Wayfire [autostart].
# Guarantees systemd/D-Bus activation environment is populated BEFORE portals
# and fcitx5 start, eliminating the 25-second xdg-desktop-portal-gtk timeout.
set -u

ISOLATED="${M0_ISOLATED_DBUS:-0}"
# When testing m0-glass on a secondary VT while an X11 session (e.g. XFCE on tty7)
# is still running, never clobber the shared systemd --user DISPLAY=:0 / fcitx5 (IOR).
if [ "$ISOLATED" != "1" ] && pgrep -x Xorg >/dev/null 2>&1; then
    ISOLATED="1"
fi

export XCURSOR_THEME="${XCURSOR_THEME:-Adwaita}"
export XCURSOR_SIZE="${XCURSOR_SIZE:-24}"

ENV_VARS=(
    WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_SESSION_DESKTOP
    M0_TERMINAL M0_LANG M0_FONT_SYNC M0_XWAYLAND_SCALING
    XCURSOR_THEME XCURSOR_SIZE
    QT_QPA_PLATFORMTHEME QT_IM_MODULE XMODIFIERS INPUT_METHOD
    SDL_IM_MODULE GLFW_IM_MODULE ELECTRON_OZONE_PLATFORM_HINT MOZ_ENABLE_WAYLAND
    ALL_PROXY all_proxy http_proxy https_proxy HTTP_PROXY HTTPS_PROXY NO_PROXY no_proxy
)

if [ "$ISOLATED" != "1" ] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user unset-environment \
        GTK_IM_MODULE XAUTHORITY GDK_SCALE GDK_DPI_SCALE QT_SCALE_FACTOR QT_FONT_DPI QT_AUTO_SCREEN_SCALE_FACTOR \
        2>/dev/null || true
fi

if [ "$ISOLATED" != "1" ] && command -v dbus-update-activation-environment >/dev/null 2>&1; then
    dbus-update-activation-environment --systemd "${ENV_VARS[@]}" 2>/dev/null \
        || dbus-update-activation-environment "${ENV_VARS[@]}" 2>/dev/null || true
elif [ "$ISOLATED" = "1" ] && [ -n "${WAYLAND_DISPLAY:-}" ] && command -v systemctl >/dev/null 2>&1; then
    # Dual-VT trial alongside live X11/XFCE: publish WAYLAND_DISPLAY only without
    # clobbering X11 DISPLAY=:0 / XDG_SESSION_TYPE=x11 in systemd --user.
    systemctl --user set-environment "WAYLAND_DISPLAY=${WAYLAND_DISPLAY}" 2>/dev/null || true
fi

# Restart portals cleanly AFTER WAYLAND_DISPLAY & DISPLAY are exported into systemd.
if [ "$ISOLATED" != "1" ] && command -v systemctl >/dev/null 2>&1; then
    pkill -x xfce4-notifyd 2>/dev/null || true
    systemctl --user reset-failed xdg-desktop-portal-gtk.service xdg-desktop-portal-wlr.service xdg-desktop-portal.service 2>/dev/null || true
    systemctl --user restart xdg-desktop-portal-gtk.service xdg-desktop-portal-wlr.service xdg-desktop-portal.service 2>/dev/null || true
fi

# Start or restart fcitx5 IME once portals and Wayland socket are ready.
if [ "$ISOLATED" != "1" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user is-enabled fcitx5.service >/dev/null 2>&1; then
    systemctl --user restart fcitx5.service 2>/dev/null || true
elif [ "$ISOLATED" = "1" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user is-enabled fcitx5.service >/dev/null 2>&1; then
    # Dual-VT trial: let session-aware fcitx5.service pick up both DISPLAY=:0 and WAYLAND_DISPLAY
    # only if fcitx5 is not already serving X11 + Wayland.
    if ! pgrep -x fcitx5 >/dev/null 2>&1; then
        systemctl --user restart fcitx5.service 2>/dev/null || true
    fi
elif [ "$ISOLATED" != "1" ] && command -v fcitx5 >/dev/null 2>&1; then
    fcitx5 -d --replace >/dev/null 2>&1 &
fi

# Sync live toolkit settings (gsettings/xsettingsd/xrdb/fcitx5) once daemons are up.
sleep 0.6
if command -v m0-settings >/dev/null 2>&1; then
    m0-settings --sync-fonts >/dev/null 2>&1 || true
fi
