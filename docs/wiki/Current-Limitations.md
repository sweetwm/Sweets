# Current limitations

Sweets is experimental.

It currently maps native Wayland applications only. The compositor can start,
observe, report, and cleanly stop its private rootless XWayland server, but X11
window admission begins in the next Phase 6 slice.

The following features are not available yet:

- Managed and override-redirect X11 windows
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
