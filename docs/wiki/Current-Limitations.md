# Current limitations

Sweets is experimental. Keep another recovery path available when using it as
your login session.

Sweets does not support:

- Touchscreen input
- Tablet tool or pad input
- Layouts other than `tile`, `monocle`, `centered`, `grid`, `columns`, `deck`, and `dwindle`
- Animations or visual effects
- Adaptive sync, HDR, or tearing configuration
- Virtual-output capture
- Compositor titlebars or titlebar buttons
- Built-in clipboard history

XWayland uses one DPI setting across all monitors. Some legacy X11 applications
may appear too small or too large on mixed-scale setups.

X11 application and game compatibility can vary. Sticky and shaded X11 window
states are not supported.

Use an external clipboard manager if you need clipboard history.
