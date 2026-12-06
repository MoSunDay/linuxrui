#!/usr/bin/env bash
# XFCE baseline session for the v1.3.0-m4 VM check: Debian 12 xfce4 4.18
# (default recommends) started with startxfce4 on a private session bus,
# displayed on Xvfb :99 (software rendering, 1920x1080x24, same as the
# sway headless output). Runs as the unprivileged user in xfce-sess.service.
set -eu
export XDG_RUNTIME_DIR=/tmp/m0sess/xdg-b
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export DISPLAY=:99 LANG=C.UTF-8
exec dbus-run-session -- startxfce4
