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

## Standard output tools

Sweets supports `wlr-output-management-unstable-v1`. Standard tools such as
`wlr-randr` can inspect and temporarily change position, advertised mode,
scale, transform, and enabled state:

```sh
wlr-randr --json
wlr-randr --dryrun --output DP-1 --scale 1.25
wlr-randr --output DP-1 --scale 1.25
```

`--dryrun` validates the complete requested topology without changing it.
Apply is also atomic: unsupported modes, custom modes, invalid scale or
transform, overlap, overflow, stale state, and disabling every connected
monitor fail without partially moving the desktop.

Changes made by an output tool are session-only. They do not edit
`sweets.lua`. The next valid config reload clears the complete runtime output
override and reapplies the Lua monitor rules. An invalid reload keeps both the
last valid Lua config and the current runtime output state. Lua rules for a
monitor that was disconnected when the tool applied remain underneath the
runtime layer and still apply if that monitor reconnects.

## Night light

On native DRM outputs with a hardware gamma table, Sweets supports
`wlr-gamma-control-unstable-v1`. An external scheduler owns color-temperature
policy. For example:

```sh
gammastep -m wayland -l 56.95:24.10 -t 3500:3500 -r
```

Stop the client with `Ctrl+C` to restore the identity color ramp. A disconnect
or crash also restores it. Unsupported outputs reject only their gamma
control; output management, locking, capture, and normal rendering continue.
When a monitor is disconnected or rebuilt, Sweets retires only that monitor's
gamma control. Night-light ramps on unaffected monitors stay active.

Gamma affects physical scanout, including direct scanout and the lock screen.
Screenshots and screen sharing capture Sweets' rendered content before the
hardware gamma table. Sweets does not advertise color-management or HDR
support through this protocol.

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
