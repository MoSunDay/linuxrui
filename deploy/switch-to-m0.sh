#!/usr/bin/env bash
# Staged, reversible deployment & session switch script for M0 Frosted-Glass Desktop.
# Does NOT touch the currently running XFCE session until explicitly run with --apply.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_DIR="$REPO_ROOT/target/release"
WF_DIR="$REPO_ROOT/deploy/wayfire"
DECOR_DIR="$REPO_ROOT/deploy/m0-decor"
DECOR_PLUGIN="/usr/lib/x86_64-linux-gnu/wayfire/libm0-decor.so"
DECOR_META="/usr/share/wayfire/metadata/m0-decor.xml"
GREETER_DIR="$REPO_ROOT/deploy/greeter"
THEMES_DIR="$REPO_ROOT/deploy/themes"
BACKUP_DIR="$HOME/.local/share/m0-shell-backup"
LIGHTDM_DROPIN="/etc/lightdm/lightdm.conf.d/90-m0-glass.conf"
GREETER_DROPIN="/etc/lightdm/lightdm-gtk-greeter.conf.d/90-m0-glass.conf"
BACKLIGHT_RULE="/etc/udev/rules.d/90-m0-backlight.rules"
SURFACE_HWDB="/etc/udev/hwdb.d/99-m0-surface-keyboard.hwdb"
LIBINPUT_QUIRKS="/etc/libinput/local-overrides.quirks"
GREETER_STATE="/var/lib/lightdm/.cache/lightdm-gtk-greeter/state"
ROLLBACK_CMD="$HOME/.local/bin/m0-rollback"

usage() {
    cat <<'EOF'
Usage: deploy/switch-to-m0.sh <command>

Commands:
  --check            Verify release binaries, Wayfire, and staged configs (read-only)
  --migrate-dry-run  Preview idempotent legacy spacelaunch/xcspace retirement (read-only)
  --apply            Install m0-shell binaries (m0-panel, m0-xconsoler, m0-settings),
                     Wayfire/foot/m0 frosted-glass configs, retire legacy spacelaunch stack
                     (preserving ~/xconsoler/store.json), snapshot host configs for lossless
                     rollback, install ~/.local/bin/m0-rollback, and register LightDM session
  --set-default      Same as --apply, plus set LightDM, AccountsService XSession,
                     lightdm-gtk-greeter state, and ~/.dmrc default session to m0-glass
  --rollback         Remove LightDM default override, restore AccountsService/greeter session,
                     and restore all backed-up user configs
EOF
}

check_ready() {
    local missing=0
    for bin in m0-panel m0-xconsoler m0-settings; do
        if [ ! -x "$RELEASE_DIR/$bin" ]; then
            echo "[MISSING] $RELEASE_DIR/$bin (build release binaries first)" >&2
            missing=1
        else
            echo "[OK] binary: $RELEASE_DIR/$bin ($(stat -c%s "$RELEASE_DIR/$bin") bytes)"
        fi
    done
    if [ -x "$RELEASE_DIR/m0-launcher" ]; then
        echo "[INFO] legacy fallback binary present (deprecated): $RELEASE_DIR/m0-launcher"
    fi
    if [ ! -f "$RELEASE_DIR/libm0-decor.so" ]; then
        echo "[MISSING] $RELEASE_DIR/libm0-decor.so (run deploy/m0-decor/build.sh)" >&2
        missing=1
    else
        echo "[OK] plugin: $RELEASE_DIR/libm0-decor.so ($(stat -c%s "$RELEASE_DIR/libm0-decor.so") bytes)"
    fi
    if [ ! -f "$DECOR_DIR/m0-decor.xml" ]; then
        echo "[MISSING] $DECOR_DIR/m0-decor.xml" >&2
        missing=1
    else
        echo "[OK] meta:   $DECOR_DIR/m0-decor.xml"
    fi
    for tool in wayfire Xwayland swaybg swaylock swayidle foot grim slurp wl-copy brightnessctl xsettingsd wdisplays pcmanfm; do
        if command -v "$tool" >/dev/null 2>&1; then
            echo "[OK] tool:   $(command -v "$tool")"
        else
            echo "[MISSING] tool: $tool" >&2
            missing=1
        fi
    done
    if [ -x /usr/libexec/xdg-desktop-portal-wlr ]; then
        echo "[OK] portal: /usr/libexec/xdg-desktop-portal-wlr"
    else
        echo "[MISSING] portal: /usr/libexec/xdg-desktop-portal-wlr" >&2
        missing=1
    fi
    for asset in wayfire.ini foot.ini m0-config.toml 64-m0-macos-cjk.conf m0-glass-session.sh m0-session-ready.sh m0-xconsoler-toggle.sh m0-panel-supervisor.sh m0-fcitx5-launch.sh m0-firefox-launch.sh m0-chrome-launch.sh m0-file-manager.sh m0-file-manager.desktop m0-filemanager1-service.py m0-notify-dbus-service.sh 90-m0-backlight.rules 99-m0-surface-keyboard.hwdb m0-surface-keyboard.quirks fcitx5.service m0-glass.desktop m0-wayfire-portals.conf wallpaper.png; do
        if [ -f "$WF_DIR/$asset" ]; then
            echo "[OK] asset:  $WF_DIR/$asset"
        else
            echo "[MISSING] asset: $WF_DIR/$asset" >&2
            missing=1
        fi
    done
    for gasset in 90-m0-glass-greeter.conf build-greeter-bg.py M0-Glass-Greeter/index.theme M0-Glass-Greeter/gtk-3.0/gtk.css; do
        if [ -f "$GREETER_DIR/$gasset" ]; then
            echo "[OK] greeter: $GREETER_DIR/$gasset"
        else
            echo "[MISSING] greeter: $GREETER_DIR/$gasset" >&2
            missing=1
        fi
    done
    for tasset in M0-Glass-Dark/index.theme M0-Glass-Dark/gtk-3.0/gtk.css M0-Glass-Dark/gtk-4.0/gtk.css M0-Glass-Light/index.theme M0-Glass-Light/gtk-3.0/gtk.css M0-Glass-Light/gtk-4.0/gtk.css; do
        if [ -f "$THEMES_DIR/$tasset" ]; then
            echo "[OK] theme:  $THEMES_DIR/$tasset"
        else
            echo "[MISSING] theme: $THEMES_DIR/$tasset" >&2
            missing=1
        fi
    done
    if [ -x "$REPO_ROOT/deploy/migrate-xconsoler.sh" ]; then
        echo "[OK] script: $REPO_ROOT/deploy/migrate-xconsoler.sh"
    else
        echo "[MISSING] script: $REPO_ROOT/deploy/migrate-xconsoler.sh" >&2
        missing=1
    fi
    return "$missing"
}

