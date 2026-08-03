# Current limitations

Sweets is experimental.

It maps native Wayland applications and managed X11 toplevels through its
private rootless XWayland server. Managed X11 windows share Sweets' normal
layout, workspace, focus, rendering, close, output-membership, IPC, and
foreign-toplevel paths. X11 menus, tooltips, notifications, and other
override-redirect surfaces retain their XWM geometry and stacking without
becoming desktop views; managed transient dialogs float with their parent.
ICCCM input models and `WM_TAKE_FOCUS` are respected, unauthorized background
activation becomes urgency, common EWMH state round-trips through Sweets, and
Motif borderless plus normal-size hints feed the same layout and resize policy
as native windows.

XWayland is supervised independently. A failed generation removes X11 windows
and interactions, then restarts on the same display when possible with bounded
backoff. Repeated startup failures stop after a fixed limit while the native
desktop remains usable. X11 applications on the shared display retain X11's
mutual inspection and input-injection trust model; this does not extend to
native Wayland clients.

Each XWayland generation uses one stable global X11 density chosen from the
greatest active output scale and clamped to 1.0 through 2.0. This avoids
per-focus rescaling but means legacy bitmap-font applications and applications
with their own DPI policy may appear smaller or larger than native clients.
Broad toolkit/game compatibility remains application-specific.

The following features are not available yet:

- Automatic per-output X11 DPI changes or guarantees for every legacy
  toolkit/game input model
- Touchscreen and tablet tool/pad input
- Alternate layouts
- Animations
- Visual effects
- Adaptive sync, HDR, and tearing configuration

Sweets supports XDG decoration negotiation and draws configurable window
borders, but it does not draw compositor titlebars or titlebar buttons.

Configuration reload watches the installed, user, and bounded
`sweets.include(...)` source graph. The configured reload binding and
`sweets msg reload` remain manual recovery paths.

Native DMA-BUF clients may use Linux DRM timeline explicit synchronization
when the selected DRM device supports nonblocking syncobj eventfd notification.
The global is not advertised by the nested backend or on unsupported hardware.
Acquire waits are event-loop sources rather than blocking waits; SHM and
implicit-sync DMA-BUF clients remain supported.

Clipboard history requires an external clipboard manager.

Sweets exposes the standard direct per-window capture source for managed native
and X11 windows. Portal screen sharing is still claimed only for whole monitors
until the installed portal/browser/OBS window-selection matrix passes.
Virtual-output sources are not available.

Keep another recovery path available when testing Sweets as a login session.
