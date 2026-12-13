#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WAYFIRE_BIN="${WAYFIRE_BIN:-/opt/wayfire-0.11/bin/wayfire}"
WAYFIRE_PLUGIN_PATH_OVERRIDE="${WAYFIRE_PLUGIN_PATH_OVERRIDE:-}"
WAYFIRE_SRC="${WAYFIRE_SRC:-$HOME/.cache/m0-wayfire-0.11/wayfire}"
WF_PID=""
WORK_DIR=""

cleanup() {
    if [ -n "$WF_PID" ] && kill -0 "$WF_PID" 2>/dev/null; then
        kill "$WF_PID" 2>/dev/null || true
        wait "$WF_PID" 2>/dev/null || true
    fi
    if [ -n "$WORK_DIR" ] && [ -d "$WORK_DIR" ]; then
        rm -rf "$WORK_DIR"
    fi
}

find_vkbd_xml() {
    local candidates=(
        "${VKBD_XML:-}"
        "$WAYFIRE_SRC/subprojects/wlroots/protocol/virtual-keyboard-unstable-v1.xml"
        "/usr/share/wlr-protocols/unstable/virtual-keyboard-unstable-v1.xml"
    )
    local p
    for p in "${candidates[@]}"; do
        if [ -n "$p" ] && [ -f "$p" ]; then
            printf '%s\n' "$p"
            return 0
        fi
    done
    echo "ERROR: virtual-keyboard-unstable-v1.xml not found (set VKBD_XML or WAYFIRE_SRC)" >&2
    return 1
}

generate_protocols() {
    local out_dir="$1"
    local vkbd_xml="$2"
    mkdir -p "$out_dir/proto"

    wayland-scanner client-header /usr/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml "$out_dir/proto/xdg-shell-client-protocol.h"
    wayland-scanner private-code  /usr/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml "$out_dir/proto/xdg-shell-protocol.c"
    wayland-scanner client-header "$vkbd_xml" "$out_dir/proto/virtual-keyboard-v1-client.h"
    wayland-scanner private-code  "$vkbd_xml" "$out_dir/proto/virtual-keyboard-v1.c"
    wayland-scanner client-header /usr/share/wayland-protocols/unstable/input-method/input-method-unstable-v1.xml "$out_dir/proto/input-method-v1-client.h"
    wayland-scanner private-code  /usr/share/wayland-protocols/unstable/input-method/input-method-unstable-v1.xml "$out_dir/proto/input-method-v1.c"
    wayland-scanner client-header /usr/share/wayland-protocols/unstable/text-input/text-input-unstable-v3.xml "$out_dir/proto/text-input-v3-client.h"
    wayland-scanner private-code  /usr/share/wayland-protocols/unstable/text-input/text-input-unstable-v3.xml "$out_dir/proto/text-input-v3.c"
    wayland-scanner client-header /usr/share/wayland-protocols/unstable/text-input/text-input-unstable-v1.xml "$out_dir/proto/text-input-v1-client.h"
    wayland-scanner private-code  /usr/share/wayland-protocols/unstable/text-input/text-input-unstable-v1.xml "$out_dir/proto/text-input-v1.c"
}

build_clients() {
    local work_dir="$1"
    local proto_srcs=(
        "$work_dir/proto/xdg-shell-protocol.c"
        "$work_dir/proto/virtual-keyboard-v1.c"
        "$work_dir/proto/input-method-v1.c"
        "$work_dir/proto/text-input-v3.c"
        "$work_dir/proto/text-input-v1.c"
    )
    local cflags=(-O2 -Wall -Wextra -Werror -Wno-unused-parameter -I"$work_dir" -I"$SCRIPT_DIR" $(pkg-config --cflags wayland-client xkbcommon))
    local libs=($(pkg-config --libs wayland-client xkbcommon))

    gcc "${cflags[@]}" "$SCRIPT_DIR/test_seat_vkbd.c" "${proto_srcs[@]}" "${libs[@]}" -o "$work_dir/test_seat_vkbd"
    gcc "${cflags[@]}" "$SCRIPT_DIR/test_im_v1.c" "${proto_srcs[@]}" "${libs[@]}" -o "$work_dir/test_im_v1"
}

main() {
    local vkbd_xml runtime_dir sock=""
    vkbd_xml="$(find_vkbd_xml)"
    WORK_DIR="$(mktemp -d /tmp/wf-input-verify-XXXXXX)"
    runtime_dir="$WORK_DIR/run"
    mkdir -p "$runtime_dir"
    chmod 700 "$runtime_dir"
    trap cleanup EXIT

    generate_protocols "$WORK_DIR" "$vkbd_xml"
    build_clients "$WORK_DIR"

    cat > "$WORK_DIR/wayfire-test.ini" <<'EOF'
[core]
plugins = input-method-v1 place
xwayland = false

[input-method-v1]
enable_text_input_v1 = true
enable_text_input_v3 = true

[workarounds]
enable_input_method_v2 = false
EOF

    local env_cmd=(env -u WAYLAND_DISPLAY -u DISPLAY -u LD_LIBRARY_PATH)
    if [ -z "$WAYFIRE_PLUGIN_PATH_OVERRIDE" ]; then
        env_cmd+=(-u WAYFIRE_PLUGIN_PATH)
    fi
    env_cmd+=(XDG_RUNTIME_DIR="$runtime_dir"
        WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman)
    if [ -n "$WAYFIRE_PLUGIN_PATH_OVERRIDE" ]; then
        env_cmd+=(WAYFIRE_PLUGIN_PATH="$WAYFIRE_PLUGIN_PATH_OVERRIDE")
    fi

    "${env_cmd[@]}" "$WAYFIRE_BIN" -d -c "$WORK_DIR/wayfire-test.ini" >"$WORK_DIR/wayfire.log" 2>&1 &
    WF_PID=$!

    for _ in $(seq 1 50); do
        if ! kill -0 "$WF_PID" 2>/dev/null; then
            echo "Headless Wayfire exited early:" >&2
            cat "$WORK_DIR/wayfire.log" >&2
            exit 1
        fi
        for s in "$runtime_dir"/wayland-*; do
            if [ -S "$s" ]; then
                sock="$(basename "$s")"
                break 2
            fi
        done
        sleep 0.1
    done

    if [ -z "$sock" ]; then
        echo "Timed out waiting for headless Wayfire socket" >&2
        cat "$WORK_DIR/wayfire.log" >&2
        exit 1
    fi

    echo "Headless Wayfire up on $runtime_dir/$sock (PID $WF_PID, bin=$WAYFIRE_BIN)"
    XDG_RUNTIME_DIR="$runtime_dir" WAYLAND_DISPLAY="$sock" "$WORK_DIR/test_seat_vkbd"
    XDG_RUNTIME_DIR="$runtime_dir" WAYLAND_DISPLAY="$sock" "$WORK_DIR/test_im_v1"
    echo "VERIFICATION COMPLETE"
}

main "$@"