backup_if_exists() {
    local src="$1"
    local name="$2"
    mkdir -p "$BACKUP_DIR"
    if [ -f "$src" ]; then
        if [ ! -f "$BACKUP_DIR/$name" ] && [ ! -f "$BACKUP_DIR/$name.absent" ]; then
            cp -a "$src" "$BACKUP_DIR/$name"
            echo "[BACKUP] $src -> $BACKUP_DIR/$name"
        fi
    else
        # Mark absent files so --rollback can remove files newly created by m0-shell.
        if [ ! -f "$BACKUP_DIR/$name" ] && [ ! -f "$BACKUP_DIR/$name.absent" ]; then
            touch "$BACKUP_DIR/$name.absent"
        fi
    fi
}

backup_gsettings_once() {
    mkdir -p "$BACKUP_DIR"
    local snap="$BACKUP_DIR/gsettings-fonts.env"
    if ! command -v gsettings >/dev/null 2>&1; then
        return 0
    fi
    local added=0
    local key val
    touch "$snap"
    for key in gtk-theme font-name document-font-name monospace-font-name icon-theme cursor-theme cursor-size text-scaling-factor color-scheme; do
        if grep -q "^${key}=" "$snap" 2>/dev/null; then
            continue
        fi
        val="$(gsettings get org.gnome.desktop.interface "$key" 2>/dev/null || true)"
        if [ -n "$val" ]; then
            printf '%s=%s\n' "$key" "$val" >> "$snap"
            added=1
        fi
    done
    if [ "$added" -eq 1 ]; then
        echo "[BACKUP] gsettings org.gnome.desktop.interface -> $snap"
    fi
}

# Remove legacy X11 HiDPI scaling overrides from ~/.xprofile (GDK_SCALE, GDK_DPI_SCALE,
# QT_SCALE_FACTOR, QT_FONT_DPI, QT_AUTO_SCREEN_SCALE_FACTOR) because /usr/sbin/lightdm-session
# sources ~/.xprofile even for Wayland sessions, leaking GDK_SCALE=2 into systemd --user,
# xdg-desktop-portal, and fcitx5. Original ~/.xprofile is backed up for --rollback.
clean_xprofile_scaling_overrides() {
    local xp="$HOME/.xprofile"
    [ -f "$xp" ] || return 0
    if grep -qE '^\s*export\s+(GDK_SCALE|GDK_DPI_SCALE|QT_SCALE_FACTOR|QT_FONT_DPI|QT_AUTO_SCREEN_SCALE_FACTOR)=' "$xp"; then
        python3 - "$xp" <<'PY'
import re, sys
path = sys.argv[1]
pat = re.compile(r'^\s*export\s+(GDK_SCALE|GDK_DPI_SCALE|QT_SCALE_FACTOR|QT_FONT_DPI|QT_AUTO_SCREEN_SCALE_FACTOR)=.*$')
lines = open(path, encoding="utf-8").read().splitlines()
kept = [ln for ln in lines if not pat.match(ln)]
while kept and not kept[-1].strip():
    kept.pop()
with open(path, "w", encoding="utf-8") as f:
    f.write("\n".join(kept) + ("\n" if kept else ""))
PY
        echo "[PATCH] Removed legacy HiDPI scaling exports from $xp (original backed up)"
    fi
}

