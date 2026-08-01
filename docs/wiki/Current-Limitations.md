# Current limitations

Sweets is experimental.

It maps native Wayland applications and managed X11 toplevels through its
private rootless XWayland server. Managed X11 windows share Sweets' normal
layout, workspace, focus, rendering, close, output-membership, IPC, and
foreign-toplevel paths. X11 menus, tooltips, notifications, and other
override-redirect surfaces retain their XWM geometry and stacking without
becoming desktop views; managed transient dialogs float with their parent.

The following features are not available yet:

- X11 clipboard, primary selection, drag-and-drop, urgency/decorations, and
  mature mixed-scale behavior
- Touchscreen and tablet tool/pad input
- Alternate layouts
- Animations
- Visual effects
- Adaptive sync, HDR, and tearing configuration

Sweets supports XDG decoration negotiation and draws configurable window
borders, but it does not draw compositor titlebars or titlebar buttons.

Config reload is explicit rather than file-watched. Use the configured reload
binding after editing `sweets.lua`.

Clipboard history requires an external clipboard manager.

Portal screen sharing currently supports whole monitors. Per-window and
virtual-output sources are not available.

Keep another recovery path available when testing Sweets as a login session.
