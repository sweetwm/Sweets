# Configuration

Sweets uses Lua 5.4. It loads the installed defaults from
`PREFIX/share/sweets/sweets.lua`. It then applies optional user settings from:

```text
${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
```

If the user file is missing, the installed defaults remain active. An invalid
startup configuration reports an error and uses the built-in fallback.

The installed file defines the normal desktop shortcuts. User settings can
replace those bindings directly.

## Split configuration files

Use `sweets.include` to split a large configuration:

```lua
sweets.include("rules.lua")
sweets.include("parts/monitors.lua")
```

Paths resolve relative to the including file. Nested includes work the same way.
Rules and bindings keep their declaration order across included files. A section
such as `sweets.general` may appear only once per installed or user layer.

Paths must be relative and cannot contain `..`. Absolute paths, missing files,
directories, repeated files, cycles, and symlinks whose targets leave the
configuration root reject the config. Included files use the same Lua
restrictions and limits as the main file.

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
    workspace_mode = "shared",
    workspace_count = 10,
    workspace_move_follow = false,
    focus_cross_monitor = true,
    move_cross_monitor = true,
    drag_center_cursor = true,
})
```

| Field | Default | Allowed values | Effect |
| --- | --- | --- | --- |
| `background` | `"#06080A"` | `#RRGGBB` or `#RRGGBBAA` | Sets the desktop background color |
| `mod_key` | `"SUPER"` | `"SUPER"` or `"ALT"` | Sets the modifier represented by `MOD` |
| `workspace_mode` | `"shared"` | `"shared"` or `"per_monitor"` | Selects one global workspace set or an independent set on every monitor |
| `workspace_count` | `10` | Integer from `1` through `10` | Sets the number of usable workspaces |
| `workspace_move_follow` | `false` | Boolean | Selects the target workspace after moving the focused window there |
| `focus_cross_monitor` | `true` | Boolean | Continues directional focus onto an adjacent monitor when no local window exists in that direction |
| `move_cross_monitor` | `true` | Boolean | Carries a tiled window onto an adjacent monitor when no local move target exists in that direction |
| `drag_center_cursor` | `true` | Boolean | Centers a tiled window under the cursor when `MOD`+left-drag starts |

`MOD` in a keybinding uses `mod_key`.

In `"shared"` mode, selecting a workspace already visible on another monitor
focuses that monitor. A hidden workspace returns to its remembered or pinned
monitor; an empty workspace opens on the current monitor. In `"per_monitor"`
mode, the same number selects the current monitor's independent workspace,
dwm-style. A workspace pin redirects that number to its configured monitor in
either mode.

Workspace bindings and IPC actions above `workspace_count` are ignored. If a
reload lowers the count, windows on disabled workspaces move to the last usable
workspace. `workspace_move_follow = false` leaves focus on the current workspace;
`true` follows the moved window and keeps it focused on the target workspace.
The setting applies to both `workspace_move` bindings and the IPC
`move-to-workspace` action, and reloads take effect for subsequent moves.

`focus_cross_monitor = true` lets `focus_left`, `focus_right`, `focus_up`, and
`focus_down` enter an adjacent monitor when no local window exists in that
direction. Set it to `false` to keep directional focus on the current monitor.
Reloads apply to subsequent focus actions.

`move_cross_monitor = true` lets `move_left`, `move_right`, `move_up`, and
`move_down` carry a tiled window onto an adjacent monitor at a local edge. The
window enters that monitor's visible workspace and remains focused. Set it to
`false` to keep directional moves local. Explicit `move_output_*` actions are
unaffected. Reloads apply to subsequent moves.

`drag_center_cursor = true` centers a tiled window under the pointer when a
`MOD`+left-drag starts. Set it to `false` to preserve the original grab point.
Floating windows and client-requested moves always preserve their grab point.
Reloads apply to later grabs without moving an active drag.

If no configuration file exists or startup falls back to built-in defaults,
`workspace_mode` is `"shared"`, ten workspaces remain usable, and
`workspace_move_follow` is `false`. Both cross-monitor policies remain enabled.
Tiled `MOD`+left-drags also start centered under the cursor.

## XWayland startup

