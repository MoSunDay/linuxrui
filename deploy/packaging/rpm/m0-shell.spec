# m0-shell binary-package spec (T6.6 scaffolding, plan §10.3).
#
# Binary-only packaging: rpmbuild consumes PREBUILT binaries and repo
# assets passed in via --define by scripts/m4/pkg-build.sh:
#   m0_version / m0_release  package version (pkg-lib.sh rules)
#   m0_bindir                directory with the three m0-* binaries
#   m0_packdir               deploy/packaging (icons/desktop/dbus/wayland-sessions)
#   m0_wayfiredir            deploy/wayfire (session/supervisor/portal/seed configs)
#   m0_license               repo LICENSE file
# There is intentionally no Source/URL/%prep/%build: the release
# binaries come from the fixed VM build (§10.2), never from rpmbuild's
# own toolchain.
#
# Requires: intentionally empty here — rpmbuild's automatic dependency
# generator walks the ELF DT_NEEDED closure of every installed binary
# and emits soname Requires (libc.so.6, libgcc_s.so.1, and
# libxkbcommon.so.0 / libfontconfig.so.1 where linked). crates/glass-ui
# and the Wayland client stack are pure Rust and statically linked, so no
# libwayland-client or X11 dependency ever appears. Hand-pinning library
# Requires would only fight the generator.
#
# BuildArch: x86_64 pins the package arch regardless of the build
# host; Release deliberately carries no %{?dist} suffix so the
# artifact name stays m0-shell-<ver>-<rel>.x86_64.rpm across hosts.
#
# %license/%doc directives are NOT used: they resolve against the
# source dir, which a binary-only spec does not have — the LICENSE
# file is installed into %_licensedir and listed as a plain entry.
Name:           m0-shell
Version:        %{m0_version}
Release:        %{m0_release}
Summary:        Lightweight frosted-glass Wayland desktop shell and Wayfire session
License:        MIT
BuildArch:      x86_64
Recommends:     wayfire
Recommends:     xdg-desktop-portal-wlr
Recommends:     wl-clipboard

%description
Three Wayland-native frosted-glass desktop components plus the M0 Wayfire
session assets from one package: the resident layer-shell panel (tasklist,
SNI tray with live blinking, DBusMenu, native popovers, and
org.freedesktop.Notifications), the zero-Slint self-drawn pure-CUI unified
launcher (m0-xconsoler + m0-xconsoler-toggle), the settings center, and the
m0-glass Wayfire session launcher/supervisor/portal configuration. Pure-Rust
UI stack (glass-ui + xconsoler-cui), zero X11/GTK/Qt/xterm/xdotool runtime deps.

%install
set -eu
rm -rf %{buildroot}
install -D -m0755 %{m0_bindir}/m0-panel      %{buildroot}%{_bindir}/m0-panel
install -D -m0755 %{m0_bindir}/m0-xconsoler  %{buildroot}%{_bindir}/m0-xconsoler
install -D -m0755 %{m0_bindir}/m0-settings   %{buildroot}%{_bindir}/m0-settings
install -D -m0755 %{m0_wayfiredir}/m0-glass-session.sh     %{buildroot}%{_bindir}/m0-glass-session
install -D -m0755 %{m0_wayfiredir}/m0-panel-supervisor.sh  %{buildroot}%{_bindir}/m0-panel-supervisor
install -D -m0755 %{m0_wayfiredir}/m0-session-ready.sh     %{buildroot}%{_bindir}/m0-session-ready
install -D -m0755 %{m0_wayfiredir}/m0-xconsoler-toggle.sh  %{buildroot}%{_bindir}/m0-xconsoler-toggle
install -D -m0644 %{m0_packdir}/icons/m0-panel.svg     %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-panel.svg
install -D -m0644 %{m0_packdir}/icons/m0-xconsoler.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-xconsoler.svg
install -D -m0644 %{m0_packdir}/icons/m0-settings.svg  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-settings.svg
install -D -m0644 %{m0_packdir}/desktop/m0-settings.desktop %{buildroot}%{_datadir}/applications/m0-settings.desktop
install -D -m0644 %{m0_packdir}/dbus/org.freedesktop.Notifications.service %{buildroot}%{_datadir}/dbus-1/services/org.freedesktop.Notifications.service
install -D -m0644 %{m0_packdir}/wayland-sessions/m0-glass.desktop %{buildroot}%{_datadir}/wayland-sessions/m0-glass.desktop
install -D -m0644 %{m0_wayfiredir}/m0-wayfire-portals.conf %{buildroot}%{_datadir}/xdg-desktop-portal/m0-wayfire-portals.conf
install -D -m0644 %{m0_wayfiredir}/wayfire.ini %{buildroot}%{_datadir}/m0-shell/wayfire.ini
install -D -m0644 %{m0_wayfiredir}/m0-config.toml %{buildroot}%{_datadir}/m0-shell/m0-config.toml
install -D -m0644 %{m0_wayfiredir}/wallpaper.png %{buildroot}%{_datadir}/m0-shell/wallpaper.png
install -D -m0644 %{m0_license} %{buildroot}%{_licensedir}/m0-shell/LICENSE

%files
%{_bindir}/m0-panel
%{_bindir}/m0-xconsoler
%{_bindir}/m0-settings
%{_bindir}/m0-glass-session
%{_bindir}/m0-panel-supervisor
%{_bindir}/m0-session-ready
%{_bindir}/m0-xconsoler-toggle
%{_datadir}/icons/hicolor/scalable/apps/m0-panel.svg
%{_datadir}/icons/hicolor/scalable/apps/m0-xconsoler.svg
%{_datadir}/icons/hicolor/scalable/apps/m0-settings.svg
%{_datadir}/applications/m0-settings.desktop
%{_datadir}/dbus-1/services/org.freedesktop.Notifications.service
%{_datadir}/wayland-sessions/m0-glass.desktop
%{_datadir}/xdg-desktop-portal/m0-wayfire-portals.conf
%{_datadir}/m0-shell/wayfire.ini
%{_datadir}/m0-shell/m0-config.toml
%{_datadir}/m0-shell/wallpaper.png
%{_licensedir}/m0-shell/LICENSE

%changelog
* Sun Dec 20 2026 m0-shell maintainers <m0-shell@packages.invalid> - %{m0_version}-%{m0_release}
- Replace legacy Slint m0-launcher with zero-Slint self-drawn pure-CUI
  m0-xconsoler, ship m0-xconsoler.svg icon and m0-xconsoler-toggle thin
  wrapper, and remove implicit xterm/xdotool/fontconfig runtime deps.
* Sun Dec 13 2026 m0-shell maintainers <m0-shell@packages.invalid> - %{m0_version}-%{m0_release}
- v1.4.0-glass: include Wayfire session launcher (m0-glass-session), panel
  supervisor (m0-panel-supervisor), session-ready hook, wayland-sessions
  desktop entry (m0-glass.desktop), xdg-desktop-portal-wlr config
  (m0-wayfire-portals.conf), and default schema-v3 seed configs.
* Sun Nov 22 2026 m0-shell maintainers <m0-shell@packages.invalid> - 1.3.0-1
- T6.6 scaffolding spec: binary-only packaging of the three m0-shell
  components (hicolor SVG icons, settings desktop entry, D-Bus
  Notifications activation service, MIT license file).
