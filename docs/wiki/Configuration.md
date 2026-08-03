# Configuration

Sweets uses Lua 5.4. It first loads the installed defaults from
`PREFIX/share/sweets/sweets.lua`, then applies optional user overrides from:

```text
${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
```

If the user file is missing, the installed Lua defaults remain active. If both
files are missing, or a present file is invalid at startup, Sweets reports any
error and falls back to typed Rust defaults plus the emergency bindings.

The installed default file defines the normal desktop shortcuts, including
maximize, minimize, and restore. Those three shortcuts are not hardcoded into
the emergency fallback: if no usable Lua config is available, they are absent.
This lets a user replace their keys or actions directly in Lua without first
undoing a Rust default.

## Split configuration files

Use `sweets.include` to split a large configuration:

```lua
sweets.include("rules.lua")
sweets.include("parts/monitors.lua")
```

Paths resolve relative to the including file, and nested includes work the same
way. Included declarations execute immediately in the same installed or user
layer, so ordered rules and bindings keep their file order while sections such
as `sweets.general` may still appear only once in that complete layer.

Paths must be relative and cannot contain `..`. Absolute paths, missing files,
directories, repeated files, cycles, and symlinks whose targets leave the
configuration root reject the candidate. Included files use the same restricted
Lua environment and shared resource budget as the root.

## Validate the config

Validate the normal config path:

```sh
sweets --check-config
```

Validate another file:

```sh
sweets --check-config /path/to/sweets.lua
```

## General settings

```lua
sweets.general({
    background = "#06080A",
    mod_key = "SUPER",
})
```

| Field | Default | Allowed values |
| --- | --- | --- |
| `background` | `"#06080A"` | `#RRGGBB` or `#RRGGBBAA` |
| `mod_key` | `"SUPER"` | `"SUPER"` or `"ALT"` |

`MOD` in a keybinding uses `mod_key`.

## XWayland startup

```lua
sweets.xwayland({
    enabled = true,
})
```

`enabled` is a boolean and defaults to `true`. Sweets reserves its own rootless
X display before startup applications run and never passes through an outer
session's `DISPLAY`. Xwayland 24.1.0 is the supported minimum and 24.1.13 is the
accepted runtime. If XWayland fails, Sweets removes only X11 state and keeps
native Wayland clients, IPC, outputs, and compositor bindings running. It
prefers the same display when restarting, uses bounded exponential backoff, and
stops retrying after six consecutive failures. A generation that remains ready
for 30 seconds resets the failure window. If startup never succeeds, Sweets
continues as a native Wayland compositor without exporting `DISPLAY`.

Changing this setting during reload takes effect on the next compositor start.
Use `sweets msg xwayland` to inspect the current lifecycle, selected display,
generation, failure/retry state, separate X11 window counts, stale-display
warning, and whether a restart is required.
Ordinary managed X11 toplevels map through the common Sweets desktop; X11
layout changes and client-requested move/resize use the common held-presentation
and pointer-grab policy. Managed transient dialogs float and center on a live
parent. Override-redirect menus, tooltips, notifications, and self-positioned
windows retain their XWM geometry and stacking above ordinary windows without
appearing in layout, IPC view, border, or foreign-toplevel state. Clipboard and
primary selection bridge between native Wayland and X11 applications. XDND and
focused X11 keyboard grabs share Sweets' normal drag, focus, shortcut, lock,
and cancellation policy; broad toolkit, game, and mixed-scale acceptance is
still in progress. ICCCM focus models, startup/active-window focus-steal
protection, urgency, fullscreen/maximize/minimize, persistent above/below,
normal size/aspect/increment hints, and Motif border suppression are supported.
Sticky and shaded EWMH states remain intentionally unsupported.

Session lock hides all X11 content and denies X11 focus, selection, drag, and
keyboard-grab effects. Native VT pause suspends X11 input and presentation with
the rest of the desktop; a pending XWayland restart waits for session resume.
All clients connected to one X display share X11's trust domain and can inspect
or inject into other X11 clients. They cannot inspect or inject into unrelated
native Wayland clients through the X server.

See the dedicated [XWayland guide](XWayland.md) for application overrides,
mixed-DPI policy, diagnostics, crash recovery, and the X11 trust boundary.

## Layout

```lua
sweets.layout({
    default = "tile",
    master = 50,
})
```

