#!/usr/bin/env bash
# T6.6 scaffolding: assemble m0-shell packages from PREBUILT binaries.
#
# Usage: pkg-build.sh <deb|rpm> <binaries-dir> <outdir>
#   <binaries-dir> must contain m0-xconsoler / m0-panel / m0-settings.
#   Scaffolding trial: /data/caches/t56-target/release works. The
#   RELEASE packages must be built from the VM binaries pulled back by
#   scripts/m4/vm-build.sh (plan §10.2) — anything else is not a release.
# Artifacts:
#   deb: m0-shell_<ver>-<rel>_<arch>.deb   (staging dir + fakeroot dpkg-deb)
#   rpm: m0-shell-<ver>-<rel>.x86_64.rpm   (rpmbuild -bb, prebuilt spec)
# Version/release/arch: pkg-lib.sh rules; PKG_VER / PKG_REL / PKG_ARCH
# env vars override. Exits 2 on missing tooling (rpm prints an install
# hint for the mainline's later apt pass).
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$DIR/../.." rev-parse --show-toplevel)
# shellcheck source=pkg-lib.sh
. "$DIR/pkg-lib.sh"

usage() { echo "usage: pkg-build.sh <deb|rpm> <binaries-dir> <outdir>" >&2; }
die() { echo "pkg-build: $*" >&2; exit 2; }

stage_payload() {  # <stage-root> <binaries-dir> — install shared manifest
  local stage=$1 bindir=$2 rel src
  while IFS= read -r rel; do
    src=$(m4_pkg_file_source "$bindir" "$REPO/deploy/packaging" "$REPO/deploy/wayfire" "$rel")
    install -D -m"$(m4_pkg_file_mode "$rel")" "$src" "$stage/$rel"
  done < <(m4_pkg_files)
}

build_deb() {  # <binaries-dir> <outdir>
  local bindir=$1 outdir=$2 ver relno arch out stage
  command -v dpkg-deb >/dev/null || die "dpkg-deb not found"
  ver=$(m4_pkg_version "$REPO"); relno=$(m4_pkg_release); arch=$(m4_pkg_arch_deb)
  m4_pkg_validate_semver "$ver" || die "bad version '$ver' (want X.Y.Z; set PKG_VER)"
  mkdir -p "$outdir"
  out="$outdir/${M4_PKG_NAME}_${ver}-${relno}_${arch}.deb"
  stage=$(mktemp -d "${TMPDIR:-/tmp}/m0-shell-deb.XXXXXX")
  (
    trap 'rm -rf "$stage"' EXIT
    stage_payload "$stage" "$bindir"
    install -D -m0644 "$REPO/LICENSE" "$stage/$(m4_pkg_deb_extra_files)"
    mkdir -p "$stage/DEBIAN"
    # The template carries # comment rationale lines; Debian control
    # syntax has no comments, so strip them at staging time.
    sed -e '/^#/d' -e "s/@PKG_VERSION@/$ver/" -e "s/@PKG_RELEASE@/$relno/" \
        -e "s/@PKG_ARCH@/$arch/" \
        "$REPO/deploy/packaging/deb/control" > "$stage/DEBIAN/control"
    install -m0755 "$REPO/deploy/packaging/deb/postinst" "$stage/DEBIAN/postinst"
    install -m0755 "$REPO/deploy/packaging/deb/postrm" "$stage/DEBIAN/postrm"
    ( cd "$stage" && find usr -type f -print0 | LC_ALL=C sort -z \
        | xargs -0 md5sum > DEBIAN/md5sums )
    if command -v fakeroot >/dev/null; then
      fakeroot -- dpkg-deb --build --root-owner-group "$stage" "$out"
    else
      dpkg-deb --build --root-owner-group "$stage" "$out"
    fi
    echo "pkg-build: advisory DT_NEEDED closure of staged binaries:"
    echo "pkg-build: (cross-check deb/control Depends at release time)"
    m4_needed_sonames "$stage/usr/bin" | sed 's/^/  /'
  )
  echo "pkg-build: built $out"
}

