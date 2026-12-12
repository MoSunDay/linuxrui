#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SRC="${ROOT_DIR}/deploy/m0-decor/m0_decor.cpp"
RUST_LIB="${ROOT_DIR}/target/release/libm0_decor_core.a"
WAYFIRE_PREFIX="${WAYFIRE_PREFIX:-}"
OUT="${OUT:-${ROOT_DIR}/target/release/libm0-decor.so}"

if [[ ! -f "${RUST_LIB}" ]]; then
    echo "Building m0-decor-core (release)..." >&2
    cargo build --release -p m0-decor-core --manifest-path "${ROOT_DIR}/Cargo.toml"
fi

EXTRA_LDFLAGS=()
if [[ -n "${WAYFIRE_PREFIX}" ]]; then
    export PKG_CONFIG_PATH="${WAYFIRE_PREFIX}/lib/x86_64-linux-gnu/pkgconfig:${WAYFIRE_PREFIX}/lib/pkgconfig:${WAYFIRE_PREFIX}/share/pkgconfig${PKG_CONFIG_PATH:+:${PKG_CONFIG_PATH}}"
    EXTRA_LDFLAGS+=(
        "-Wl,-rpath,${WAYFIRE_PREFIX}/lib/x86_64-linux-gnu:${WAYFIRE_PREFIX}/lib"
    )
    # Link against the prefix's wlroots & wf-config libs to lock ABI resolution.
    # shellcheck disable=SC2207
    WF_LIBS=($(pkg-config --libs-only-L wayfire wf-config) $(pkg-config --libs-only-l wayfire wf-config | tr ' ' '\n' | grep -E '^-l(wlroots|wf-config|wayland-server)' || true))
    EXTRA_LDFLAGS+=("${WF_LIBS[@]}")
fi

WF_CFLAGS="$(pkg-config --cflags wayfire wf-config)"
# shellcheck disable=SC2086
g++ -O2 -std=c++17 -fPIC -shared -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -DWAYFIRE_PLUGIN \
    ${WF_CFLAGS} \
    "${SRC}" \
    "${RUST_LIB}" \
    -Wl,--gc-sections \
    -Wl,--exclude-libs,ALL \
    -Wl,-Bsymbolic \
    "${EXTRA_LDFLAGS[@]}" \
    -lpthread -ldl -lm \
    -o "${OUT}"

strip --strip-unneeded "${OUT}"
echo "Built ${OUT} ($(du -h "${OUT}" | awk '{print $1}'))"
