#!/usr/bin/env bash
# Wayland session launcher for M0 Frosted-Glass Desktop (Wayfire).
# Preserves login shell PATH, proxy variables, snap desktop entries, and Chinese locale,
# unifies DPI/font scaling across all UI toolkits, and avoids touching XFCE configs.
set -euo pipefail

# LightDM skips /etc/X11/Xsession for Wayland sessions, so load login environment first.
if [ -r /etc/environment ]; then
    while IFS= read -r line; do
        case "$line" in
            ''|\#*) continue ;;
            *=*)
                key="${line%%=*}"
                val="${line#*=}"
                val="${val%\"}"
                val="${val#\"}"
                case "$key" in
                    [A-Za-z_][A-Za-z0-9_]*) export "$key=$val" ;;
                esac
                ;;
        esac
    done < /etc/environment
fi

if [ -r "$HOME/.profile" ]; then
    # shellcheck disable=SC1090
    . "$HOME/.profile" || true
fi

# Ensure user tool paths and snap desktop entries are available in GUI & launcher.
for p in "$HOME/.local/bin" "$HOME/.cargo/bin" "$HOME/.gemini/antigravity-cli/bin" "/usr/local/bin" "/snap/bin"; do
    if [ -d "$p" ]; then
        case ":${PATH:-}:" in
            *":$p:"*) ;;
            *) PATH="$p:${PATH:-/usr/bin:/bin}" ;;
        esac
    fi
done
export PATH

XDG_DATA_DIRS="${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
if [ -d /var/lib/snapd/desktop ]; then
    case ":$XDG_DATA_DIRS:" in
        *":/var/lib/snapd/desktop:"*) ;;
        *) XDG_DATA_DIRS="$XDG_DATA_DIRS:/var/lib/snapd/desktop" ;;
    esac
fi
export XDG_DATA_DIRS

# Core Wayland session environment.
export XDG_SESSION_TYPE=wayland
export XDG_CURRENT_DESKTOP=m0-wayfire
export XDG_SESSION_DESKTOP=m0-wayfire
export MOZ_ENABLE_WAYLAND=1
export GDK_BACKEND="wayland,x11"
export SDL_VIDEODRIVER=wayland
export CLUTTER_BACKEND=wayland
export ELECTRON_OZONE_PLATFORM_HINT=auto
export M0_TERMINAL="foot -e"

# Unified HiDPI & single-source font/cursor scaling:
# - Clear X11 double-scaling overrides (e.g. GDK_SCALE=2 from ~/.xprofile) so
#   Wayfire's output scale (1.5x) is the single scaling source.
# - Pin XCURSOR_THEME/XCURSOR_SIZE so Wayfire, Qt, winit, foot, and XWayland
#   match GTK/portal cursor sizing (24px logical -> 36px physical @ 1.5x).
# - Route both Qt5 and Qt6 through libqgtk3.so so Qt inherits GTK's unified font.
# - Keep QT_QPA_PLATFORM unset so bundled-Qt apps like WeChat & CopyQ work cleanly.
unset GDK_SCALE GDK_DPI_SCALE QT_SCALE_FACTOR QT_FONT_DPI QT_AUTO_SCREEN_SCALE_FACTOR
export XCURSOR_THEME="${XCURSOR_THEME:-Adwaita}"
export XCURSOR_SIZE="${XCURSOR_SIZE:-24}"
export QT_QPA_PLATFORMTHEME=gtk3
export M0_FONT_SYNC="${M0_FONT_SYNC:-1}"

# Respect Chinese UI preference when LANG is C.UTF-8 and LANGUAGE=zh_CN.
if [ -z "${M0_LANG:-}" ]; then
    case "${LANGUAGE:-}" in
        zh*) export M0_LANG=zh_CN ;;
    esac
fi

