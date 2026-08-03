# XWayland

XWayland lets Sweets run applications that require X11. Native Wayland
applications continue working if XWayland is disabled or unavailable.

## Requirement

Install Xwayland 24.1.0 or newer.

Check the installed version with:

```sh
Xwayland -version
```

## Enable or disable XWayland

XWayland is enabled by default:

```lua
sweets.xwayland({
    enabled = true,
})
```

Set `enabled = false` for a Wayland-only session. Changes take effect after the
next Sweets login.

Do not set `DISPLAY` in `sweets.env`. Sweets selects and exports the correct
display for startup applications and keybindings.

## Check its status

Run:

```sh
sweets msg xwayland
```

Common states are:

- `disabled`: XWayland is disabled in the startup configuration.
- `starting`: XWayland is starting.
- `ready-to-start-xwm`: XWayland is finishing startup.
- `ready`: X11 applications can connect.
- `backoff`: Sweets is waiting before an automatic restart.
- `unavailable`: XWayland could not start after repeated attempts.
- `stopping`: XWayland is shutting down.

If `restart required` is shown, log out and start a new Sweets session.

Use these commands to identify X11 windows and their opening rules:

```sh
sweets msg views
sweets msg rule VIEW_ID
```

X11 windows appear with `kind: "x11"`. Their `class` is used as the opening-rule
`app_id`.

## Crash recovery

Sweets restarts XWayland after an unexpected failure. Native applications and
the rest of the desktop remain available.

Sweets normally reuses the previous display. If `stale display: yes` appears,
restart existing terminals or launchers before opening another X11 application.

## Force an application to use X11

Let Sweets supply `DISPLAY`. Use the application's own X11 option:

```sh
env GDK_BACKEND=x11 gtk4-demo
env QT_QPA_PLATFORM=xcb qt6ct
env MOZ_ENABLE_WAYLAND=0 firefox
chromium --ozone-platform=x11
```

Use a direct Lua command table in a binding:

```lua
sweets.bind("MOD+Shift+B", "spawn", {
    "env", "GDK_BACKEND=x11", "gtk4-demo",
})
```

Some Java applications may need:

```sh
env _JAVA_AWT_WM_NONREPARENTING=1 java -jar application.jar
```

Prefer native Wayland mode when it works well.

## Supported window behavior

Managed X11 windows support tiling, floating, focus, move, resize, close,
minimize, maximize, fullscreen, workspaces, and monitor movement.

Dialogs float with their parent. Menus, tooltips, notifications, and overlays
keep their application-provided positions.

Clipboard, primary selection, and drag-and-drop work between Wayland and X11
applications.

Managed X11 windows can appear in screenshots and screen sharing. See
[Screenshots](Screenshots.md).

## Mixed-scale monitors

XWayland uses one DPI setting across all active monitors. It chooses a scale
between 1.0 and 2.0 from the highest active monitor scale.

Some legacy applications may still use small bitmap fonts or their own DPI
settings.

## Security

X11 applications connected to the same display can inspect or control one
another. This access does not extend to unrelated native Wayland applications.

Do not expose the private X11 display socket or use permissive `xhost` rules.

Session lock hides X11 windows and blocks their input and clipboard access.

For failures, see [Troubleshooting](Troubleshooting.md).