build_rpm() {  # <binaries-dir> <outdir>
  local bindir=$1 outdir=$2 ver relno out top built bindir_abs
  if ! command -v rpmbuild >/dev/null; then
    cat >&2 <<'HINT'
pkg-build: rpmbuild not found on this host.
The rpm toolchain is provisioned by the mainline later; until then:
  apt-get install rpm        # Debian host cross-build path
  dnf install rpm-build      # inside the Fedora VM (T6.2)
Then re-run: scripts/m4/pkg-build.sh rpm <binaries-dir> <outdir>
HINT
    return 2
  fi
  ver=$(m4_pkg_version "$REPO"); relno=$(m4_pkg_release)
  m4_pkg_validate_semver "$ver" || die "bad version '$ver' (want X.Y.Z; set PKG_VER)"
  bindir_abs=$(cd "$bindir" && pwd)
  mkdir -p "$outdir"
  out="$outdir/${M4_PKG_NAME}-${ver}-${relno}.$(m4_pkg_arch_rpm).rpm"
  top=$(mktemp -d "${TMPDIR:-/tmp}/m0-shell-rpm.XXXXXX")
  mkdir -p "$top/BUILD" "$top/RPMS" "$top/SOURCES" "$top/SPECS" "$top/SRPMS"
  (
    # NOTE: no EXIT trap here — it would fire when this SUBSHELL exits
    # and delete $top/RPMS before the parent can copy the artifact out.
    # _licensedir pinned too: Debian's rpm macro set may not define it.
    # __os_install_post nil: binaries are prebuilt (already stripped by
    # cargo); no host brp script may touch them.
    rpmbuild -bb "$REPO/deploy/packaging/rpm/m0-shell.spec" \
      --define "_topdir $top" \
      --define "_bindir /usr/bin" \
      --define "_datadir /usr/share" \
      --define "_licensedir /usr/share/licenses" \
      --define "debug_package %{nil}" \
      --define "__os_install_post %{nil}" \
      --define "m0_version $ver" \
      --define "m0_release $relno" \
      --define "m0_bindir $bindir_abs" \
      --define "m0_packdir $REPO/deploy/packaging" \
      --define "m0_wayfiredir $REPO/deploy/wayfire" \
      --define "m0_license $REPO/LICENSE"
  )
  built=$(find "$top/RPMS" -type f -name '*.rpm')
  [ "$(printf '%s\n' "$built" | grep -c .)" -eq 1 ] \
    || die "expected exactly one rpm under $top/RPMS, got: $built"
  cp $built "$out"
  rm -rf "$top"
  echo "pkg-build: built $out"
}

# F5/F6: every packaging run lands a transcript next to the other M4
# logs (build/measure/gates), so a release can be audited without
# rebuilding. PKG_BUILD_LOG / VM_ROOT override the default location.
PKG_BUILD_LOG=${PKG_BUILD_LOG:-${VM_ROOT:-/data/caches/m4}/logs/pkg-build.log}

main() {
  [ $# -eq 3 ] || { usage; return 2; }
  local kind=$1 bindir=$2 outdir=$3
  [ -d "$bindir" ] || die "not a directory: $bindir"
  for b in $M4_PKG_BINARIES; do
    [ -x "$bindir/$b" ] || die "missing executable $bindir/$b"
  done
  case "$kind" in
    deb) build_deb "$bindir" "$outdir" ;;
    rpm) build_rpm "$bindir" "$outdir" ;;
    *)   usage; return 2 ;;
  esac
}

mkdir -p "$(dirname "$PKG_BUILD_LOG")"
echo "pkg-build: log $PKG_BUILD_LOG"
set +e
main "$@" 2>&1 | tee -a "$PKG_BUILD_LOG"
rc=${PIPESTATUS[0]}
set -e
exit "$rc"
