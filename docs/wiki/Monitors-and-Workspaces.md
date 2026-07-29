# Monitors and workspaces

Sweets has ten persistent workspaces.

Each active monitor shows a different workspace.

## Monitor configuration

Use connector names from the Sweets log:

```lua
sweets.monitor("DP-1", {
    position = { -2560, 0 },
    mode = { 2560, 1440 },
    refresh_hz = 144,
    scale = 1.5,
    transform = "normal",
    enabled = true,
})
sweets.monitor("eDP-1", { enabled = false })
```

Positions use logical coordinates. Modes use physical pixels. Refresh rates use
hertz; `60` can match a normal 59.94 Hz advertised mode. Scale accepts values
from `0.1` through `16` in exact `1/120` increments.

Transforms are `normal`, `90`, `180`, `270`, `flipped`, `flipped-90`,
`flipped-180`, and `flipped-270`. A quarter-turn transform swaps the logical
width and height before monitor placement is checked.

Rules:

- Each connector can appear once.
- Every rule must set at least one field.
- Active monitor rectangles cannot overlap.
- Unlisted monitors are placed left to right.
- Unsupported modes and refresh rates reject a live reload.
- Invalid scales, transforms, transformed sizes, and overlaps reject a reload.
- Sweets refuses to disable every connected monitor.
- Rules and workspace pins for disconnected or disabled monitors are kept.
- Removing a field returns it to the monitor's default policy.

Run `sweets --check-config` after editing the rules.

Config validation checks syntax and numeric limits. Sweets checks hardware
support and overlap when the monitors are active. An unchanged reload does not
reset the output.

## Pin a workspace

Pin a workspace to a connector:

```lua
sweets.workspace(1, { monitor = "eDP-1" })
sweets.workspace(4, { monitor = "DP-1" })
```

Workspace numbers are `1` through `10`.

If a pinned monitor disconnects:

- The workspace remains available on another monitor.
- The pin is kept.
- The workspace returns when the monitor reconnects.

A workspace is never shown on two monitors at the same time.

## Default shortcuts

| Action | Keys |
| --- | --- |
| Open workspace 1–9 | `MOD+1` through `MOD+9` |
| Open workspace 10 | `MOD+0` |
| Move a window to a workspace | Add `Shift` |
| Focus an adjacent monitor | `MOD+Ctrl+H/J/K/L` or `MOD+Ctrl+Arrow` |
| Move a window to an adjacent monitor | Add `Shift` |

See [Keybindings](Keybindings.md) to change these shortcuts.

## Current output settings

Lua can set monitor position, physical mode, refresh rate, fractional scale,
transform, and enabled state. Adaptive sync, HDR, and tearing are not available
yet.
