#!/usr/bin/env bash
# T6.6 scaffolding: structural verification of a built m0-shell package.
#
# Usage: pkg-verify.sh <deb|rpm> <pkg-file>
# Failures exit 1; missing tooling or an underivable package version (no
# PKG_VER, no v* tag) exits 2; rpm prints an install hint.
# Checks:
#   * metadata: name m0-shell; version <ver>-<rel> per pkg-lib.sh rules
#     (PKG_VER / PKG_REL pin the expectation); arch per format
#   * file-list coverage: every m4_pkg_files() entry plus the
#     format-specific license/doc file; binaries carry the exec bit
#   * content: desktop-file-validate clean on every shipped desktop
#     file; D-Bus service Name/Exec point at org.freedesktop.Notifications
#     and /usr/bin/m0-panel; binaries are ELF
#   * echo dpkg-deb -I/-c (deb) or rpm -qpl/--qf/--requires (rpm) as the
#     human-readable receipt
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
# shellcheck source=pkg-lib.sh
. "$DIR/pkg-lib.sh"

usage() { echo "usage: pkg-verify.sh <deb|rpm> <pkg-file>" >&2; }
die() { echo "pkg-verify: $*" >&2; exit 2; }

FAIL=0
check() {  # <label> <rc 0|nonzero>
  if [ "$2" -eq 0 ]; then
    echo "pkg-verify: ok   $1"
  else
    echo "pkg-verify: FAIL $1" >&2
    FAIL=1
  fi
}

listing_entry() {  # <raw-listing> <rel> -> matching raw line(s), if any
  # dpkg-deb -c lines: "-rw-r--r-- root/root size date path" (paths may
  # be ./-prefixed); rpm -qpl lines are bare absolute paths. Symlink
  # lines carry "path -> target"; the entry path is then NF-2.
  printf '%s\n' "$1" | awk -v p="/$2" '
    { path = ($(NF - 1) == "->") ? $(NF - 2) : $NF
      sub(/^\./, "", path)   # "./usr/x" -> "/usr/x" (keep the slash)
      if (path == p) print }'
}

verify_coverage() {  # <raw-listing> <rel> <want-ls-mode|-> <format>
  local listing=$1 rel=$2 wantmod=$3 fmt=$4 entry gotmod rc=0
  entry=$(listing_entry "$listing" "$rel")
  [ -n "$entry" ] || rc=1
  check "$fmt ships $rel" "$rc"
  if [ "$wantmod" != "-" ] && [ -n "$entry" ]; then
    gotmod=$(printf '%s\n' "$entry" | head -1 | awk '{print $1}')
    [ "$gotmod" = "$wantmod" ] || rc=1
    check "$fmt mode $wantmod on $rel" "$rc"
  fi
}