# Remove legacy hardcoded 6.5pt GTK3 font overrides (XFCE GDK_SCALE=2 workaround).
# Original gtk.css is backed up first and restored verbatim by --rollback.
clean_gtk3_css_for_unified_fonts() {
    local css="$HOME/.config/gtk-3.0/gtk.css"
    [ -f "$css" ] || return 0
    if grep -q 'font-size: 6\.5pt' "$css"; then
        python3 - "$css" <<'PY'
import sys
path = sys.argv[1]
src = open(path, encoding="utf-8").read()
begin, end = "/* BEGIN M0-GLASS-THEME */", "/* END M0-GLASS-THEME */"
if begin in src and end in src:
    s = src.find(begin)
    e = src.find(end) + len(end)
    out = src[s:e].strip() + "\n"
else:
    out = ""
with open(path, "w", encoding="utf-8") as f:
    f.write(out)
PY
        echo "[PATCH] Removed legacy 6.5pt font overrides in $css (original backed up)"
    fi
}

install_surface_input_quirks() {
    sudo install -Dm644 "$WF_DIR/99-m0-surface-keyboard.hwdb" "$SURFACE_HWDB"
    sudo systemd-hwdb update 2>/dev/null || true
    sudo udevadm trigger --subsystem-match=input 2>/dev/null || true
    sudo mkdir -p "$(dirname "$LIBINPUT_QUIRKS")"
    sudo python3 - "$LIBINPUT_QUIRKS" "$WF_DIR/m0-surface-keyboard.quirks" <<'PY'
import os, sys
dst, src = sys.argv[1], sys.argv[2]
begin, end = "# BEGIN M0-SURFACE-KEYBOARD", "# END M0-SURFACE-KEYBOARD"
block = f"{begin}\n{open(src, encoding='utf-8').read().rstrip()}\n{end}\n"
cur = open(dst, encoding="utf-8").read() if os.path.exists(dst) else ""
if begin in cur and end in cur:
    s = cur.find(begin)
    e = cur.find(end, s) + len(end)
    if e < len(cur) and cur[e] == "\n":
        e += 1
    out = cur[:s] + block + cur[e:]
else:
    sep = "\n" if cur and not cur.endswith("\n") else ""
    out = cur + sep + block
with open(dst, "w", encoding="utf-8") as f:
    f.write(out)
PY
    echo "[OK] Installed Surface keyboard BTN_0 hwdb & libinput quirks"
}

remove_surface_input_quirks() {
    if [ -f "$SURFACE_HWDB" ]; then
        sudo rm -f "$SURFACE_HWDB"
        sudo systemd-hwdb update 2>/dev/null || true
        echo "[ROLLBACK] Removed $SURFACE_HWDB"
    fi
    if [ -f "$LIBINPUT_QUIRKS" ] && grep -q '# BEGIN M0-SURFACE-KEYBOARD' "$LIBINPUT_QUIRKS"; then
        sudo python3 - "$LIBINPUT_QUIRKS" <<'PY'
import os, sys
dst = sys.argv[1]
begin, end = "# BEGIN M0-SURFACE-KEYBOARD", "# END M0-SURFACE-KEYBOARD"
cur = open(dst, encoding="utf-8").read()
if begin in cur and end in cur:
    s = cur.find(begin)
    e = cur.find(end, s) + len(end)
    if e < len(cur) and cur[e] == "\n":
        e += 1
    out = (cur[:s] + cur[e:]).strip()
    if out:
        with open(dst, "w", encoding="utf-8") as f:
            f.write(out + "\n")
    else:
        os.remove(dst)
PY
        echo "[ROLLBACK] Removed M0 Surface keyboard block from $LIBINPUT_QUIRKS"
    fi
}

install_rollback_helper() {
    mkdir -p "$HOME/.local/bin"
    cat > "$ROLLBACK_CMD" <<EOF
#!/usr/bin/env bash
exec "$REPO_ROOT/deploy/switch-to-m0.sh" --rollback "\$@"
EOF
    chmod +x "$ROLLBACK_CMD"
    echo "[OK] Installed emergency rollback command: $ROLLBACK_CMD"
}

