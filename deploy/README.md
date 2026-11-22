# deploy/ — §10.3 deployment manifest + packaging materials (M4, T6.6)

Product directory as of the T6.6 scaffolding stage: the packaging
**materials and build/verify scripts** live here and are complete, but
the **release artifacts themselves are not built yet** — final packages
must be assembled from the VM-built binaries (`scripts/m4/vm-build.sh`,
plan §10.2) by the mainline later. The local trial build in
`/data/caches/m4/testpkg/` used host-built binaries purely to prove the
scripts; it is not a release and is never installed on this host.

## Tree

| path | what it is |
| --- | --- |
| `packaging/deb/control` | Debian control **template** (`@PKG_VERSION@`/`@PKG_RELEASE@`/`@PKG_ARCH@` substituted by the build script; `#` rationale lines stripped at staging — Debian control syntax has no comments) |
| `packaging/deb/postinst` / `postrm` | shipped as intentional no-ops; the "don't call update-desktop-database / gtk-update-icon-cache" decisions are documented inside |
| `packaging/rpm/m0-shell.spec` | binary-only spec (`Version`/`Release`/asset paths arrive via `--define` from the build script; no Source/%prep/%build by design) |
| `packaging/desktop/m0-settings.desktop` | the one menu entry (moved from `deploy/m0-settings.desktop`, now with `Icon=m0-settings`) |
| `packaging/icons/m0-{launcher,panel,settings}.svg` | three **original** 48x48 SVGs (own flat geometry, ScalableMate spirit; not derived from any existing icon set) → `/usr/share/icons/hicolor/scalable/apps/` |
| `packaging/dbus/org.freedesktop.Notifications.service` | session-bus activation file → `/usr/share/dbus-1/services/`, `Exec=/usr/bin/m0-panel` (ADR 0009: the panel hosts Notifications in-process) |
| `sway-autostart-example` | compositor snippet for the PRIMARY reference startup path |
| `labwc-autostart-example` | secondary compositor snippet (packaging-era addition for the rpm/Fedora audience) |

Build & verify: `scripts/m4/pkg-build.sh <deb|rpm> <binaries-dir> <outdir>`
and `scripts/m4/pkg-verify.sh <deb|rpm> <pkg-file>` (shared rules in
`scripts/m4/pkg-lib.sh`).

## §10.3 checklist

- **desktop files** — `m0-settings.desktop` ✔ (desktop-file-validate
  clean; `Name[zh_CN]` included). Panel and launcher deliberately get
  **no** desktop entry: the launcher is compositor-hotkey managed
  (no meaningful menu semantics — it would encourage launching it as a
  normal app), and the panel is a session-resident singleton-by-design
  started exactly once by the session; a menu entry invites duplicate
  bars and a second Notifications owner (only settings carries a
  real singleton guard, `org.m0.Settings`).
- **icons** ✔ — three original hicolor scalable SVGs (above). The
  panel/launcher icons exist so window-identification (app_id rules,
  taskbars) and any future desktop entry can reference them.
- **Notifications session-bus service file** ✔ —
  `org.freedesktop.Notifications.service` with `Exec=/usr/bin/m0-panel`;
  no `SystemdService=` line (below).
- **systemd unit** — deliberately **not** shipped: these are session
  Wayland components; §10.3 fixes exactly one reference startup path
  (compositor `exec`), a user unit would fork a second lifecycle path
  and duplicate the panel.
- **sway exec / labwc autostart examples** ✔ — `sway-autostart-example`
  (primary) and `labwc-autostart-example` (secondary).
- **conffiles** — none: the package ships nothing under `/etc`;
  component config lives under `$XDG_CONFIG_HOME` (config-core).
- **translations** — UI strings stay compiled-in (`en` + `zh_CN`
  catalogs, `M0_LANG`/`--lang` override); **no `.mo` files shipped or
  loaded**, so no locale payload in the packages. Desktop-file
  `Name[zh_CN]`/`Comment[zh_CN]` remain the only externalized text.

## Package identity & versioning

`m0-shell` is the package name (ADR 0009 explicitly left this
user-facing name to M4 packaging): one package for all three components
because §10.3 ships them as one deployment list; binary names stay
`m0-panel` / `m0-launcher` / `m0-settings` so no harness/doc reference
churns.

Version rule (single source: `m4_pkg_version()` in
`scripts/m4/pkg-lib.sh`, overridable with `PKG_VER`):

1. `PKG_VER` env override (must match `X.Y.Z`);
2. else the nearest `v*` git tag via
   `git describe --tags --abbrev=0 --match 'v*'`, stripping the leading
   `v` and any `-mN` milestone suffix — `v1.2.0-m3` → `1.2.0` (today);
3. else fallback `1.2.0` when git/tags are unavailable.

`[workspace.package] version = 0.1.0` in `Cargo.toml` is deliberately
**not** read: it is a pre-release placeholder never bumped through
M1–M3 — the `v*` tag line is the real release history. When M4 bumps
and tags `v1.3.0*`, rule 2 picks it up unchanged; preview with
`PKG_VER=1.3.0`. Packaging release is `PKG_REL` (default `1`), deb arch
overridable via `PKG_ARCH` (default `amd64`); rpm arch is pinned by
`BuildArch: x86_64`.

## Dual-distro strategy

- **deb** (Debian 12 VM binaries): staging dir + `fakeroot dpkg-deb
  --build --root-owner-group`; `dpkg-deb` runs no shlibs pass, so the
  static `Depends:` in `packaging/deb/control` covers the observed
  DT_NEEDED closure (glibc 2.36 = Debian 12 VM baseline); the build
  prints the live closure of whatever it stages for exactly this
  review. `md5sums` generated at staging; license installed as
  `/usr/share/doc/m0-shell/copyright`.
- **rpm** (Fedora 43 VM binaries): `rpmbuild -bb` over the prebuilt
  spec with `--define`-injected version/assets; `__os_install_post`
  and `debug_package` are nil'd so no host brp script touches the
  prebuilt (already cargo-stripped) binaries. Requires are **not**
  hand-pinned: rpmbuild's automatic generator walks the ELF DT_NEEDED
  closure (the Wayland client stack is pure Rust and statically
  linked, so no `libwayland-client` ever appears). License installed
  under `/usr/share/licenses/m0-shell/LICENSE`.
- Status: the deb path is proven end-to-end on this host (trial build +
  verify PASS in `/data/caches/m4/testpkg/`); the rpm path is
  scaffolding-complete but **untested — the host has no rpm/rpmbuild**;
  `pkg-build.sh rpm` / `pkg-verify.sh rpm` exit 2 with an install hint
  until the mainline provisions the toolchain (then re-run both, and
  install/run acceptance happens in the VMs, never on this host).
