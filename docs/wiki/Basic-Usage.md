# Basic usage

Sweets starts with its master-and-stack `tile` layout.

By default, the newest tiled window becomes the master on the left. Set
`layout.new_window` to `"stack"` to keep the existing master instead. Other
tiled windows share the stack on the right. Press `Super+I` to rotate the master clockwise
through left, top, right, and bottom. Press `Super+Shift+I` to rotate it in the
opposite direction. Inner, outer, and smart gaps are configured in
the [Lua configuration](Configuration.md#gaps). Window border width, smart
visibility, and focus or attention colors are configured under
[Borders](Configuration.md#borders).

## First login

1. Press `Super+Return` to open Foot.
2. Open more terminals to test tiling.
3. Press `Super+J` or `Super+K` to change focus.
4. Press `Super+Space` to toggle floating.
5. Press `Super+F` to toggle fullscreen.
6. Press `Super+Shift+F` to toggle maximize.
7. Press `Super+M` and `Super+Shift+M` to minimize and restore.
8. Press `Super+W` to cycle through tile, monocle, centered, grid, columns,
   deck, and dwindle.
9. Press `Super+Shift+Q` to exit Sweets.

## Window actions

| Action | Default input |
| --- | --- |
| Close a window | `Super+Q` |
| Focus the next or previous window | `Super+J` / `Super+K` |
| Focus by direction | `Super+H/L` or `Super+Arrow` |
| Move a tiled window | `Super+Shift+H/J/K/L` or `Super+Shift+Arrow` |
| Grow or shrink horizontally, or follow a single-axis layout after rotation | `Super+=` / `Super+-` |
| Grow or shrink vertically | `Super+Shift+=` / `Super+Shift+-` |
| Cycle the master clockwise / counterclockwise | `Super+I` / `Super+Shift+I` |
| Cycle tile / monocle / centered / grid / columns / deck / dwindle | `Super+W` |
| Toggle floating | `Super+Space` |
| Toggle fullscreen | `Super+F` |
| Toggle maximize | `Super+Shift+F` |
| Minimize / restore | `Super+M` / `Super+Shift+M` |

Hold `Super` and drag a floating window:

- Left mouse button: move
- Right mouse button: resize

See [Window management](Window-Management.md) for maximize, fullscreen, minimize,
restore, and taskbar behavior.

## Workspaces

Sweets has ten persistent workspaces by default. `workspace_mode = "shared"`
uses one set across all monitors; `workspace_mode = "per_monitor"` gives each
monitor its own numbered set.

| Action | Default input |
| --- | --- |
| Open workspace 1–9 | `Super+1` through `Super+9` |
| Open workspace 10 | `Super+0` |
| Move a window to a workspace | Add `Shift` to the workspace shortcut |

Moving a window with a workspace shortcut does not follow the window.

## Monitors

| Action | Default input |
| --- | --- |
| Focus an adjacent monitor | `Super+Ctrl+H/J/K/L` or `Super+Ctrl+Arrow` |
| Move a window to an adjacent monitor | Add `Shift` to the monitor shortcut |

Pointer entry also selects a monitor.

See [Monitors and workspaces](Monitors-and-Workspaces.md) for placement and
workspace pinning.

## Reload and exit

- `Super+Shift+R`: reload the config
- `Super+Shift+Q`: exit Sweets

Reload keeps your open windows, focus, and workspace state.

On the native backend, `Ctrl+Alt+F1` through `Ctrl+Alt+F12` switches virtual
terminals.