# Chinese IME (fcitx5 + IOR) Wayland + XWayland bridge:
# - Native Wayland apps (m0-xconsoler, terminator-rust/winit, foot, GTK3/4, Firefox, Electron)
#   use Wayfire's zwp_text_input_v3 -> fcitx5 waylandim directly with exact cursor-following
#   popups when GTK_IM_MODULE is unset.
# - Clear stale XAUTHORITY from any prior X11 session so XWayland XIM connects cleanly.
# - Keep QT_IM_MODULE=fcitx, XMODIFIERS=@im=fcitx, SDL_IM_MODULE=fcitx, GLFW_IM_MODULE=ibus
#   for Qt5/6, SDL/GLFW, and XWayland apps (WeChat, CopyQ, xterm).
unset GTK_IM_MODULE XAUTHORITY
export QT_IM_MODULE=fcitx
export XMODIFIERS="@im=fcitx"
export INPUT_METHOD=fcitx
export SDL_IM_MODULE=fcitx
export GLFW_IM_MODULE=ibus

# Unlock GNOME keyring secrets if available (Firefox/nm-applet/VSCode credentials).
if command -v gnome-keyring-daemon >/dev/null 2>&1; then
    eval "$(gnome-keyring-daemon --start --components=secrets,pkcs11 2>/dev/null || true)"
    [ -n "${SSH_AUTH_SOCK:-}" ] && export SSH_AUTH_SOCK
fi

# Seed user Wayfire & m0 configs from /usr/share/m0-shell if missing.
CFG="$HOME/.config/wayfire.ini"
if [ ! -f "$CFG" ] && [ -f /usr/share/m0-shell/wayfire.ini ]; then
    mkdir -p "$HOME/.config"
    cp /usr/share/m0-shell/wayfire.ini "$CFG"
fi
if [ ! -f "$HOME/.config/m0/config.toml" ] && [ -f /usr/share/m0-shell/m0-config.toml ]; then
    mkdir -p "$HOME/.config/m0"
    cp /usr/share/m0-shell/m0-config.toml "$HOME/.config/m0/config.toml"
fi

# Prefer isolated Wayfire 0.11+ (native XWayland HiDPI force_xwayland_scaling +
# input-method-v1 without focus_just_changed drops), with instant fallback to
# stock /usr/bin/wayfire or explicit override via M0_WAYFIRE_BIN.
if [ -n "${M0_WAYFIRE_BIN:-}" ] && [ -x "$M0_WAYFIRE_BIN" ]; then
    WAYFIRE_BIN="$M0_WAYFIRE_BIN"
elif [ -x /opt/wayfire-0.11/bin/wayfire ]; then
    WAYFIRE_BIN="/opt/wayfire-0.11/bin/wayfire"
else
    WAYFIRE_BIN="$(command -v wayfire)"
fi

if [ -z "${M0_XWAYLAND_SCALING:-}" ]; then
    if [ "$WAYFIRE_BIN" = "/opt/wayfire-0.11/bin/wayfire" ] || \
       "$WAYFIRE_BIN" --version 2>/dev/null | grep -Eq '(^|[[:space:]:])(0\.(1[0-9]|[2-9][0-9])|[1-9]\.[0-9]+)'; then
        export M0_XWAYLAND_SCALING=1
    else
        export M0_XWAYLAND_SCALING=0
    fi
fi

# Fan out unified font size & theme config files BEFORE Wayfire starts
# (files-only so we never prematurely D-Bus-activate fcitx5 or
# xdg-desktop-portal-gtk before WAYLAND_DISPLAY exists; m0-session-ready runs
# the live daemon sync once Wayfire is up).
if command -v m0-settings >/dev/null 2>&1; then
    M0_FONT_SYNC=files-only m0-settings --sync-fonts >/dev/null 2>&1 || true
fi

mkdir -p "$HOME/.local/state/m0-shell"
exec "$WAYFIRE_BIN" -c "$CFG" >"$HOME/.local/state/m0-shell/wayfire.log" 2>&1
