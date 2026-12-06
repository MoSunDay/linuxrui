# Source this to get session B's (XFCE on Xvfb :99) client environment.
export DISPLAY=:99
eval "$(sudo cat /proc/"$(pidof xfce4-session | cut -d' ' -f1)"/environ | tr '\0' '\n' \
  | grep -E '^(DBUS_SESSION_BUS_ADDRESS|XDG_RUNTIME_DIR)=' | sed 's/^/export /')"
