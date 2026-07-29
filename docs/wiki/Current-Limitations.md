# Current limitations

Sweets is experimental.

It currently supports native Wayland applications only.

The following features are not available yet:

- XWayland
- Touchscreen and tablet tool/pad input
- Standard output management and gamma/night-light control
- Compositor IPC and `sweetctl`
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