```lua
sweets.xwayland({
    enabled = true,
})
```

`enabled` is a boolean and defaults to `true`. It starts Sweets' private
XWayland server for X11 applications. Xwayland 24.1.0 or newer is required.

Changing this setting during reload takes effect after the next Sweets login.
Native Wayland applications remain available if XWayland fails.

Do not set `DISPLAY` yourself. Sweets supplies the correct value to startup
applications and keybindings.

See the dedicated [XWayland guide](XWayland.md) for application overrides,
mixed-DPI policy, diagnostics, crash recovery, and the X11 trust boundary.

## Layout

```lua
sweets.layout({
    default = "tile",
    master = 50,
    master_position = "left",
    new_window = "master",
    reorder_ratio = 0.3,
    cycle = { "tile", "monocle", "centered", "grid", "columns", "deck", "dwindle" },
})
```

`default` selects the layout new workspaces use: `"tile"`, `"monocle"`,
`"centered"`, `"grid"`, `"columns"`, `"deck"`, or `"dwindle"`.
`master` sets the initial master-area size. It controls the master/stack split
for tile and deck, the centered master band, and dwindle's outermost split.
Left/right positions use it as width; top/bottom positions use it as height.
Monocle, grid, and columns do not use the master ratio.
Monocle gives every tiled client the complete usable area and presents only the
most recently focused tiled client; floating windows remain visible. Use a
`master` integer from `10` through `90`.

`master_position` sets the initial master side for each workspace and accepts
`"left"`, `"right"`, `"top"`, or `"bottom"`. Tile, columns, deck, and dwindle
use all four sides. Centered uses left/right for its vertical master-column axis
and top/bottom for its horizontal master-row axis. Grid and monocle ignore the
position while active. Switching through centered preserves the exact side for
the next four-way layout. The built-in default is `"left"`.

`new_window` controls where a new tiled window opens. `"master"` makes it the
first tiled window. `"stack"` keeps the existing master and adds the new window
after the existing tiled windows. The default is `"master"`, including when no
configuration can be loaded. Reload changes only windows mapped afterward;
already mapped windows keep their order. Floating windows are unaffected.

`reorder_ratio` sets how far the dragged tile's leading edge must cross a
neighboring tile before the drop moves past it. It accepts numbers from `0.1`
through `0.9` and defaults to `0.3`; these values mean literal 10% through 90%
penetration into the neighbor. The threshold works in both directions and
across tile, centered, grid, columns, and dwindle layouts. Sweets uses
perpendicular overlap to select the intended neighbor and retains the last
entered one across a gap until another is entered. Monocle keeps its tiled
order; deck permits movement between master and stack while preserving order
among its overlapping stack members. Cross-workspace drops continue to place
directly in the destination. Reload affects later drags, while an active drag
keeps the value it started with.

`cycle` controls the order used by `cycle_layout` and `cycle_layout_reverse`.
It must be a non-empty list of unique layout names. You can omit layouts or
reorder them. If `cycle` is omitted, Sweets uses the complete registry order
shown above. A reload changes subsequent cycle actions without changing the
current layout immediately. If the current layout is absent, forward cycling
selects the first entry and reverse cycling selects the last.

`reset_layout` restores the visible workspace's active layout to the current
configured ratio, position, and even resize weights that layout uses.
`reset_all_layouts` applies the same reset to every enabled workspace, including
hidden and empty workspaces. Both actions preserve the active layout, window
order, focus, floating geometry, and workspace assignments. Monocle is a no-op.
The installed bindings are `MOD+U` and `MOD+Shift+U`.

Deck keeps the first tiled window in the master slot and assigns every other
tiled window to one shared stack slot. Only the most recently focused stack
window is presented. Both master-position actions rotate deck through left,
top, right, and bottom.

Dwindle recursively divides the remaining work area, alternating between two
split directions. The master ratio controls its outermost split; deeper splits
start evenly and retain independent runtime resize ratios. Both master-position
actions rotate the complete recursive pattern through left, top, right, and
bottom.

