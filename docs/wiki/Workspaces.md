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
