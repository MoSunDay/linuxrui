#!/usr/bin/env bash
# Idempotent retirement of the legacy X11/XWayland spacelaunch stack
# (xcspace.service, xconsoler-super-space.desktop, spcrelay, spacelaunch-autoclose.py)
# when upgrading to native Wayland pure-CUI m0-xconsoler.
#
# HARD INVARIANT: NEVER modifies, overwrites, or deletes ~/xconsoler/store.json,
# ~/xconsoler/app-scan.json, ~/.config/xconsoler/store.json, or any user backup.
set -euo pipefail

MODE="dry-run"
case "${1:-}" in
    --dry-run|"") MODE="dry-run" ;;
    --apply) MODE="apply" ;;
    -h|--help)
        cat <<'EOF'
Usage: deploy/migrate-xconsoler.sh [--dry-run|--apply]
  --dry-run  Print planned migration actions without modifying files/services (default)
  --apply    Stop/disable legacy xcspace units, archive autostart entry (.migrated-bak),
             and stop legacy spcrelay/spacelaunch-autoclose processes (preserves store.json)
EOF
        exit 0
        ;;
    *)
        echo "migrate-xconsoler: unknown argument '$1' (expected --dry-run or --apply)" >&2
        exit 2
        ;;
esac

log_action() {
    if [ "$MODE" = "dry-run" ]; then
        printf '[DRY-RUN] %s\n' "$*"
    else
        printf '[MIGRATE] %s\n' "$*"
    fi
}

archive_once() {
    local src="$1"
    local bak="${src}.migrated-bak"
    if [ ! -e "$src" ] && [ ! -L "$src" ]; then
        if [ -e "$bak" ]; then
            echo "[OK] Already archived: $bak"
        else
            echo "[SKIP] Not present: $src"
        fi
        return 0
    fi
    if [ -e "$bak" ]; then
        log_action "Backup already exists ($bak); keeping existing archive and removing duplicate trigger $src"
        if [ "$MODE" = "apply" ]; then
            rm -f "$src"
        fi
        return 0
    fi
    log_action "Archive $src -> $bak"
    if [ "$MODE" = "apply" ]; then
        mv "$src" "$bak"
    fi
}

retire_systemd_units() {
    if [ "${M0_MIGRATE_NO_SYSTEMCTL:-0}" = "1" ] || ! command -v systemctl >/dev/null 2>&1; then
        echo "[SKIP] systemctl --user skipped"
        return 0
    fi
    for unit in xcspace.service xcspace.scope; do
        log_action "systemctl --user stop/disable $unit (best-effort)"
        if [ "$MODE" = "apply" ]; then
            systemctl --user stop "$unit" 2>/dev/null || true
            systemctl --user disable "$unit" 2>/dev/null || true
        fi
    done
    if [ "$MODE" = "apply" ]; then
        systemctl --user daemon-reload 2>/dev/null || true
    fi
}

stop_legacy_daemons() {
    if [ "${M0_MIGRATE_NO_KILL:-0}" = "1" ]; then
        echo "[SKIP] legacy process stop skipped"
        return 0
    fi
    local pat
    for pat in '(^|/)spcrelay([[:space:]]|$)' 'spacelaunch-autoclose\.py'; do
        if command -v pgrep >/dev/null 2>&1 && pgrep -u "$(id -u)" -f "$pat" >/dev/null 2>&1; then
            log_action "Terminate legacy process matching: $pat"
            if [ "$MODE" = "apply" ]; then
                pkill -TERM -u "$(id -u)" -f "$pat" 2>/dev/null || true
            fi
        else
            echo "[OK] No running legacy process matching: $pat"
        fi
    done
}

verify_user_data_preserved() {
    local p
    for p in \
        "$HOME/xconsoler/store.json" \
        "$HOME/xconsoler/app-scan.json" \
        "$HOME/.config/xconsoler/store.json"; do
        if [ -f "$p" ]; then
            echo "[PRESERVED] $p ($(stat -c%s "$p") bytes, untouched)"
        fi
    done
}

echo "== m0-xconsoler legacy spacelaunch migration (mode=$MODE, HOME=$HOME) =="
retire_systemd_units
archive_once "$HOME/.config/autostart/xconsoler-super-space.desktop"
archive_once "$HOME/.config/systemd/user/xcspace.service"
stop_legacy_daemons
verify_user_data_preserved
echo "== Migration check complete ($MODE) =="