apply_install() {
    check_ready
    echo "== Installing release binaries to /usr/local/bin =="
    sudo install -Dm755 "$RELEASE_DIR/m0-panel" /usr/local/bin/m0-panel
    sudo install -Dm755 "$RELEASE_DIR/m0-xconsoler" /usr/local/bin/m0-xconsoler
    sudo install -Dm755 "$RELEASE_DIR/m0-settings" /usr/local/bin/m0-settings
    sudo install -Dm755 "$RELEASE_DIR/libm0-decor.so" "$DECOR_PLUGIN"
    sudo install -Dm644 "$DECOR_DIR/m0-decor.xml" "$DECOR_META"
    sudo install -Dm755 "$WF_DIR/m0-panel-supervisor.sh" /usr/local/bin/m0-panel-supervisor
    sudo install -Dm755 "$WF_DIR/m0-glass-session.sh" /usr/local/bin/m0-glass-session
    sudo install -Dm755 "$WF_DIR/m0-session-ready.sh" /usr/local/bin/m0-session-ready
    sudo install -Dm755 "$WF_DIR/m0-xconsoler-toggle.sh" /usr/local/bin/m0-xconsoler-toggle
    sudo install -Dm755 "$WF_DIR/m0-fcitx5-launch.sh" /usr/local/bin/m0-fcitx5-launch
    sudo install -Dm755 "$WF_DIR/m0-firefox-launch.sh" /usr/local/bin/m0-firefox-launch
    sudo install -Dm755 "$WF_DIR/m0-chrome-launch.sh" /usr/local/bin/m0-chrome-launch
    sudo install -Dm755 "$WF_DIR/m0-file-manager.sh" /usr/local/bin/m0-file-manager
    sudo install -Dm755 "$WF_DIR/m0-filemanager1-service.py" /usr/local/bin/m0-filemanager1-service
    sudo install -Dm755 "$WF_DIR/m0-notify-dbus-service.sh" /usr/local/bin/m0-notify-dbus-service

    echo "== Installing session desktop entry, icons, backlight udev rule, and wallpaper =="
    sudo install -Dm644 "$WF_DIR/90-m0-backlight.rules" "$BACKLIGHT_RULE"
    sudo udevadm control --reload-rules 2>/dev/null || true
    sudo udevadm trigger --subsystem-match=backlight 2>/dev/null || true
    install_surface_input_quirks
    if ! id -nG "$USER" | grep -qw video; then
        sudo usermod -aG video "$USER"
        echo "[OK] Added $USER to 'video' group for native brightnessctl control (active on next login)"
    fi
    sudo install -Dm644 "$WF_DIR/m0-glass.desktop" /usr/share/wayland-sessions/m0-glass.desktop
    sudo install -Dm644 "$WF_DIR/m0-file-manager.desktop" /usr/share/applications/m0-file-manager.desktop
    sudo install -Dm644 "$WF_DIR/wallpaper.png" /usr/share/m0-shell/wallpaper.png
    sudo install -Dm644 "$WF_DIR/wayfire.ini" /usr/share/m0-shell/wayfire.ini
    sudo install -Dm644 "$WF_DIR/m0-config.toml" /usr/share/m0-shell/m0-config.toml
    sudo install -Dm644 "$REPO_ROOT/deploy/packaging/desktop/m0-settings.desktop" /usr/share/applications/m0-settings.desktop
    # Note: do NOT install a system-wide org.freedesktop.Notifications.service so
    # XFCE's xfce4-notifyd stays conflict-free when switching back to XFCE;
    # Wayfire autostarts m0-panel which owns org.freedesktop.Notifications in-session.
    for icon in m0-xconsoler.svg m0-panel.svg m0-settings.svg; do
        sudo install -Dm644 "$REPO_ROOT/deploy/packaging/icons/$icon" "/usr/share/icons/hicolor/scalable/apps/$icon"
    done

    echo "== Snapshotting existing user configs for lossless rollback =="
    mkdir -p "$HOME/.config/m0" "$HOME/.config/foot" "$HOME/.config/xdg-desktop-portal" "$HOME/.config/fontconfig/conf.d"
    backup_if_exists "$HOME/.config/wayfire.ini" "wayfire.ini"
    backup_if_exists "$HOME/.config/m0/config.toml" "m0-config.toml"
    backup_if_exists "$HOME/.config/foot/foot.ini" "foot.ini"
    backup_if_exists "$HOME/.config/fontconfig/conf.d/64-m0-macos-cjk.conf" "fontconfig-64-m0-macos-cjk.conf"
    backup_if_exists "$HOME/.config/xdg-desktop-portal/m0-wayfire-portals.conf" "m0-wayfire-portals.conf"
    backup_if_exists "$HOME/.config/gtk-3.0/settings.ini" "gtk-3.0-settings.ini"
    backup_if_exists "$HOME/.config/gtk-4.0/settings.ini" "gtk-4.0-settings.ini"
    backup_if_exists "$HOME/.config/gtk-3.0/gtk.css" "gtk-3.0-gtk.css"
    backup_if_exists "$HOME/.config/gtk-4.0/gtk.css" "gtk-4.0-gtk.css"
    backup_if_exists "$HOME/.xprofile" "xprofile"
    backup_if_exists "$HOME/.config/fcitx5/conf/classicui.conf" "fcitx5-classicui.conf"
    backup_if_exists "$HOME/.config/terminator-rust/state.json" "terminator-rust-state.json"
    backup_if_exists "$HOME/.config/mimeapps.list" "mimeapps.list"
    backup_if_exists "$HOME/.local/share/dbus-1/services/org.freedesktop.FileManager1.service" "dbus-FileManager1.service"
    backup_if_exists "$HOME/.local/share/dbus-1/services/org.freedesktop.Notifications.service" "dbus-Notifications.service"
    if [ -f "$HOME/.config/systemd/user/fcitx5.service" ]; then
        backup_if_exists "$HOME/.config/systemd/user/fcitx5.service" "systemd-fcitx5.service"
    fi
    if [ -f "$HOME/.local/share/applications/firefox_firefox.desktop" ] \
        && grep -q 'env GDK_DPI_SCALE=0\.6667 /snap/bin/firefox' "$HOME/.local/share/applications/firefox_firefox.desktop"; then
        backup_if_exists "$HOME/.local/share/applications/firefox_firefox.desktop" "firefox_firefox.desktop"
    fi
    for cdesk in com.google.Chrome.desktop google-chrome.desktop; do
        if [ -f "$HOME/.local/share/applications/$cdesk" ] \
            && grep -q '/usr/bin/google-chrome-stable --force-device-scale-factor=2\.1667' "$HOME/.local/share/applications/$cdesk"; then
            backup_if_exists "$HOME/.local/share/applications/$cdesk" "$cdesk"
        fi
    done
    backup_gsettings_once

    echo "== Installing M0 frosted-glass user configs =="
    install -m644 "$WF_DIR/wayfire.ini" "$HOME/.config/wayfire.ini"
    install -m644 "$WF_DIR/m0-config.toml" "$HOME/.config/m0/config.toml"
    install -m644 "$WF_DIR/foot.ini" "$HOME/.config/foot/foot.ini"
    install -m644 "$WF_DIR/64-m0-macos-cjk.conf" "$HOME/.config/fontconfig/conf.d/64-m0-macos-cjk.conf"
    if command -v fc-cache >/dev/null 2>&1; then
        fc-cache -f >/dev/null 2>&1 || true
    fi
    install -m644 "$WF_DIR/m0-wayfire-portals.conf" "$HOME/.config/xdg-desktop-portal/m0-wayfire-portals.conf"
    # Preserve the user's current XFCE wallpaper when configured; fall back to bundled glass wallpaper.
    local xfce_wp=""
    if [ -f "$HOME/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-desktop.xml" ]; then
        xfce_wp="$(python3 - "$HOME/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-desktop.xml" <<'PY'
import sys, xml.etree.ElementTree as ET
try:
    root = ET.parse(sys.argv[1]).getroot()
    # Prefer monitoreDP-1/workspace0/last-image, else first valid last-image.
    cands = []
    for p in root.iter("property"):
        if p.attrib.get("name") == "monitoreDP-1":
            for sub in p.iter("property"):
                if sub.attrib.get("name") == "last-image" and sub.attrib.get("value"):
                    cands.insert(0, sub.attrib["value"])
                    break
        elif p.attrib.get("name") == "last-image" and p.attrib.get("value"):
            cands.append(p.attrib["value"])
    for c in cands:
        if c:
            print(c)
            break
except Exception:
    pass
PY
)"
    fi
    if [ -n "$xfce_wp" ] && [ -f "$xfce_wp" ]; then
        install -m644 "$xfce_wp" "$HOME/.config/m0/wallpaper.png"
        echo "[OK] Preserved current XFCE wallpaper: $xfce_wp -> $HOME/.config/m0/wallpaper.png"
    else
        install -m644 "$WF_DIR/wallpaper.png" "$HOME/.config/m0/wallpaper.png"
    fi

    echo "== Installing M0 System-Wide Frosted-Glass GTK3/GTK4 Themes =="
    for variant in M0-Glass-Dark M0-Glass-Light; do
        sudo install -Dm644 "$THEMES_DIR/$variant/index.theme" "/usr/share/themes/$variant/index.theme"
        sudo install -Dm644 "$THEMES_DIR/$variant/gtk-3.0/gtk.css" "/usr/share/themes/$variant/gtk-3.0/gtk.css"
        sudo install -Dm644 "$THEMES_DIR/$variant/gtk-4.0/gtk.css" "/usr/share/themes/$variant/gtk-4.0/gtk.css"
    done
    echo "[OK] Installed system themes: /usr/share/themes/M0-Glass-Dark & M0-Glass-Light"

    echo "== Installing M0 Frosted-Glass LightDM Login Theme =="
    sudo install -Dm644 "$GREETER_DIR/M0-Glass-Greeter/index.theme" /usr/share/themes/M0-Glass-Greeter/index.theme
    sudo install -Dm644 "$GREETER_DIR/M0-Glass-Greeter/gtk-3.0/gtk.css" /usr/share/themes/M0-Glass-Greeter/gtk-3.0/gtk.css
    local tmp_bg
    tmp_bg="$(mktemp /tmp/m0-greeter-bg.XXXXXX.png)"
    python3 "$GREETER_DIR/build-greeter-bg.py" "$WF_DIR/wallpaper.png" "$tmp_bg"
    sudo install -Dm644 "$tmp_bg" /usr/share/m0-shell/greeter-wallpaper.png
    rm -f "$tmp_bg"
    sudo install -Dm644 "$GREETER_DIR/90-m0-glass-greeter.conf" "$GREETER_DROPIN"
    echo "[OK] Installed M0 Frosted-Glass LightDM greeter theme ($GREETER_DROPIN)"
    clean_xprofile_scaling_overrides
    clean_gtk3_css_for_unified_fonts
    if [ -f "$HOME/.config/systemd/user/fcitx5.service" ]; then
        install -m644 "$WF_DIR/fcitx5.service" "$HOME/.config/systemd/user/fcitx5.service"
        systemctl --user daemon-reload 2>/dev/null || true
        echo "[OK] Updated systemd user fcitx5.service to Wayland+X11 session-aware launcher (original backed up)"
    fi
    if [ -f "$HOME/.local/share/applications/firefox_firefox.desktop" ] \
        && grep -q 'env GDK_DPI_SCALE=0\.6667 /snap/bin/firefox' "$HOME/.local/share/applications/firefox_firefox.desktop"; then
        python3 - "$HOME/.local/share/applications/firefox_firefox.desktop" <<'PY'
