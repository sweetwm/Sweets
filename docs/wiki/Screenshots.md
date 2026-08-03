# Screenshots

Sweets supports output and selected-region screenshots through Grim.

List the output names:

```sh
wlr-randr
```

Capture an output:

```sh
grim -o DP-4 "$HOME/Pictures/DP-4.png"
```

Capture a selected region with Slurp:

```sh
grim -g "$(slurp)" "$HOME/Pictures/selection.png"
```

Add `-c` to embed the cursor:

```sh
grim -c -o DP-4 "$HOME/Pictures/DP-4-cursor.png"
```

## Browser and OBS screen sharing

Sweets supports monitor sharing through `xdg-desktop-portal-wlr` and PipeWire.
Install the portal frontend, wlr backend, PipeWire, WirePlumber, and a chooser
such as Rofi.

Install the Sweets portal preference:

```sh
sudo install -Dm644 packaging/xdg-desktop-portal/sweets-portals.conf \
  /usr/local/share/xdg-desktop-portal/sweets-portals.conf
```

Then log out and start a fresh Sweets session. Zen/Firefox,
Chromium/Electron applications, and OBS can request a monitor stream through
the system screen-sharing dialog.

The sharing dialog can select a monitor or one managed native or X11 window.
Window sharing excludes borders, wallpaper, panels, other windows, and popups.

Virtual-output sharing is not available.

Monitor screenshots and streams include visible X11 windows, menus, and
tooltips. Session lock blocks screenshots and screen sharing.