verify_extracted_content() {  # <extracted-root>
  local x=$1 d b s vrc svc ws portals cfg
  for d in "$x"/usr/share/applications/*.desktop; do
    vrc=0; desktop-file-validate "$d" || vrc=$?
    check "desktop-file-validate $(basename "$d")" "$vrc"
  done
  ws="$x/usr/share/wayland-sessions/m0-glass.desktop"
  # Display-manager session entries legitimately use DesktopNames= (freedesktop
  # DM spec), which desktop-file-validate (application-entry spec) rejects.
  # Validate all non-DesktopNames keys with desktop-file-validate and assert
  # the required session keys directly.
  vrc=0
  grep -vx 'DesktopNames=.*' "$ws" > "$x/.m0-glass-appcheck.desktop" \
    && desktop-file-validate "$x/.m0-glass-appcheck.desktop" || vrc=$?
  rm -f "$x/.m0-glass-appcheck.desktop"
  check "desktop-file-validate wayland-sessions/m0-glass.desktop (excluding DM DesktopNames)" "$vrc"
  vrc=0; grep -qx 'Exec=/usr/bin/m0-glass-session' "$ws" || vrc=$?
  check "wayland-session Exec=/usr/bin/m0-glass-session" "$vrc"
  vrc=0; grep -qx 'DesktopNames=m0-wayfire' "$ws" || vrc=$?
  check "wayland-session DesktopNames=m0-wayfire" "$vrc"
  portals="$x/usr/share/xdg-desktop-portal/m0-wayfire-portals.conf"
  vrc=0; grep -qx 'org.freedesktop.impl.portal.Screenshot=wlr' "$portals" || vrc=$?
  check "portals Screenshot=wlr" "$vrc"
  vrc=0; grep -qx 'org.freedesktop.impl.portal.Screencast=wlr' "$portals" || vrc=$?
  check "portals Screencast=wlr" "$vrc"
  cfg="$x/usr/share/m0-shell/m0-config.toml"
  vrc=0; grep -qx 'schema_version = 3' "$cfg" || vrc=$?
  check "seed m0-config.toml schema_version = 3" "$vrc"
  vrc=0
  [ "$(head -c8 "$x/usr/share/m0-shell/wallpaper.png" | od -An -tx1 | tr -d ' \n')" = "89504e470d0a1a0a" ] || vrc=$?
  check "wallpaper.png is a valid PNG" "$vrc"
  svc="$x/usr/share/dbus-1/services/org.freedesktop.Notifications.service"
  vrc=0; grep -qx 'Name=org.freedesktop.Notifications' "$svc" || vrc=$?
  check "dbus service Name=org.freedesktop.Notifications" "$vrc"
  vrc=0; grep -qx 'Exec=/usr/bin/m0-panel' "$svc" || vrc=$?
  check "dbus service Exec=/usr/bin/m0-panel (ADR 0009 host)" "$vrc"
  for b in $M4_PKG_BINARIES; do
    d="$x/usr/bin/$b"
    vrc=0
    [ "$(head -c4 "$d" | od -An -tx1 | tr -d ' \n')" = "7f454c46" ] || vrc=$?
    check "$b is an ELF binary" "$vrc"
  done
  for s in $M4_PKG_SCRIPTS; do
    d="$x/usr/bin/$s"
    vrc=0
    head -n1 "$d" | grep -q '^#!' && bash -n "$d" || vrc=$?
    check "$s is a valid executable shell script" "$vrc"
  done
}

verify_deb() {  # <pkg-file>
  local pkg=$1 ver relno arch want_ver info listing rel rc=0 x
  command -v dpkg-deb >/dev/null || die "dpkg-deb not found"
  ver=$(m4_pkg_version "$REPO"); relno=$(m4_pkg_release); arch=$(m4_pkg_arch_deb)
  want_ver="${ver}-${relno}"
  info=$(dpkg-deb -I "$pkg")
  listing=$(dpkg-deb -c "$pkg")
  echo "$info"; echo "$listing"
  grep -qx " Package: ${M4_PKG_NAME}\$" <<<"$info" || rc=1
  check "deb Package=${M4_PKG_NAME}" "$rc"
  rc=0; grep -qx " Version: ${want_ver}\$" <<<"$info" || rc=1
  check "deb Version=${want_ver} (PKG_VER/PKG_REL pin)" "$rc"
  rc=0; grep -qx " Architecture: ${arch}\$" <<<"$info" || rc=1
  check "deb Architecture=${arch}" "$rc"
  for member in postinst postrm md5sums; do
    rc=0; dpkg-deb --info "$pkg" "$member" >/dev/null 2>&1 || rc=$?
    check "deb control member present: $member" "$rc"
  done
  while IFS= read -r rel; do
    verify_coverage "$listing" "$rel" "$(m4_pkg_file_lsmod "$(m4_pkg_file_mode "$rel")")" deb
  done < <(m4_pkg_files)
  verify_coverage "$listing" "$(m4_pkg_deb_extra_files)" \
    "$(m4_pkg_file_lsmod 0644)" deb
  x=$(mktemp -d "${TMPDIR:-/tmp}/m0-shell-verify.XXXXXX")
  ( trap 'rm -rf "$x"' EXIT
    dpkg-deb -x "$pkg" "$x"
    verify_extracted_content "$x"
    exit "$FAIL" ) || FAIL=1
}

verify_rpm() {  # <pkg-file>
  local pkg=$1 ver relno qf listing rel rc=0
  if ! command -v rpm >/dev/null; then
    cat >&2 <<'HINT'
pkg-verify: rpm not found on this host (mainline installs it later:
  apt-get install rpm). Cannot inspect $pkg
HINT
    return 2
  fi
  ver=$(m4_pkg_version "$REPO"); relno=$(m4_pkg_release)
  listing=$(rpm -qpl "$pkg")
  echo "$listing"
  echo "-- generated requires (auto: ELF DT_NEEDED closure; no libwayland)"
  rpm -qp --requires "$pkg" | sed 's/^/  /'
  qf=$(rpm -qp --qf '%{NAME}\n%{VERSION}-%{RELEASE}\n%{ARCH}\n' "$pkg")
  rc=0; [ "$(sed -n 1p <<<"$qf")" = "$M4_PKG_NAME" ] || rc=1
  check "rpm NAME=${M4_PKG_NAME}" "$rc"
  rc=0; [ "$(sed -n 2p <<<"$qf")" = "${ver}-${relno}" ] || rc=1
  check "rpm VERSION-RELEASE=${ver}-${relno}" "$rc"
  rc=0; [ "$(sed -n 3p <<<"$qf")" = "$(m4_pkg_arch_rpm)" ] || rc=1
  check "rpm ARCH=$(m4_pkg_arch_rpm)" "$rc"
  rc=0; rpm -qp --requires "$pkg" | grep -q '^libc\.so\.6' || rc=$?
  check "rpm auto-dep present: libc.so.6" "$rc"
  while IFS= read -r rel; do
    verify_coverage "$listing" "$rel" - rpm   # rpm -qpl carries no modes
  done < <(m4_pkg_files)
  verify_coverage "$listing" "$(m4_pkg_rpm_extra_files)" - rpm
  # content checks (desktop/dbus) ride the deb extraction path once rpm2cpio
  # lands with the rpm package; structural coverage above is the scaffold.
  echo "pkg-verify: note rpm content checks (desktop-file-validate, dbus"
  echo "pkg-verify: Exec) are exercised on the same payload by the deb run."
}

[ $# -eq 2 ] || { usage; exit 2; }
kind=$1 pkg=$2
[ -f "$pkg" ] || die "not a file: $pkg"
case "$kind" in
  deb) verify_deb "$pkg" ;;
  rpm) verify_rpm "$pkg" ;;
  *)   usage; exit 2 ;;
esac
if [ "$FAIL" -eq 0 ]; then
  echo "pkg-verify: PASS ($kind, $pkg)"
else
  echo "pkg-verify: FAILURES PRESENT ($kind, $pkg)" >&2
  exit 1
fi