import sys
path = sys.argv[1]
src = open(path, encoding="utf-8").read()
dst = src.replace("env GDK_DPI_SCALE=0.6667 /snap/bin/firefox", "/usr/local/bin/m0-firefox-launch")
if dst != src:
    with open(path, "w", encoding="utf-8") as f:
        f.write(dst)
PY
        echo "[OK] Updated firefox_firefox.desktop to Wayland+X11 session-aware launcher (original backed up)"
    fi
    for cdesk in com.google.Chrome.desktop google-chrome.desktop; do
        if [ -f "$HOME/.local/share/applications/$cdesk" ] \
            && grep -q '/usr/bin/google-chrome-stable --force-device-scale-factor=2\.1667' "$HOME/.local/share/applications/$cdesk"; then
            python3 - "$HOME/.local/share/applications/$cdesk" <<'PY'
import sys
path = sys.argv[1]
src = open(path, encoding="utf-8").read()
dst = src.replace("/usr/bin/google-chrome-stable --force-device-scale-factor=2.1667", "/usr/local/bin/m0-chrome-launch")
if dst != src:
    with open(path, "w", encoding="utf-8") as f:
        f.write(dst)
PY
            echo "[OK] Updated $cdesk to Wayland+X11 session-aware launcher (original backed up)"
        fi
    done

    # Session-aware FileManager1 & Notifications D-Bus overrides + inode/directory MIME default
    # (zero Thunar / xfce4-notifyd / xfconfd activation in Wayland; preserves XFCE under X11).
    mkdir -p "$HOME/.local/share/dbus-1/services"
    printf '[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/local/bin/m0-filemanager1-service\n' \
        > "$HOME/.local/share/dbus-1/services/org.freedesktop.FileManager1.service"
    printf '[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/usr/local/bin/m0-notify-dbus-service\n' \
        > "$HOME/.local/share/dbus-1/services/org.freedesktop.Notifications.service"
    xdg-mime default m0-file-manager.desktop inode/directory 2>/dev/null || true
    echo "[OK] Installed session-aware FileManager1/Notifications D-Bus services & pcmanfm MIME default"
    "$REPO_ROOT/deploy/migrate-xconsoler.sh" --apply
    if [ "${XDG_CURRENT_DESKTOP:-}" = "m0-wayfire" ] && pgrep -u "$(id -u)" -x m0-panel >/dev/null 2>&1; then
        pkill -TERM -u "$(id -u)" -x m0-panel 2>/dev/null || true
        sleep 0.3
        if ! pgrep -u "$(id -u)" -x m0-panel >/dev/null 2>&1; then
            setsid -f /usr/local/bin/m0-panel-supervisor >/dev/null 2>&1 </dev/null
        fi
        echo "[OK] Reloaded running m0-panel with updated binary & Wayfire config"
    fi
    install_rollback_helper

    echo ""
    echo "[DONE] M0 Frosted-Glass Desktop installed cleanly!"
    echo "       Your current XFCE session and LightDM default were NOT changed."
    echo "       To try it: Log out -> select 'M0 Glass Desktop (Wayfire)' in LightDM -> Log in."
    echo "       Emergency exit: Ctrl+Alt+Backspace (back to LightDM) or TTY 'm0-rollback'."
}

