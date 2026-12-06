# Source this to get session A's (sway/m0-panel) client environment.
# sway exports WAYLAND_DISPLAY only to its children, so derive it from the
# socket it created in XDG_RUNTIME_DIR (same discovery as hs_start).
eval "$(sudo cat /proc/"$(pidof sway | cut -d' ' -f1)"/environ | tr '\0' '\n' \
  | grep -E '^(XDG_RUNTIME_DIR|WAYLAND_DISPLAY|SWAYSOCK|DBUS_SESSION_BUS_ADDRESS)=' \
  | sed 's/^/export /')"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-$(ls "$XDG_RUNTIME_DIR" | grep -m1 '^wayland-')}"
