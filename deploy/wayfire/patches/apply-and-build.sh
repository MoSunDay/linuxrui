#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WAYFIRE_SRC="${WAYFIRE_SRC:-$HOME/.cache/m0-wayfire-0.11/wayfire}"
PREFIX="${WAYFIRE_PREFIX:-/opt/wayfire-0.11}"
MODE="--build-only"
STAGE_DIR=""

cleanup_stage() {
    if [ -n "$STAGE_DIR" ] && [ -d "$STAGE_DIR" ]; then
        rm -rf "$STAGE_DIR"
    fi
}

usage() {
    cat <<'EOF'
Usage: apply-and-build.sh [--apply-only | --build-only | --install]

Environment:
  WAYFIRE_SRC     Wayfire v0.11.0 source checkout (default: ~/.cache/m0-wayfire-0.11/wayfire)
  WAYFIRE_PREFIX  Install prefix (default: /opt/wayfire-0.11)
EOF
}

parse_args() {
    case "${1:-}" in
        ""|--build-only) MODE="--build-only" ;;
        --apply-only) MODE="--apply-only" ;;
        --install) MODE="--install" ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
}

apply_patch_idempotent() {
    local repo="$1"
    local patch_file="$2"
    local name
    name="$(basename "$patch_file")"

    if git -C "$repo" apply --reverse --check "$patch_file" 2>/dev/null; then
        echo "[skip] already applied: $name"
        return 0
    fi
    git -C "$repo" apply --check "$patch_file"
    git -C "$repo" apply "$patch_file"
    echo "[ok]   applied: $name"
}

apply_all_patches() {
    local p
    for p in "$SCRIPT_DIR"/[0-9][0-9][0-9][0-9]-*.patch; do
        apply_patch_idempotent "$WAYFIRE_SRC" "$p"
    done
}

build_targets() {
    local build_dir="$WAYFIRE_SRC/build"
    if [ ! -f "$build_dir/build.ninja" ]; then
        echo "ERROR: Meson build directory not configured at $build_dir" >&2
        exit 1
    fi
    ninja -C "$build_dir" src/wayfire plugins/protocols/libinput-method-v1.so
}

install_atomically() {
    local build_dir="$WAYFIRE_SRC/build"
    STAGE_DIR="$(mktemp -d /tmp/wf-stage-XXXXXX)"
    trap cleanup_stage EXIT

    meson install -C "$build_dir" --no-rebuild --destdir "$STAGE_DIR" >/dev/null

    local bin_rel="bin/wayfire"
    local plugin_rel="lib/x86_64-linux-gnu/wayfire/libinput-method-v1.so"

    sudo install -m 755 "$STAGE_DIR$PREFIX/$bin_rel" "$PREFIX/$bin_rel.new"
    sudo install -m 755 "$STAGE_DIR$PREFIX/$plugin_rel" "$PREFIX/$plugin_rel.new"
    sudo mv -f "$PREFIX/$bin_rel.new" "$PREFIX/$bin_rel"
    sudo mv -f "$PREFIX/$plugin_rel.new" "$PREFIX/$plugin_rel"

    sha256sum "$PREFIX/$bin_rel" "$PREFIX/$plugin_rel"
    echo "[ok]   installed atomically to $PREFIX (log out and back in to activate)"
}

main() {
    parse_args "$@"
    if [ ! -d "$WAYFIRE_SRC/.git" ]; then
        echo "ERROR: Wayfire checkout not found at $WAYFIRE_SRC" >&2
        exit 1
    fi

    apply_all_patches
    [ "$MODE" = "--apply-only" ] && return 0

    build_targets
    [ "$MODE" = "--build-only" ] && return 0

    install_atomically
}

main "$@"
