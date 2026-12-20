# deploy/ — §10.3 deployment manifest + packaging materials (M4, T6.6)

Packaging **materials and build/verify scripts** (T6.6) plus the
**release packages** they produce (T6.9 close-out, 2026-11-24; rebuilt and
released 2026-12-06; the artifacts live on the build host under
`/data/caches/m4/pkg-v1.3.0-m4/`, not in the repo). Status: **released,
deb-only** — lightweight tag `v1.3.0-m4` (2026-12-06) points at close-out
commit `9211c90` (code = `221a47d`). The released deb
`m0-shell_1.3.0-1_amd64.deb` was built with `PKG_VER=1.3.0` from the
locked Debian 12 VM binaries of `221a47d` (`scripts/m4/vm-build.sh` →
`vm-pull.sh`; includes the popup teardown fix `cbd92a0`) and passes
`pkg-verify.sh`; it passed install / reinstall / remove / purge acceptance
inside the Debian 12 VM (release notes
`docs/release-notes/v1.3.0-m4-draft.md`, evidence
`docs/evidence/0027-v1.3.0-m4-release/`). The rpm is a **cross-build from
the deb12 binaries** and, by publisher ruling, **not a release artifact**
(archive only); the Fedora-native build and Fedora VM install/run
acceptance are still deferred. History: the first T6.9 candidates
(`1f6dcd5`; hashes, sizes and the acceptance log indexed in
`docs/verification/2026-11-24-t66-packaging.md`) were held back by the
§9.2 idle wakeups budget FAIL (see
`docs/verification/2026-11-24-t69-m4-closeout.md`) and superseded by the
rebuilt packages. The earlier T6.6 trial build in
`/data/caches/m4/testpkg/` used host-built binaries purely to prove the
scripts; it is not a release.

## Tree

| path | what it is |
| --- | --- |
| `packaging/deb/control` | Debian control **template** (`@PKG_VERSION@`/`@PKG_RELEASE@`/`@PKG_ARCH@` substituted by the build script; `#` rationale lines stripped at staging — Debian control syntax has no comments) |
| `packaging/deb/postinst` / `postrm` | shipped as intentional no-ops; the "don't call update-desktop-database / gtk-update-icon-cache" decisions are documented inside |
| `packaging/rpm/m0-shell.spec` | binary-only spec (`Version`/`Release`/asset paths arrive via `--define` from the build script; no Source/%prep/%build by design) |
| `packaging/desktop/m0-settings.desktop` | the one menu entry (moved from `deploy/m0-settings.desktop`, now with `Icon=m0-settings`) |
| `packaging/icons/m0-{xconsoler,panel,settings}.svg` | three **original** 48x48 SVGs (own flat geometry; `m0-xconsoler.svg` supersedes legacy `m0-launcher.svg`) → `/usr/share/icons/hicolor/scalable/apps/` |
| `packaging/dbus/org.freedesktop.Notifications.service` | session-bus activation file → `/usr/share/dbus-1/services/`, `Exec=/usr/bin/m0-panel` (ADR 0009: the panel hosts Notifications in-process) |
| `packaging/wayland-sessions/m0-glass.desktop` | Wayfire frosted-glass session entry → `/usr/share/wayland-sessions/` (`Exec=/usr/bin/m0-glass-session`, `DesktopNames=m0-wayfire`) |
| `wayfire/{m0-glass-session,m0-panel-supervisor,m0-session-ready,m0-xconsoler-toggle}.sh` | session launcher, bounded panel restart supervisor, sequenced portal/IME init hook, and thin `m0-xconsoler` toggle wrapper → `/usr/bin/` |
| `migrate-xconsoler.sh` | idempotent retirement of legacy `xcspace.service`, `xconsoler-super-space.desktop` (`.migrated-bak`), `spcrelay`, and `spacelaunch-autoclose.py` while preserving `~/xconsoler/store.json` |
| `wayfire/{m0-wayfire-portals.conf,wayfire.ini,m0-config.toml,wallpaper.png}` | portal routing (`Screenshot`/`Screencast=wlr`) → `/usr/share/xdg-desktop-portal/`, plus default seed configs & wallpaper → `/usr/share/m0-shell/` |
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
because §10.3 ships them as one deployment list; shipped binaries are now
`m0-panel` / `m0-xconsoler` / `m0-settings` (ADR 0014: zero-Slint pure-CUI
`m0-xconsoler` supersedes legacy `m0-launcher`).

Version rule (single source: `m4_pkg_version()` in
`scripts/m4/pkg-lib.sh`, overridable with `PKG_VER`):

1. `PKG_VER` env override (must match `X.Y.Z`);
2. else the nearest `v*` git tag via
   `git describe --tags --abbrev=0 --match 'v*'`, stripping the leading
   `v` and any `-mN` milestone suffix — `v1.2.0-m3` → `1.2.0`,
   `v1.3.0-m4` → `1.3.0` (tag of 2026-12-06; before it existed, rule 2
   fell back to `1.2.0`, so the T6.9 and the released packages were built
   with rule 1, `PKG_VER=1.3.0`);
