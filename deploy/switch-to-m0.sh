#!/usr/bin/env bash
# Staged, reversible deployment & session switch script for M0 Frosted-Glass Desktop.
# Does NOT touch the currently running XFCE session until explicitly run with --apply.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_DIR="$REPO_ROOT/target/release"
WF_DIR="$REPO_ROOT/deploy/wayfire"
BACKUP_DIR="$HOME/.local/share/m0-shell-backup"
LIGHTDM_DROPIN="/etc/lightdm/lightdm.conf.d/90-m0-glass.conf"
ROLLBACK_CMD="$HOME/.local/bin/m0-rollback"

usage() {
    cat <<'EOF'
Usage: deploy/switch-to-m0.sh <command>

Commands:
  --check        Verify release binaries, Wayfire, and staged configs (read-only)
  --apply        Install m0-shell binaries, Wayfire/foot/m0 frosted-glass configs,
                 snapshot existing host font/GTK/fcitx5 configs for lossless rollback,
                 install ~/.local/bin/m0-rollback, and register LightDM Wayland session
                 "M0 Glass Desktop (Wayfire)" (keeps XFCE as default fallback in LightDM)
  --set-default  Same as --apply, plus set LightDM default user-session to m0-glass
  --rollback     Remove LightDM default override and restore all backed-up user configs
EOF
}

check_ready() {
    local missing=0
    for bin in m0-panel m0-launcher m0-settings; do
        if [ ! -x "$RELEASE_DIR/$bin" ]; then
            echo "[MISSING] $RELEASE_DIR/$bin (build release binaries first)" >&2
            missing=1
        else
            echo "[OK] binary: $RELEASE_DIR/$bin ($(stat -c%s "$RELEASE_DIR/$bin") bytes)"
        fi
    done
    for tool in wayfire Xwayland swaybg swaylock swayidle foot grim slurp wl-copy brightnessctl xsettingsd; do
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
    for asset in wayfire.ini foot.ini m0-config.toml m0-glass-session.sh m0-panel-supervisor.sh m0-glass.desktop m0-wayfire-portals.conf wallpaper.png; do
        if [ -f "$WF_DIR/$asset" ]; then
            echo "[OK] asset:  $WF_DIR/$asset"
        else
            echo "[MISSING] asset: $WF_DIR/$asset" >&2
            missing=1
        fi
    done
    return "$missing"
}

backup_if_exists() {
    local src="$1"
    local name="$2"
    mkdir -p "$BACKUP_DIR"
    if [ -f "$src" ]; then
        if [ ! -f "$BACKUP_DIR/$name" ]; then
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
    if [ -f "$snap" ] || ! command -v gsettings >/dev/null 2>&1; then
        return 0
    fi
    {
        for key in font-name document-font-name monospace-font-name icon-theme text-scaling-factor color-scheme; do
            val="$(gsettings get org.gnome.desktop.interface "$key" 2>/dev/null || true)"
            if [ -n "$val" ]; then
                printf '%s=%s\n' "$key" "$val"
            fi
        done
    } > "$snap"
    echo "[BACKUP] gsettings org.gnome.desktop.interface -> $snap"
}

