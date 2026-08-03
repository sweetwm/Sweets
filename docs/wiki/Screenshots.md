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

Sweets also exposes
`ext_foreign_toplevel_image_capture_source_manager_v1` for direct capture of
one managed native or X11 window through the modern image-copy protocol. A
window source contains the selected root surface and its subsurfaces at capture
origin; it excludes compositor borders, wallpaper, layers, unrelated windows,
role popups, and unrelated X11 override-redirect surfaces.

Portal window selection is not yet a public compatibility claim. The installed
`xdg-desktop-portal-wlr` must pass the Sweets browser/OBS acceptance matrix
before this page describes it as supported. Virtual-output sharing is not
available.

Managed X11 windows and X11 menus or tooltips appear in screenshots and monitor
streams exactly when they appear on the selected output. X11 clients receive
no capture privilege from XWayland. Session lock suppresses direct and portal
capture regardless of whether the visible application is native or X11.