Keyboard resize follows physical screen axes. `resize_grow` and
`resize_shrink` are normally horizontal. Their `_vertical` variants are
strictly vertical. Grow enlarges the focused tiled window against an adjacent
window. In Tile with exactly two tiled windows, Deck, and Columns, the
unshifted actions follow the layout's single owned axis after a Top or Bottom
rotation. Otherwise, an action with no boundary on its axis does nothing.

Each workspace keeps its own layout, ratio, and master orientation. Runtime
layout, resize, and master-position changes override the corresponding later
default reloads for that workspace. Reloading `master_position` updates only
workspaces whose orientation has not been changed at runtime.
Resetting a ratio or position clears that runtime override. Later reloads can
therefore update the restored setting again.
The installed `MOD+W` and `MOD+Shift+W` bindings move forward and backward
through the configured cycle. Both use the same per-workspace runtime override.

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

| Field | Default | Allowed values | Effect |
| --- | --- | --- | --- |
| `width` | `2` | Integer from `0` through `64` | Sets the border width in logical pixels |
| `smart` | `false` | `true` or `false` | Hides the border for one tiled window |
| `focused` | `"#C27AFF"` | `#RRGGBB` or `#RRGGBBAA` | Sets the focused border color |
| `unfocused` | `"#333338"` | `#RRGGBB` or `#RRGGBBAA` | Sets the unfocused border color |
| `urgent` | `"#F7768E"` | `#RRGGBB` or `#RRGGBBAA` | Sets the attention border color |

Smart borders hide the border only when one tiled window is present. Floating
windows keep their border and do not affect that count. Fullscreen windows have
no border. An application requesting attention without permission to steal
focus uses the urgent color until it is focused or unmapped.

## Private special workspace

```lua
sweets.special({
    dim = "#000000A6",
})
```

`dim` accepts `#RRGGBB` or `#RRGGBBAA` and defaults to `"#000000A6"`.
Sweets keeps one special workspace outside the numbered workspace set. It has
its own layout, resize, floating, fullscreen, minimize, and focus history, and
keeps that state while hidden. Reloading the color does not move or reveal any
window.

The visible overlay is modal. Special windows are above the dimmer; ordinary
windows, panels, and the background are below it, while overlay-layer and input
method surfaces remain usable. `focus_output_*` explicitly moves the overlay to
an adjacent monitor. Pointer motion does not move it. Direct scanout is disabled
on the host monitor while the overlay is visible.

This is a private workflow, not a security boundary. Same-user applications and
authorized capture clients can still observe content; use session lock when
confidentiality is required.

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

| Field | Default | Allowed values |
| --- | --- | --- |
| `size` | `24` | Integer from `8` through `128` |
| `theme` | System default | Installed XCursor theme name |

Reload applies the new theme to future cursor requests without changing focus
or pointer locks. Missing or broken theme assets keep the built-in arrow.
Sweets also passes the cursor size and an explicitly configured theme to newly
started applications.

## Pointer following

```lua
sweets.pointer({
    follow_focus = true,
    follow_focus_restore = true,
    follow_workspace = true,
    follow_new_window = true,
    follow_new_window_dialogs = false,
    hide_when_following = false,
})
```

| Field | Built-in default | Allowed values | Effect |
| --- | --- | --- | --- |
| `follow_focus` | `false` | Boolean | Moves the pointer to the newly focused window after an explicit focus action |
| `follow_focus_restore` | `false` | Boolean | Restores the window's last pointer position instead of using its center |
| `follow_workspace` | `false` | Boolean | Moves the pointer to the destination of an explicit workspace change |
| `follow_new_window` | `false` | Boolean | Moves the pointer to a newly opened window after it receives focus |
| `follow_new_window_dialogs` | `true` | Boolean | Includes managed dialogs and transient windows in new-window following |
| `hide_when_following` | `false` | Boolean | Hides the cursor after automatic following until physical pointer input |

The installed default config enables focus, workspace, and new-window following
with position restoration. It disables dialog following and cursor hiding.
Focus following
applies to `focus_left`, `focus_right`, `focus_up`, `focus_down`, `focus_next`,
`focus_previous`, and `focus_output_*` actions. An action with no new focus
does not move the pointer. Sweets also leaves the pointer alone during an active
pointer grab.