# Remove generic GTK3 menu/headerbar hardcoded 6.5pt overrides (XFCE GDK_SCALE=2 workaround)
# while preserving XFCE-only selectors (#XfcePanelWindow, #whiskermenu-window).
# Original gtk.css is backed up first and restored verbatim by --rollback.
clean_gtk3_css_for_unified_fonts() {
    local css="$HOME/.config/gtk-3.0/gtk.css"
    [ -f "$css" ] || return 0
    if grep -q 'font-size: 6\.5pt' "$css" && grep -qE '^menu,|^headerbar,' "$css"; then
        python3 - "$css" <<'PY'
import re, sys
path = sys.argv[1]
src = open(path, encoding="utf-8").read()
# Keep XFCE-specific blocks (#XfcePanelWindow / #whiskermenu-window), drop generic menu/headerbar overrides.
blocks = re.split(r'\n\s*\n', src.strip())
kept = []
for blk in blocks:
    if any(tok in blk for tok in ("#XfcePanelWindow", ".xfce4-panel", "#whiskermenu-window")):
        kept.append(blk)
header = "/* Generic menu/headerbar 6.5pt overrides paused by m0-shell unified font sync.\n   Run `m0-rollback` to restore the original gtk.css verbatim. */\n\n"
with open(path, "w", encoding="utf-8") as f:
    f.write(header + "\n\n".join(kept) + ("\n" if kept else ""))
PY
        echo "[PATCH] Cleaned generic 6.5pt menu/headerbar overrides in $css (XFCE rules kept, original backed up)"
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
    sudo install -Dm755 "$RELEASE_DIR/m0-launcher" /usr/local/bin/m0-launcher
    sudo install -Dm755 "$RELEASE_DIR/m0-settings" /usr/local/bin/m0-settings
    sudo install -Dm755 "$WF_DIR/m0-panel-supervisor.sh" /usr/local/bin/m0-panel-supervisor
    sudo install -Dm755 "$WF_DIR/m0-glass-session.sh" /usr/local/bin/m0-glass-session

    echo "== Installing session desktop entry, icons, and wallpaper =="
    sudo install -Dm644 "$WF_DIR/m0-glass.desktop" /usr/share/wayland-sessions/m0-glass.desktop
    sudo install -Dm644 "$WF_DIR/wallpaper.png" /usr/share/m0-shell/wallpaper.png
    sudo install -Dm644 "$WF_DIR/wayfire.ini" /usr/share/m0-shell/wayfire.ini
    sudo install -Dm644 "$WF_DIR/m0-config.toml" /usr/share/m0-shell/m0-config.toml
    sudo install -Dm644 "$REPO_ROOT/deploy/packaging/desktop/m0-settings.desktop" /usr/share/applications/m0-settings.desktop
    # Note: do NOT install a system-wide org.freedesktop.Notifications.service so
    # XFCE's xfce4-notifyd stays conflict-free when switching back to XFCE;
    # Wayfire autostarts m0-panel which owns org.freedesktop.Notifications in-session.
    for icon in m0-launcher.svg m0-panel.svg m0-settings.svg; do
        sudo install -Dm644 "$REPO_ROOT/deploy/packaging/icons/$icon" "/usr/share/icons/hicolor/scalable/apps/$icon"
    done

    echo "== Snapshotting existing user configs for lossless rollback =="
    mkdir -p "$HOME/.config/m0" "$HOME/.config/foot" "$HOME/.config/xdg-desktop-portal"
    backup_if_exists "$HOME/.config/wayfire.ini" "wayfire.ini"
    backup_if_exists "$HOME/.config/m0/config.toml" "m0-config.toml"
    backup_if_exists "$HOME/.config/foot/foot.ini" "foot.ini"
    backup_if_exists "$HOME/.config/xdg-desktop-portal/m0-wayfire-portals.conf" "m0-wayfire-portals.conf"
    backup_if_exists "$HOME/.config/gtk-3.0/settings.ini" "gtk-3.0-settings.ini"
    backup_if_exists "$HOME/.config/gtk-4.0/settings.ini" "gtk-4.0-settings.ini"
    backup_if_exists "$HOME/.config/gtk-3.0/gtk.css" "gtk-3.0-gtk.css"
    backup_if_exists "$HOME/.config/fcitx5/conf/classicui.conf" "fcitx5-classicui.conf"
    backup_if_exists "$HOME/.config/terminator-rust/state.json" "terminator-rust-state.json"
    backup_gsettings_once

    echo "== Installing M0 frosted-glass user configs =="
    install -m644 "$WF_DIR/wayfire.ini" "$HOME/.config/wayfire.ini"
    install -m644 "$WF_DIR/m0-config.toml" "$HOME/.config/m0/config.toml"
    install -m644 "$WF_DIR/foot.ini" "$HOME/.config/foot/foot.ini"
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
    clean_gtk3_css_for_unified_fonts
    install_rollback_helper

    echo ""
    echo "[DONE] M0 Frosted-Glass Desktop installed cleanly!"
    echo "       Your current XFCE session and LightDM default were NOT changed."
    echo "       To try it: Log out -> select 'M0 Glass Desktop (Wayfire)' in LightDM -> Log in."
    echo "       Emergency exit: Ctrl+Alt+Backspace (back to LightDM) or TTY 'm0-rollback'."
}

set_lightdm_default() {
    apply_install
    sudo mkdir -p /etc/lightdm/lightdm.conf.d
    printf '[Seat:*]\nuser-session=m0-glass\n' | sudo tee "$LIGHTDM_DROPIN" >/dev/null
    backup_if_exists "$HOME/.dmrc" "dmrc"
    printf '[Desktop]\nSession=m0-glass\n' > "$HOME/.dmrc"
    echo "[DONE] LightDM default session and ~/.dmrc set to m0-glass (XFCE remains selectable in LightDM menu)."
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
    restore_file "wayfire.ini" "$HOME/.config/wayfire.ini"
    restore_file "m0-config.toml" "$HOME/.config/m0/config.toml"
    restore_file "foot.ini" "$HOME/.config/foot/foot.ini"
    restore_file "m0-wayfire-portals.conf" "$HOME/.config/xdg-desktop-portal/m0-wayfire-portals.conf"
    restore_file "gtk-3.0-settings.ini" "$HOME/.config/gtk-3.0/settings.ini"
    restore_file "gtk-4.0-settings.ini" "$HOME/.config/gtk-4.0/settings.ini"
    restore_file "gtk-3.0-gtk.css" "$HOME/.config/gtk-3.0/gtk.css"
    restore_file "fcitx5-classicui.conf" "$HOME/.config/fcitx5/conf/classicui.conf"
    restore_file "terminator-rust-state.json" "$HOME/.config/terminator-rust/state.json"
    restore_file "dmrc" "$HOME/.dmrc"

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
    --apply) apply_install ;;
    --set-default) set_lightdm_default ;;
    --rollback) rollback ;;
    *) usage; exit 1 ;;
esac
