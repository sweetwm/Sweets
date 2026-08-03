# XWayland

Sweets runs one private rootless XWayland server for applications that still
require X11. Managed X11 windows participate in the same layout, workspace,
focus, presentation, capture, lock, and output policies as native Wayland
windows. XWayland is optional: its absence or failure never stops native
Wayland applications.

## Runtime requirement

Install Xwayland 24.1.0 or newer. Version 24.1.13 is the accepted Phase 6
runtime. The login launcher records the detected path and version in the Sweets
session log and warns when the runtime is missing, too old, or cannot be parsed.

Sweets starts Xwayland with compositor-owned local filesystem and Linux
abstract Unix sockets. It does not enable TCP listening, `xhost +`, or `-ac`.

## Enable or disable it

XWayland is enabled by default:

```lua
sweets.xwayland({
    enabled = true,
})
```

Set `enabled = false` for a Wayland-only session. This is a startup setting;
changing it during reload is validated but takes effect after the next Sweets
login.

Never set `DISPLAY` in `sweets.env` or hard-code a display number. Sweets
removes an inherited display, reserves its own value, and exports it to startup
commands, keybindings, and activated desktop services.

## Diagnose the runtime

Run:

```sh
sweets msg xwayland
sweets msg --json xwayland
sweets msg --json views
sweets msg rule VIEW_ID
```

The human status shows configured and startup-effective enablement, lifecycle,
display, generation, consecutive failures, the failure limit, pending retry,
stable-reset interval, restart-required and stale-display flags, plus managed,
pending, and unmanaged window counts.

Lifecycle values are:

- `disabled`: the startup configuration disabled XWayland.
- `starting`: the process exists but is not ready to admit X11 windows.
- `ready-to-start-xwm`: the display is ready and XWM setup is completing.
- `ready`: new X11 clients can connect and map.
- `backoff`: a supervised restart is pending after an unexpected failure.
- `unavailable`: startup failed or six consecutive failures exhausted retries.
- `stopping`: compositor teardown is removing the private generation.

A generation that remains ready for 30 seconds resets its failure window.
Ordinary restart delays are 250 ms, 500 ms, 1 second, 2 seconds, and 4 seconds.
During a native VT pause the pending restart waits without consuming another
failure.

`sweets msg views` uses IPC protocol v2. Every view has `kind: "xdg"` or
`kind: "x11"`. X11 entries may include separately bounded `class` and
`instance` strings; native entries report them as `null`. Titles and metadata
come from untrusted clients and should be reviewed before publication.

`sweets msg rule VIEW_ID` reports the X11 class as the shared rule-facing
`app_id`, preserves class and instance separately, and shows the immutable
opening policy plus its accepted rule generation. X11 windows awaiting their
first managed map use the newest complete accepted rule generation; an
already-resolved window is not re-ruled.

## Crash recovery

An XWayland process exit, XWM disconnect, private Wayland-client loss, or
pre-ready failure enters one generation-scoped recovery path. Sweets removes
only X11 interactions and windows, repairs focus and held presentation, and
keeps native clients, bindings, outputs, IPC, lock, and capture policy alive.

Sweets prefers the previous display so terminals and launchers that inherited
`DISPLAY` can open applications after recovery. If that display cannot be
reclaimed, future launches receive a new value and `stale display: yes` warns
that already-running processes may retain the old one. Restart those launchers
or terminals before opening another X11 application.

## Force an application to use X11

Use application or toolkit controls while allowing Sweets to supply `DISPLAY`.
Examples:

```sh
env GDK_BACKEND=x11 gtk4-demo
env QT_QPA_PLATFORM=xcb qt6ct
env MOZ_ENABLE_WAYLAND=0 firefox
chromium --ozone-platform=x11
```

The equivalent direct Lua command is:

```lua
sweets.bind("MOD+Shift+B", "spawn", {
    "env", "GDK_BACKEND=x11", "gtk4-demo",
})
```

Java applications that misdetect a non-reparenting X11 window manager may
still need:

```sh
env _JAVA_AWT_WM_NONREPARENTING=1 java -jar application.jar
```

Prefer an application's native Wayland mode when both paths work well.

## Windows, input, and data

Managed X11 toplevels support tiling, floating, focus, reorder, move, resize,
close, minimize, maximize, fullscreen, workspaces, and output migration. X11
dialogs float with their live parent. Override-redirect menus, tooltips,
notifications, and overlays keep XWM geometry and stack above ordinary windows
without becoming layout views.

Clipboard, primary selection, and pointer-driven drag-and-drop bridge between
Wayland and X11. Focused X11 keyboard grabs and relative/pointer constraints
remain subject to Sweets' focus, emergency escape, lock, and VT policies. A
slow or failed transfer cannot block the compositor event loop.

## Mixed DPI and graphics

Each XWayland generation freezes one global X11 density from the greatest
active output scale, clamped between 1.0 and 2.0. It does not rescale an X11
process every time focus moves. This keeps RandR geometry, input, XSETTINGS DPI,
cursor sizing, and cross-output placement coherent, but legacy applications may
still choose small bitmap fonts or apply their own incompatible DPI policy.

SHM and Vulkan/XCB clients use the common renderer, and DMA-BUF follows the
same import path as native surfaces. GLX remains part of the final installed
acceptance matrix because no representative GLX client was available during
source validation. Fractional-output X11 damage is conservatively expanded to
complete clipped surface elements without forcing a complete-output redraw.
Capture and direct scanout use the same scene and eligibility policy as native
windows; an X11 menu or overlay forces composition when necessary.

## Lock and trust boundary

Session lock hides every managed and unmanaged X11 surface and blocks X11
focus, selection, drag-and-drop, activation, keyboard-grab, and capture effects.
VT pause suspends X11 input and presentation with the native backend and resumes
without replaying stale input.

X11 is not client-isolated. Every process able to connect to the same X display
can inspect or inject into other X11 clients. This authority does not extend
through XWayland to unrelated native Wayland clients. Do not expose the private
display socket or use permissive `xhost` rules.

For failures, see [Troubleshooting](Troubleshooting.md). For the startup setting,
see [Configuration](Configuration.md#xwayland-startup).