get_accounts_xsession() {
    local uid raw=""
    uid="$(id -u)"
    if command -v busctl >/dev/null 2>&1; then
        raw="$(busctl get-property org.freedesktop.Accounts "/org/freedesktop/Accounts/User${uid}" org.freedesktop.Accounts.User XSession 2>/dev/null || true)"
        # Format: s "xubuntu"
        raw="${raw#s \"}"
        raw="${raw%\"}"
    elif command -v gdbus >/dev/null 2>&1; then
        raw="$(gdbus call --system --dest org.freedesktop.Accounts --object-path "/org/freedesktop/Accounts/User${uid}" --method org.freedesktop.DBus.Properties.Get org.freedesktop.Accounts.User XSession 2>/dev/null || true)"
        raw="$(printf '%s' "$raw" | sed -n "s/.*'\([^']*\)'.*/\1/p")"
    fi
    printf '%s' "$raw"
}

get_greeter_last_session() {
    if ! sudo test -f "$GREETER_STATE" 2>/dev/null; then
        return 0
    fi
    sudo python3 - "$GREETER_STATE" <<'PY' 2>/dev/null || true
import configparser, sys
cp = configparser.ConfigParser(interpolation=None)
cp.optionxform = str
cp.read(sys.argv[1], encoding="utf-8")
if cp.has_option("greeter", "last-session"):
    print(cp.get("greeter", "last-session").strip())
PY
}

