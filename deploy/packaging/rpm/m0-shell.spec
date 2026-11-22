# m0-shell binary-package spec (T6.6 scaffolding, plan §10.3).
#
# Binary-only packaging: rpmbuild consumes PREBUILT binaries and repo
# assets passed in via --define by scripts/m4/pkg-build.sh:
#   m0_version / m0_release  package version (pkg-lib.sh rules)
#   m0_bindir                directory with the three m0-* binaries
#   m0_packdir               deploy/packaging (icons/desktop/dbus)
#   m0_license               repo LICENSE file
# There is intentionally no Source/URL/%prep/%build: the release
# binaries come from the fixed VM build (§10.2), never from rpmbuild's
# own toolchain.
#
# Requires: intentionally empty here — rpmbuild's automatic dependency
# generator walks the ELF DT_NEEDED closure of every installed binary
# and emits soname Requires (libc.so.6, libgcc_s.so.1, and
# libxkbcommon.so.0 / libfontconfig.so.1 where linked). The Wayland
# client stack is pure Rust and statically linked, so no
# libwayland-client dependency ever appears. Hand-pinning library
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
Summary:        Lightweight Wayland desktop shell: panel, launcher, settings
License:        MIT
BuildArch:      x86_64

%description
Three Wayland-native desktop components from one package: the resident
layer-shell panel (tasklist, SNI tray, org.freedesktop.Notifications),
a compositor-hotkey application launcher, and the settings app.
Pure-Rust UI stack, no GTK.

%install
set -eu
rm -rf %{buildroot}
install -D -m0755 %{m0_bindir}/m0-panel    %{buildroot}%{_bindir}/m0-panel
install -D -m0755 %{m0_bindir}/m0-launcher %{buildroot}%{_bindir}/m0-launcher
install -D -m0755 %{m0_bindir}/m0-settings %{buildroot}%{_bindir}/m0-settings
install -D -m0644 %{m0_packdir}/icons/m0-panel.svg    %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-panel.svg
install -D -m0644 %{m0_packdir}/icons/m0-launcher.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-launcher.svg
install -D -m0644 %{m0_packdir}/icons/m0-settings.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/m0-settings.svg
install -D -m0644 %{m0_packdir}/desktop/m0-settings.desktop %{buildroot}%{_datadir}/applications/m0-settings.desktop
install -D -m0644 %{m0_packdir}/dbus/org.freedesktop.Notifications.service %{buildroot}%{_datadir}/dbus-1/services/org.freedesktop.Notifications.service
install -D -m0644 %{m0_license} %{buildroot}%{_licensedir}/m0-shell/LICENSE

%files
%{_bindir}/m0-panel
%{_bindir}/m0-launcher
%{_bindir}/m0-settings
%{_datadir}/icons/hicolor/scalable/apps/m0-panel.svg
%{_datadir}/icons/hicolor/scalable/apps/m0-launcher.svg
%{_datadir}/icons/hicolor/scalable/apps/m0-settings.svg
%{_datadir}/applications/m0-settings.desktop
%{_datadir}/dbus-1/services/org.freedesktop.Notifications.service
%{_licensedir}/m0-shell/LICENSE

%changelog
* Sun Nov 22 2026 m0-shell maintainers <m0-shell@packages.invalid> - %{m0_version}-%{m0_release}
- T6.6 scaffolding spec: binary-only packaging of the three m0-shell
  components (hicolor SVG icons, settings desktop entry, D-Bus
  Notifications activation service, MIT license file).
