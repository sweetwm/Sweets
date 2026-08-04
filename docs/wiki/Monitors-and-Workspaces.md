# Monitors and workspaces

Sweets has ten persistent workspaces by default. Their relationship to monitors
is selected by `general.workspace_mode`.

With the default `"shared"` mode, each active monitor shows a different member
of one global workspace set. With `"per_monitor"`, every monitor has its own
independent workspaces 1 through 10, dwm-style.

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

Use `wlr-randr` to inspect or temporarily change monitor position, mode, scale,
transform, and enabled state:

```sh
wlr-randr --json
wlr-randr --dryrun --output DP-1 --scale 1.25
wlr-randr --output DP-1 --scale 1.25
```

`--dryrun` checks the complete request without changing anything. Invalid
requests do not partially change the desktop.

Changes made by an output tool last only for the current session. They do not
edit `sweets.lua`. The next valid config reload reapplies the Lua monitor rules.

## Night light

On supported monitors, use an external tool to adjust color temperature. For
example:

```sh
gammastep -m wayland -l 56.95:24.10 -t 3500:3500 -r
```

Stop Gammastep with `Ctrl+C` to restore normal colors. A disconnect or crash also
restores them. Unsupported monitors continue working without night light.

Night light affects the monitor and lock screen. It does not change screenshots
or screen-sharing streams.

## Pin a workspace

Pin a workspace to a connector:

```lua
sweets.workspace(1, { monitor = "eDP-1" })
sweets.workspace(4, { monitor = "DP-1" })
```

Workspace numbers are `1` through the configured `workspace_count` (10 by
default, with a maximum of 10).

If a pinned monitor disconnects:

- The workspace remains available on another monitor.
- The pin is kept.
- The workspace returns when the monitor reconnects.

In shared mode, one logical workspace is never shown on two monitors at the
same time. In per-monitor mode, equal numbers on different monitors are
independent workspaces. A pin makes that number belong to its configured
monitor in either mode.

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
transform, and enabled state. Sweets does not support adaptive sync, HDR, or
tearing configuration.