3. otherwise the script stops with an explicit error (exit 2) — no silent
   fallback: the former hard-coded `1.2.0` produced a wrong `1.2.0-1`
   package from the 1.3.0 tree on the first T7 run; a clone without
   tags must set `PKG_VER`.

`[workspace.package] version = 0.1.0` in `Cargo.toml` is deliberately
**not** read: it is a pre-release placeholder never bumped through
M1–M4 — the `v*` tag line is the real release history. M4 was tagged
`v1.3.0-m4` without touching it, and rule 2 picks `1.3.0` up unchanged;
preview a future version with `PKG_VER=<X.Y.Z>`. Packaging release is
`PKG_REL` (default `1`), deb arch overridable via `PKG_ARCH` (default
`amd64`); rpm arch is pinned by `BuildArch: x86_64`.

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
- Status (T6.9 close-out, 2026-11-24): deb path proven end-to-end from
  the locked VM binaries — `pkg-build.sh deb` + `pkg-verify.sh deb` PASS
  on this host, then `dpkg -i` / same-version reinstall / `dpkg -r` /
  `dpkg -P` + `dpkg --audit` clean inside the Debian 12 VM
  (`/data/caches/m4/pkg-m4/vm-install-acceptance.log`). rpm path: the
  host **does** have rpmbuild 4.17.0 (the earlier "no rpmbuild" note was
  stale) — `pkg-build.sh rpm` + `pkg-verify.sh rpm` PASS, but from the
  **deb12 binaries (cross-build)**: the Fedora-native build from the
  Fedora 43 VM binaries and the rpm install/run acceptance in that VM are
  still **not done**. `pkg-build.sh rpm` still exits 2 with an install
  hint on hosts without rpmbuild. Neither package is installed on this
  host; details in `docs/verification/2026-11-24-t66-packaging.md`.
- Status (v1.3.0-m4 release, 2026-12-06): candidates rebuilt from
  `221a47d` via the locked deb12 VM build; `pkg-build.sh` and
  `pkg-verify.sh deb/rpm` PASS, and the deb12 VM install / reinstall /
  remove / purge acceptance clean again
  (`docs/verification/2026-12-06-v1.3.0-m4-candidate-rebuild.md`,
  `docs/evidence/0027-v1.3.0-m4-release/`). Publisher ruling: **deb-only**
  — the deb is the release artifact, the rpm (still a cross-build) is
  archive only. Tag `v1.3.0-m4` → `9211c90`.
- Status (v1.4.0-glass packaging refresh, 2026-12-13): updated
  `packaging/deb/control`, `packaging/rpm/m0-shell.spec`,
  `packaging/wayland-sessions/m0-glass.desktop`, and `scripts/m4/pkg-*.sh`
  to bundle `crates/glass-ui`-backed release binaries (zero new `DT_NEEDED`
  shlibs) together with the M0 Wayfire session scripts, portal routing, and
  Schema v3 seed configs/wallpaper (17 shipped entries, `.deb`/`.rpm`
  manifest parity verified). Local host `PKG_VER=1.4.0` build +
  `pkg-verify.sh deb` PASS (`m0-shell_1.4.0-1_amd64.deb`, 6.9 MB).
- Status (v1.5.0-cui unified launcher, 2026-12-20, ADR 0014): switched
  `deploy/switch-to-m0.sh`, `packaging/deb/control`, `packaging/rpm/m0-shell.spec`,
  and `scripts/m4/pkg-lib.sh` from legacy Slint `m0-launcher` (11.4 MiB) to
  zero-Slint pure-CUI `m0-xconsoler` (1.74 MiB, `-84.8%`) + `m0-xconsoler.svg`
  + `m0-xconsoler-toggle` (recommends `wl-clipboard`, zero `xterm`/`xdotool`/
  `libfontconfig1` runtime deps).

## Building, Switching & Pinning `xconsoler`

```bash
# 1. Build release binaries (m0-xconsoler pulls ../xconsoler-src crates directly)
cargo build --release -p m0-panel -p m0-xconsoler -p m0-settings

# 2. Preview legacy spacelaunch migration (read-only; ~/xconsoler/store.json untouched)
./deploy/switch-to-m0.sh --migrate-dry-run

# 3. Verify readiness & install (retires xcspace/spcrelay/autoclose idempotently)
./deploy/switch-to-m0.sh --check
./deploy/switch-to-m0.sh --apply

# 4. Run end-to-end headless Wayland & quantitative quality gates
./scripts/sway-headless-xconsoler.sh target/release /tmp/m0-xconsoler-e2e
python3 ./scripts/audit-xconsoler-cui.py
```

### Cross-repo `xconsoler` dependency pinning

- **Local dual-repo development**: root `Cargo.toml` references
  `../xconsoler-src/crates/xconsoler-{core,cui,wayland}` directly (`default-features = false`
  on `xconsoler-core` to keep `arboard`/`x11rb` out of `m0-xconsoler`).
- **CI / release builds**: replace the workspace path entries with
  `git = "https://github.com/MoSunDay/xconsoler.git", rev = "<commit-sha>"` and
  optionally override locally via `.cargo/config.toml` `[patch."https://github.com/MoSunDay/xconsoler.git"]`.