`default` selects the layout new workspaces use: `"tile"` or `"centered"`.
`master` sets the initial extent of the master area: width when it is on the
left or right, and height when it is on the top or bottom. Use an integer from
`10` through `90`.

Each workspace keeps its own layout, ratio, and master orientation. A runtime
`layout` action overrides later default-layout reloads for that workspace.
The installed `MOD+W` binding runs `cycle_layout`, toggling the visible
workspace through `tile → centered → tile` using the same runtime override.

## Gaps

```lua
sweets.gaps({
    inner = 8,
    outer = 8,
    smart = true,
})
```

| Field | Default | Allowed values |
| --- | --- | --- |
| `inner` | `8` | Integer from `0` through `4096` |
| `outer` | `8` | Integer from `0` through `4096` |
| `smart` | `false` | `true` or `false` |

Inner gaps appear once between neighboring tiled windows. Outer gaps sit
inside the area left by panels. Smart gaps remove that outer margin when the
workspace has one tiled window. Floating windows do not count and do not
receive gaps. Fullscreen still covers the complete output.

## Borders

```lua
sweets.border({
    width = 2,
    smart = false,
    focused = "#C27AFF",
    unfocused = "#333338",
    urgent = "#F7768E",
})
```

Border widths use logical pixels. Set `width = 0` to disable borders. Colors
accept `#RRGGBB` and `#RRGGBBAA`, so optional alpha blends over the desktop.

Smart borders hide the border only when one tiled window is present. Floating
windows keep their border and do not affect that count. Fullscreen windows have
no border. An application requesting attention without permission to steal
focus uses the urgent color until it is focused or unmapped.

## Cursor

```lua
sweets.cursor({
    size = 24,
    -- theme = "Adwaita",
})
```

`size` is the logical cursor size from 8 through 128 pixels. Omit `theme` to
use `XCURSOR_THEME` or the system default. Sweets uses the selected XCursor
theme for application cursor-shape requests and compositor move/resize
cursors. Client cursor surfaces still take precedence.

Reload applies the new theme to future cursor requests without changing focus
or pointer locks. Missing or broken theme assets keep the built-in arrow.
Sweets also passes the cursor size and an explicitly configured theme to newly
started applications.

## Keyboard

```lua
sweets.keyboard({
    rules = "",
    model = "",
    layout = "us",
    variant = "",
    options = "",
    repeat_delay = 200,
    repeat_rate = 25,
    numlock = true,
})
```

| Field | Default | Notes |
| --- | --- | --- |
| `rules` | `""` | XKB rules name |
| `model` | `""` | XKB model |
| `layout` | `""` | Comma-separated XKB layouts |
| `variant` | `""` | Comma-separated XKB variants |
| `options` | `""` | Comma-separated XKB options |
| `repeat_delay` | `200` | `0` through `5000` milliseconds |
| `repeat_rate` | `25` | `0` through `100` repeats per second |
| `numlock` | `true` | `true` keeps Num Lock enabled; `false` keeps it disabled |

Empty XKB strings use the environment defaults. A repeat rate of `0` disables
key repeat. Sweets applies Num Lock at startup and reload, and synchronizes the
resulting LED state to physical keyboards.

## Touchpad and mouse settings

The optional global block applies to every physical libinput pointer:

```lua
sweets.input({
    natural_scroll = false,
    left_handed = false,
    middle_emulation = false,
    accel_speed = 0.0,
    accel_profile = "adaptive",
})
```

Selector blocks apply afterward in declaration order:

```lua
sweets.input("touchpad", {
    tap = true,
    tap_drag = true,
    tap_drag_lock = false,
    natural_scroll = true,
    disable_while_typing = true,
})

sweets.input("name:ELAN", {
    accel_speed = -0.25,
})
```

Selectors are:

- `pointer` for every pointer-capable device
- `touchpad` for pointers with tapping support
- `mouse` for pointers without tapping support
- `name:TEXT` for a non-empty, case-insensitive device-name substring

| Field | Allowed values |
| --- | --- |
| `tap` | `true` or `false` |
| `tap_drag` | `true` or `false` |
| `tap_drag_lock` | `true` or `false` |
| `natural_scroll` | `true` or `false` |
| `left_handed` | `true` or `false` |
| `middle_emulation` | `true` or `false` |
| `disable_while_typing` | `true` or `false` |
| `accel_speed` | Finite number from `-1.0` through `1.0` |
| `accel_profile` | `"adaptive"` or `"flat"` |