backup_accounts_session_once() {
    mkdir -p "$BACKUP_DIR"
    if [ ! -f "$BACKUP_DIR/accounts-xsession" ]; then
        local cur_xs
        cur_xs="$(get_accounts_xsession)"
        if [ -n "$cur_xs" ]; then
            printf '%s\n' "$cur_xs" > "$BACKUP_DIR/accounts-xsession"
            echo "[BACKUP] AccountsService XSession ($cur_xs) -> $BACKUP_DIR/accounts-xsession"
        fi
    fi
    if [ ! -f "$BACKUP_DIR/greeter-last-session" ]; then
        local cur_gs
        cur_gs="$(get_greeter_last_session)"
        if [ -n "$cur_gs" ]; then
            printf '%s\n' "$cur_gs" > "$BACKUP_DIR/greeter-last-session"
            echo "[BACKUP] lightdm-gtk-greeter last-session ($cur_gs) -> $BACKUP_DIR/greeter-last-session"
        fi
    fi
}

set_accounts_xsession() {
    local session="$1"
    local uid
    uid="$(id -u)"
    if command -v busctl >/dev/null 2>&1; then
        sudo busctl call org.freedesktop.Accounts "/org/freedesktop/Accounts/User${uid}" org.freedesktop.Accounts.User SetXSession s "$session"
    elif command -v gdbus >/dev/null 2>&1; then
        sudo gdbus call --system --dest org.freedesktop.Accounts --object-path "/org/freedesktop/Accounts/User${uid}" --method org.freedesktop.Accounts.User.SetXSession "$session" >/dev/null
    else
        echo "[WARN] Neither busctl nor gdbus found; could not update AccountsService XSession" >&2
        return 1
    fi
    echo "[OK] AccountsService XSession for $USER -> $session"
}

set_greeter_last_session() {
    local session="$1"
    if ! sudo test -f "$GREETER_STATE" 2>/dev/null; then
        return 0
    fi
    sudo python3 - "$GREETER_STATE" "$USER" "$session" <<'PY'
import configparser, sys
path, target_user, session = sys.argv[1:4]
cp = configparser.ConfigParser(interpolation=None)
cp.optionxform = str
cp.read(path, encoding="utf-8")
if not cp.has_section("greeter"):
    cp.add_section("greeter")
last_user = cp.get("greeter", "last-user", fallback="").strip()
if not last_user or last_user == target_user:
    cp.set("greeter", "last-session", session)
    with open(path, "r+", encoding="utf-8") as f:
        f.seek(0)
        cp.write(f, space_around_delimiters=False)
        f.truncate()
PY
    echo "[OK] lightdm-gtk-greeter last-session -> $session"
}

fallback_session_from_dmrc() {
    if [ -f "$BACKUP_DIR/dmrc" ]; then
        sed -n 's/^Session=//p' "$BACKUP_DIR/dmrc" | head -n1
    fi
}

set_lightdm_default() {
    apply_install
    sudo mkdir -p /etc/lightdm/lightdm.conf.d
    printf '[Seat:*]\nuser-session=m0-glass\n' | sudo tee "$LIGHTDM_DROPIN" >/dev/null
    backup_if_exists "$HOME/.dmrc" "dmrc"
    printf '[Desktop]\nSession=m0-glass\n' > "$HOME/.dmrc"
    backup_accounts_session_once
    set_accounts_xsession "m0-glass"
    set_greeter_last_session "m0-glass"
    echo "[DONE] LightDM default, AccountsService XSession, greeter state, and ~/.dmrc set to m0-glass (XFCE remains selectable in LightDM menu)."
}

restore_file() {
    local name="$1"
    local dst="$2"
    if [ -f "$BACKUP_DIR/$name" ]; then
        mkdir -p "$(dirname "$dst")"
        cp -a "$BACKUP_DIR/$name" "$dst"
        echo "[ROLLBACK] Restored $dst"
    elif [ -f "$BACKUP_DIR/$name.absent" ]; then
        rm -f "$dst"
        echo "[ROLLBACK] Removed newly created $dst"
    fi
}

