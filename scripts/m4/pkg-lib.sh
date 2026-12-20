#!/usr/bin/env bash
# Shared helpers for the m0-shell packaging scripts (T6.6 scaffolding).
# Sourced (never executed directly) by pkg-build.sh / pkg-verify.sh.
# Pure functions only: state enters via arguments/env, leaves via stdout.
set -euo pipefail

# Canonical package identity. The user-facing name "m0-shell" is the
# option ADR 0009 left open for M4 packaging: one package carries all
# three components because plan §10.3 ships them as a single
# deployment list; the binary names are m0-panel/m0-xconsoler/m0-settings
# (m0-xconsoler supersedes legacy Slint m0-launcher).
M4_PKG_NAME=m0-shell
M4_PKG_BINARIES="m0-xconsoler m0-panel m0-settings"
M4_PKG_SCRIPTS="m0-glass-session m0-panel-supervisor m0-session-ready m0-xconsoler-toggle"

# ---- version policy (single source; rationale in deploy/README.md) ----
# Resolution order for the package version:
#   1. $PKG_VER (env override) — must match ^[0-9]+\.[0-9]+\.[0-9]+$
#   2. nearest `v*` git tag: `git describe --tags --abbrev=0 --match 'v*'`
#      with the leading v and any -mN milestone suffix stripped
#      (v1.2.0-m3 -> 1.2.0; milestone-suffixed dev states inherit the
#      milestone's version until the next release tag lands)
#   3. otherwise FAIL (return 2, reason on stderr). No silent fallback:
#      the former hard-coded 1.2.0 turned the first T7 run into a wrong
#      1.2.0-1 package built from the 1.3.0 tree, and a clone without
#      tags (shallow, none fetched) would do the same silently; such a
#      tree must set PKG_VER explicitly.
# [workspace.package] version in Cargo.toml (0.1.0) is deliberately
# NOT read: it is a pre-release placeholder never bumped through
# M1-M3 — the v* tag line is the actual release history. When M4
# bumps and tags v1.3.0*, rule 2 picks that up with no script change;
# preview the bump early with PKG_VER=1.3.0.

m4_pkg_version() {  # <repo-dir> -> X.Y.Z; rc 2 when it cannot be derived
  local repo=$1 tag
  if [ -n "${PKG_VER:-}" ]; then
    printf '%s\n' "$PKG_VER"
    return 0
  fi
  tag=$(git -C "$repo" describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)
  case "$tag" in
    v*) printf '%s\n' "$tag" | cut -d- -f1 | sed 's/^v//' ;;
    *) echo "m4_pkg_version: cannot determine the package version: PKG_VER is unset and no v* tag is reachable in $repo (shallow clone / tags not fetched); set PKG_VER=X.Y.Z" >&2
       return 2 ;;
  esac
}

m4_pkg_validate_semver() {  # <str> -> 0 iff X.Y.Z
  [[ ${1:-} =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
}

m4_pkg_release() { printf '%s\n' "${PKG_REL:-1}"; }     # packaging release
m4_pkg_arch_deb() { printf '%s\n' "${PKG_ARCH:-amd64}"; }
m4_pkg_arch_rpm() { printf 'x86_64\n'; }  # pinned via BuildArch in the spec

# Canonical shipped paths (relative, no leading slash). Single source
# for the staging loop (pkg-build.sh) and the coverage assertions
# (pkg-verify.sh); format-specific license/doc extras are separate.
m4_pkg_files() {
  local b s
  for b in $M4_PKG_BINARIES; do
    printf 'usr/bin/%s\n' "$b"
    printf 'usr/share/icons/hicolor/scalable/apps/%s.svg\n' "$b"
  done
  for s in $M4_PKG_SCRIPTS; do
    printf 'usr/bin/%s\n' "$s"
  done
  printf '%s\n' \
    usr/share/applications/m0-settings.desktop \
    usr/share/dbus-1/services/org.freedesktop.Notifications.service \
    usr/share/wayland-sessions/m0-glass.desktop \
    usr/share/xdg-desktop-portal/m0-wayfire-portals.conf \
    usr/share/m0-shell/wayfire.ini \
    usr/share/m0-shell/m0-config.toml \
    usr/share/m0-shell/wallpaper.png
}

m4_pkg_deb_extra_files() { printf 'usr/share/doc/m0-shell/copyright\n'; }
m4_pkg_rpm_extra_files() { printf 'usr/share/licenses/m0-shell/LICENSE\n'; }

m4_pkg_file_source() {  # <binaries-dir> <packaging-dir> <wayfire-dir> <rel> -> repo path
  local bindir=$1 packdir=$2 wfdir=$3 rel=$4 base=${rel##*/}
  case "$rel" in
    usr/bin/m0-glass-session)      printf '%s/m0-glass-session.sh\n' "$wfdir" ;;
    usr/bin/m0-panel-supervisor)   printf '%s/m0-panel-supervisor.sh\n' "$wfdir" ;;
    usr/bin/m0-session-ready)      printf '%s/m0-session-ready.sh\n' "$wfdir" ;;
    usr/bin/m0-xconsoler-toggle)   printf '%s/m0-xconsoler-toggle.sh\n' "$wfdir" ;;
    usr/bin/*)                     printf '%s/%s\n' "$bindir" "$base" ;;
    usr/share/icons/*)             printf '%s/icons/%s\n' "$packdir" "$base" ;;
    usr/share/applications/*)      printf '%s/desktop/%s\n' "$packdir" "$base" ;;
    usr/share/dbus-1/services/*)   printf '%s/dbus/%s\n' "$packdir" "$base" ;;
    usr/share/wayland-sessions/*)  printf '%s/wayland-sessions/%s\n' "$packdir" "$base" ;;
    usr/share/xdg-desktop-portal/*) printf '%s/%s\n' "$wfdir" "$base" ;;
    usr/share/m0-shell/*)          printf '%s/%s\n' "$wfdir" "$base" ;;
    *) echo "m4_pkg_file_source: unmapped path '$rel'" >&2; return 2 ;;
  esac
}

m4_pkg_file_mode() {  # <rel> -> install mode
  case "$1" in
    usr/bin/*) echo 0755 ;;
    *) echo 0644 ;;
  esac
}

# <mode 0755/0644> -> ls-style mode string used by dpkg-deb -c
m4_pkg_file_lsmod() {
  case "$1" in
    0755) echo '-rwxr-xr-x' ;;
    0644) echo '-rw-r--r--' ;;
    *) echo "m4_pkg_file_lsmod: unknown mode '$1'" >&2; return 2 ;;
  esac
}

m4_needed_sonames() {  # <dir with ELF files> -> sorted unique sonames
  local f
  command -v readelf >/dev/null || return 0
  for f in "$1"/*; do
    # Locale-proof: key on the stable (NEEDED) token, capture [soname].
    readelf -d "$f" 2>/dev/null \
      | sed -n 's/.*(NEEDED).*\[\([^]]*\)\].*/\1/p'
  done | sort -u
}
