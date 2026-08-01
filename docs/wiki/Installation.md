# Installation

Sweets currently installs from source.

## Requirements

You need:

- A Wayland-capable Linux system
- A working libseat provider
- DRM, GBM, and EGL
- libinput
- Wayland
- XKB
- Xwayland 24.1.0 or newer for optional X11 compatibility
- A Rust toolchain

Sweets remains usable with native Wayland applications when `Xwayland` is not
installed. Version 24.1.13 is the accepted Phase 6 runtime. The session launcher
records the detected executable and version, warns for an older or unparseable
runtime, or emits one warning when it is unavailable. XWayland failure never
prevents the native session from starting.

The default terminal shortcut opens `foot`. Install Foot or change the shortcut
before your first login.

## Build

Run this from the Sweets source directory:

```sh
cargo build --release --locked
```

Do not build as root.

## Install the session

```sh
sudo install -Dm755 target/release/sweets /usr/local/bin/sweets
sudo install -Dm755 target/release/sweetctl /usr/local/bin/sweetctl
sudo install -Dm755 packaging/sweets-session /usr/local/bin/sweets-session
sudo install -Dm644 packaging/sweets.desktop \
  /usr/share/wayland-sessions/sweets.desktop
sudo install -Dm644 packaging/xdg-desktop-portal/sweets-portals.conf \
  /usr/local/share/xdg-desktop-portal/sweets-portals.conf
```

Sweets should now appear in your display manager.

Log out, select **Sweets**, and log in again.

## Optional screen sharing

For browser and OBS monitor sharing, install:

- `xdg-desktop-portal`
- `xdg-desktop-portal-wlr`
- PipeWire
- WirePlumber or another PipeWire session manager
- a chooser supported by `xdg-desktop-portal-wlr`

The portal preference installed above selects the wlr backend for screenshots
and screen sharing. An installed general portal backend handles other desktop
interfaces.

## Optional systemd integration

Sweets does not require systemd.

On a systemd system, you can install the user target:

```sh
sudo install -Dm644 packaging/systemd/sweets-session.target \
  /usr/local/lib/systemd/user/sweets-session.target
systemctl --user daemon-reload
```

Check which target is active:

```sh
systemctl --user cat sweets-session.target
```

A file in `~/.config/systemd/user` overrides the installed target. Remove or
update an old copy.

## Create a configuration

Sweets works without a config file. Built-in defaults are used.

To start from the example:

```sh
mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/sweets"
cp config/sweets.lua \
  "${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua"
sweets --check-config
```

Next, read [Basic usage](Basic-Usage.md) and
[Configuration](Configuration.md). For X11 applications, continue with the
[XWayland guide](XWayland.md).