rollback() {
    if [ -f "$LIGHTDM_DROPIN" ]; then
        sudo rm -f "$LIGHTDM_DROPIN"
        echo "[ROLLBACK] Removed $LIGHTDM_DROPIN"
    fi
    if [ -f "$GREETER_DROPIN" ]; then
        sudo rm -f "$GREETER_DROPIN"
        echo "[ROLLBACK] Removed $GREETER_DROPIN"
    fi
    if [ -f "$BACKLIGHT_RULE" ]; then
        sudo rm -f "$BACKLIGHT_RULE"
        sudo udevadm control --reload-rules 2>/dev/null || true
        echo "[ROLLBACK] Removed $BACKLIGHT_RULE"
    fi
    remove_surface_input_quirks
    if [ -f "$DECOR_PLUGIN" ] || [ -f "$DECOR_META" ]; then
        sudo rm -f "$DECOR_PLUGIN" "$DECOR_META"
        echo "[ROLLBACK] Removed m0-decor Wayfire plugin & metadata"
    fi
    restore_file "wayfire.ini" "$HOME/.config/wayfire.ini"
    restore_file "m0-config.toml" "$HOME/.config/m0/config.toml"
    restore_file "foot.ini" "$HOME/.config/foot/foot.ini"
    restore_file "fontconfig-64-m0-macos-cjk.conf" "$HOME/.config/fontconfig/conf.d/64-m0-macos-cjk.conf"
    if command -v fc-cache >/dev/null 2>&1; then
        fc-cache -f >/dev/null 2>&1 || true
    fi
    restore_file "m0-wayfire-portals.conf" "$HOME/.config/xdg-desktop-portal/m0-wayfire-portals.conf"
    restore_file "gtk-3.0-settings.ini" "$HOME/.config/gtk-3.0/settings.ini"
    restore_file "gtk-4.0-settings.ini" "$HOME/.config/gtk-4.0/settings.ini"
    restore_file "gtk-3.0-gtk.css" "$HOME/.config/gtk-3.0/gtk.css"
    restore_file "gtk-4.0-gtk.css" "$HOME/.config/gtk-4.0/gtk.css"
    restore_file "xprofile" "$HOME/.xprofile"
    restore_file "fcitx5-classicui.conf" "$HOME/.config/fcitx5/conf/classicui.conf"
    restore_file "terminator-rust-state.json" "$HOME/.config/terminator-rust/state.json"
    restore_file "mimeapps.list" "$HOME/.config/mimeapps.list"
    restore_file "dbus-FileManager1.service" "$HOME/.local/share/dbus-1/services/org.freedesktop.FileManager1.service"
    restore_file "dbus-Notifications.service" "$HOME/.local/share/dbus-1/services/org.freedesktop.Notifications.service"
    if [ -f "$BACKUP_DIR/systemd-fcitx5.service" ]; then
        restore_file "systemd-fcitx5.service" "$HOME/.config/systemd/user/fcitx5.service"
        systemctl --user daemon-reload 2>/dev/null || true
    fi
    if [ -f "$BACKUP_DIR/firefox_firefox.desktop" ]; then
        restore_file "firefox_firefox.desktop" "$HOME/.local/share/applications/firefox_firefox.desktop"
    fi
    for cdesk in com.google.Chrome.desktop google-chrome.desktop; do
        if [ -f "$BACKUP_DIR/$cdesk" ]; then
            restore_file "$cdesk" "$HOME/.local/share/applications/$cdesk"
        fi
    done
    restore_file "dmrc" "$HOME/.dmrc"

    local fallback_sess restore_xs restore_gs cur_xs cur_gs
    fallback_sess="$(fallback_session_from_dmrc)"
    fallback_sess="${fallback_sess:-xubuntu}"

    if [ -f "$BACKUP_DIR/accounts-xsession" ]; then
        restore_xs="$(tr -d '\r\n' < "$BACKUP_DIR/accounts-xsession")"
        if [ -n "$restore_xs" ]; then
            set_accounts_xsession "$restore_xs" || true
        fi
    else
        cur_xs="$(get_accounts_xsession)"
        if [ "$cur_xs" = "m0-glass" ]; then
            set_accounts_xsession "$fallback_sess" || true
        fi
    fi

    if [ -f "$BACKUP_DIR/greeter-last-session" ]; then
        restore_gs="$(tr -d '\r\n' < "$BACKUP_DIR/greeter-last-session")"
        if [ -n "$restore_gs" ]; then
            set_greeter_last_session "$restore_gs" || true
        fi
    else
        cur_gs="$(get_greeter_last_session)"
        if [ "$cur_gs" = "m0-glass" ]; then
            set_greeter_last_session "$fallback_sess" || true
        fi
    fi

    if [ -f "$BACKUP_DIR/gsettings-fonts.env" ] && command -v gsettings >/dev/null 2>&1; then
        while IFS='=' read -r key val; do
            [ -n "$key" ] && [ -n "$val" ] || continue
            gsettings set org.gnome.desktop.interface "$key" "$val" 2>/dev/null || true
        done < "$BACKUP_DIR/gsettings-fonts.env"
        echo "[ROLLBACK] Restored gsettings org.gnome.desktop.interface"
    fi

    echo "[DONE] Rollback complete. XFCE remains the default session in LightDM."
}

case "${1:-}" in
    --check) check_ready ;;
    --migrate-dry-run) "$REPO_ROOT/deploy/migrate-xconsoler.sh" --dry-run ;;
    --apply) apply_install ;;
    --set-default) set_lightdm_default ;;
    --rollback) rollback ;;
    *) usage; exit 1 ;;
esac