Omitted fields use that device's libinput defaults. Removing a field and
reloading restores its device default instead of retaining a stale Sweets
value. Unsupported settings are skipped for that device and do not invalidate
the config. Nested input devices keep their host defaults.

## Opening-window rules

Rules match exact initial window metadata in declaration order:

```lua
sweets.rule({
    backend = "xdg",
    app_id = "org.mozilla.firefox",
    workspace = 2,
})

sweets.rule({
    title = "Picture-in-Picture",
    floating = true,
    focus = false,
    size = { 960, 540 },
    position = "top-right",
    stacking = "above",
})

sweets.rule({
    backend = "xwayland",
    app_id = "steam",
    monitor = "DP-1",
})
```

At least one matcher is required: `backend`, `app_id`, `title`, `dialog`, or
`transient`. Backend values are `"xdg"` and `"xwayland"`. `app_id` means the
XDG app ID for native windows and the X11 class for XWayland windows. Strings
match exactly and case-sensitively; regex and Lua callbacks are not supported.

Later matching rules override only the properties they specify. Opening
properties are `workspace` (`1` through `10`), `monitor`, `floating`, `focus`,
`size`, `position`, `maximized`, `fullscreen`, and `stacking` (`"normal"`,
`"above"`, or `"below"`). Size and coordinate pairs use finite positive
values: values through `1` are work-area fractions and values above `1`
through `16384` are logical pixels. Position also accepts `"center"`,
`"top-left"`, `"top"`, `"top-right"`, `"left"`, `"right"`,
`"bottom-left"`, `"bottom"`, and `"bottom-right"`.

Rules cannot select workspace and monitor together, maximize and fullscreen
together, or combine floating-only geometry with `floating = false`. Size or
position implies floating when no explicit floating value exists. A config may
retain 128 rules and 32 KiB of rule text; individual strings remain limited to
256 bytes.

## Other settings

- [Keybindings](Keybindings.md)
- [Monitors and workspaces](Monitors-and-Workspaces.md)
- [Startup applications and environment](Startup-Applications.md)

## Reload

Saving, creating, replacing, deleting, or retargeting the installed, user, or
included config reloads it automatically. Sweets waits for a 100 ms quiet
period so an editor's save burst produces one reload, and a five-second
symlink-aware stamp check recovers from missed filesystem events. Watch and
load work runs outside the compositor event loop. Unrelated files in a watched
directory are ignored.

When an include candidate fails, the last valid configuration remains active
and Sweets also watches safe attempted paths from that failure. Creating or
fixing a missing leaf triggers another automatic attempt. Only the newest
reload generation can replace the active source watches.

Press `MOD+Shift+R` or run `sweets msg reload` to request the same reload
manually. Manual reload remains available if the filesystem watcher is
unavailable or to retry without changing the file.

A valid reload applies:

- Background color
- Keybindings
- Keyboard settings
- Physical touchpad and mouse settings
- Cursor theme and size
- The default master ratio
- Inner, outer, and smart gaps
- Border width, smart policy, and colors
- Monitor positions
- Workspace monitor homes
- Environment values for future commands
- XWayland startup policy for the next compositor start

An invalid reload keeps the last valid config. Fixing and saving the file
triggers another automatic attempt.

Output changes made by `wlr-randr` are temporary runtime overrides. The next
valid reload is authoritative: it clears the complete runtime override and
reapplies the Lua monitor rules, even when the Lua file itself did not change.
An invalid reload leaves the runtime override in place.

Reload does not:

- Close windows
- Change floating, maximized, minimized, or fullscreen state
- Move the pointer
- Restart startup applications
- Start or stop XWayland (a restart is required)

Deleting the user config automatically restores the installed layer. If no
installed layer exists, Sweets restores its built-in defaults.

## Lua restrictions

You can use normal Lua values, functions, loops, and arithmetic.

These libraries are available:

- `string`
- `table`
- `utf8`
- `math`

The config cannot access files, the network, native modules, or the shell.

Common limits:

| Item | Limit |
| --- | --- |
| Config file | 256 KiB |
| All config source bytes | 512 KiB |
| Root and included files | 32 |
| Include nesting | 16 levels |
| Lua memory | 16 MiB |
| Fields in one section | 32 |
| String or field name | 256 bytes |
| Active keybindings | 256 |
| Startup commands | 64 |
| Monitor rules | 32 |
| Input selector rules | 64 |
| Opening-window rules | 128 rules, 32 KiB retained text |