When `follow_focus_restore` is `true`, Sweets restores the last physical
pointer position recorded within each window. It keeps the same relative
position when that window moves or resizes. A window with no remembered
position uses its center. Programmatic and virtual pointer moves do not replace
the remembered position.

When `follow_workspace` is `true`, an explicit workspace switch moves the
pointer to the focused window on that workspace. It uses the restoration policy
above. An empty workspace uses the destination output's center. Moving a window
also follows when `workspace_move_follow` selects its destination. Failed,
same-workspace, pointer-driven, and automatic repair actions do not move the
pointer.

When `follow_new_window` is `true`, Sweets centers the pointer on a newly opened
managed window after it receives keyboard focus and is ready to display. It
applies only to the window's first map. Menus, tooltips, context menus,
layer-shell surfaces, and unmanaged XWayland windows are excluded. Managed
dialogs are included when they receive focus unless
`follow_new_window_dialogs = false`. Disabling dialog following leaves the
dialog's normal keyboard focus unchanged and only suppresses the pointer move.
An ordinary window made floating by a window rule is not treated as a dialog.
A window rule with `focus = false` also prevents following.

When `hide_when_following` is `true`, a successful automatic follow hides the
cursor. Physical pointer motion, a button, or scrolling reveals it. Virtual
pointer input and application cursor-shape changes do not reveal it. Reloading
the option to `false` reveals a cursor hidden by this setting immediately.

Reloading these settings affects later focus, workspace, and window-opening
decisions. It does not move the pointer immediately. If no valid config can be
loaded, the master follow switches and `hide_when_following` use the built-in
`false` fallback. The dialog modifier is inert while `follow_new_window` is
disabled.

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

At least one matcher is required.

| Matcher | Allowed values | Meaning |
| --- | --- | --- |
| `backend` | `"xdg"` or `"xwayland"` | Matches the window backend |
| `app_id` | String | Matches an XDG app ID or X11 class |
| `title` | String | Matches the initial window title |
| `dialog` | `true` or `false` | Matches dialog windows |
| `transient` | `true` or `false` | Matches windows with a parent |

Strings match exactly and case-sensitively. Regular expressions and Lua
callbacks are not supported.

Later matching rules override only the properties they specify.

| Property | Allowed values | Effect |
| --- | --- | --- |
| `workspace` | Integer from `1` through `10` | Opens on a workspace |
| `monitor` | Connector name | Opens on a monitor |
| `floating` | `true` or `false` | Selects floating or tiled placement |
| `focus` | `true` or `false` | Controls initial focus |
| `size` | `{ width, height }` | Sets the initial floating size |
| `position` | Pair or named position | Sets the initial floating position |
| `maximized` | `true` or `false` | Opens maximized |
| `fullscreen` | `true` or `false` | Opens fullscreen |
| `stacking` | `"normal"`, `"above"`, or `"below"` | Sets floating stacking order |

Size and coordinate values through `1` are work-area fractions. Larger values
through `16384` are logical pixels.

Named positions are `"center"`, `"top-left"`, `"top"`, `"top-right"`,
`"left"`, `"right"`, `"bottom-left"`, `"bottom"`, and `"bottom-right"`.

Rules cannot combine:

- `workspace` with `monitor`
- `maximized` with `fullscreen`
- Floating size or position with `floating = false`

Size or position implies floating when `floating` is omitted. A config can
contain 128 rules and 32 KiB of rule text. Each string is limited to 256 bytes.

## Other settings

- Binding specifications may contain one combination or a whitespace-separated
  sequence of up to eight combinations. See the timeout, cancellation,
  ambiguity, and shortcut-inhibition rules in [Keybindings](Keybindings.md).
- [Keybindings](Keybindings.md)
- [Monitors and workspaces](Monitors-and-Workspaces.md)
- [Startup applications and environment](Startup-Applications.md)

## Reload

Sweets reloads automatically when the installed, user, or included config files
change.

Press `MOD+Shift+R` or run `sweets msg reload` to reload manually.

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

Output changes made by `wlr-randr` last only for the current session. The next
valid reload reapplies the Lua monitor rules. An invalid reload keeps the
current output settings.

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
