# Packages a finished release build staged by packaging/install-tree for
# Fedora and openSUSE; packaging/rpm/build-rpm defines sweets_version and sweets_root.

# unstripped, so a panic backtrace in a user's session log keeps its function names
%global debug_package %{nil}
%global __strip /bin/true

Name:           sweets
Version:        %{sweets_version}
Release:        1%{?dist}
Summary:        Dynamic Wayland compositor
License:        GPL-3.0-or-later
URL:            https://github.com/sweetwm/Sweets

# smithay dlopen()s these, so rpm cannot find them in the binary
Requires:       libEGL.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
%if 0%{?suse_version}
Recommends:     xwayland
%else
Recommends:     xorg-x11-server-Xwayland
%endif
Recommends:     xdg-desktop-portal-gtk
Recommends:     xdg-desktop-portal-wlr
Recommends:     foot

%description
Sweets is a keyboard-driven Wayland compositor with dynamic tiling
layouts, floating windows, workspaces and Lua configuration.

%install
cp -a %{sweets_root}/usr %{buildroot}/

%files
%license %{_datadir}/licenses/sweets/LICENSE
%{_bindir}/sweets
%{_bindir}/sweets-session
%{_datadir}/sweets/
%{_mandir}/man1/sweets.1*
%{_mandir}/man1/sweets-session.1*
%{_datadir}/wayland-sessions/sweets.desktop
%{_datadir}/wayland-sessions/sweets-debug.desktop
%{_prefix}/lib/systemd/user/sweets-session.target
%{_datadir}/xdg-desktop-portal/sweets-portals.conf
