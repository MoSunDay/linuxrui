#!/usr/bin/env bash
# m0-shell reference session for the VM check (v1.3.0-m4): private session
# bus + sway (headless backend, pixman renderer, 1920x1080) whose config
# `exec`s the panel, mirroring scripts/headless-session.sh (hs_init) and
# deploy/sway-autostart-example + docs/bindings/compositor-keybindings.md.
# Runs as the unprivileged user inside a transient system unit (m0-shell).
set -eu
RUN=/tmp/m0sess
XDG=$RUN/xdg-a
mkdir -p "$XDG"
chmod 700 "$XDG"
export XDG_RUNTIME_DIR="$XDG"
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export SWAYSOCK=$RUN/sway-ipc.sock
cat > "$RUN/config" <<CFG
set \$mod Mod4
output HEADLESS-1 mode 1920x1080
for_window [app_id="m0-settings"] floating enable
bindsym \$mod+s exec m0-settings
bindsym --release \$mod+d exec m0-launcher --toggle
exec m0-panel
CFG
exec dbus-run-session -- sway --unsupported-gpu -c "$RUN/config"
