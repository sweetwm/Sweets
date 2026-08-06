# Keybindings

Bindings use one key combination and one action.

## Default keybindings

`MOD` is `Super` by default.

These defaults come from the installed `sweets.lua`. Your user config can
replace them directly.

| Keys | Action |
| --- | --- |
| `MOD+Return` | Open Foot |
| `MOD+Q` | Close the focused window |
| `MOD+Shift+Q` | Exit Sweets |
| `MOD+Shift+R` | Reload the config |
| `MOD+Space` | Toggle floating |
| `MOD+F` | Toggle fullscreen |
| `MOD+Shift+F` | Toggle maximize |
| `MOD+M` | Minimize the focused window |
| `MOD+Shift+M` | Restore the most recently minimized window |
| `MOD+J/K` | Focus next or previous |
| `MOD+H/L` | Focus left or right |
| `MOD+Arrow` | Focus by direction |
| `MOD+Shift+H/J/K/L` | Move by direction |
| `MOD+Shift+Arrow` | Move by direction |
| `MOD+Ctrl+H/J/K/L` | Focus an adjacent monitor |
| `MOD+Ctrl+Arrow` | Focus an adjacent monitor |
| `MOD+Ctrl+Shift+H/J/K/L` | Move to an adjacent monitor |
| `MOD+Ctrl+Shift+Arrow` | Move to an adjacent monitor |
| `MOD+1..9` | Open workspace 1 through 9 |
| `MOD+0` | Open workspace 10 |
| `MOD+Shift+1..9/0` | Move the focused window to a workspace |
| `MOD+=` or `MOD+KP_Add` | Grow the master area |
| `MOD+-` or `MOD+KP_Subtract` | Shrink the master area |
| `MOD+I` | Cycle the master position clockwise |
| `MOD+Shift+I` | Cycle the master position counterclockwise |
| `MOD+U` | Reset the visible workspace's active layout |
| `MOD+Shift+U` | Reset the active layout on every enabled workspace |

## Add a binding

```lua
sweets.bind("MOD+B", "spawn", { "firefox", "--new-window" })
sweets.bind("MOD+W", "close")
sweets.bind("MOD+2", "workspace", 2)
```

Supported modifiers:

- `MOD`
- `Ctrl`
- `Shift`
- `Alt`
- `Super`

The last part is an XKB key name. Key names are case-insensitive.

## Remove a binding

```lua
sweets.unbind("MOD+Space")
```

Defining the same key twice is an error.

## Actions

| Action | Argument |
| --- | --- |
| `spawn` | Command table |
| `close` | None |
| `quit` | None |
| `reload` | None |
| `toggle_floating` | None |
| `toggle_fullscreen` | None |
| `toggle_maximize` | None |
| `minimize` | None |
| `restore_minimized` | None |
| `focus_next`, `focus_prev` | None |
| `layout` | `"tile"`, `"monocle"`, `"centered"`, `"grid"`, `"columns"`, `"deck"`, or `"dwindle"` |
| `cycle_layout`, `cycle_layout_reverse` | None |
| `reset_layout`, `reset_all_layouts` | None |
| `cycle_master_position`, `cycle_master_position_reverse` | None |
| `focus_left`, `focus_right`, `focus_up`, `focus_down` | None |
| `focus_output_left`, `focus_output_right`, `focus_output_up`, `focus_output_down` | None |
| `move_left`, `move_right`, `move_up`, `move_down` | None |
| `move_output_left`, `move_output_right`, `move_output_up`, `move_output_down` | None |
| `workspace` | Workspace number `1` through `10`; values above `workspace_count` are ignored |
| `workspace_move` | Workspace number `1` through `10`; values above `workspace_count` are ignored; follows when `workspace_move_follow` is enabled |
| `resize_grow`, `resize_shrink` | None |

## Commands do not use a shell

Pass the executable and each argument as separate values:

```lua
sweets.bind("MOD+B", "spawn", { "firefox", "--new-window" })
```

Shell syntax is not supported. Pipes, redirects, and variable expansion do not
work in command tables.

A command table can contain up to 32 strings and 4096 bytes.

To force an application onto X11, use `env` as the executable so the override
remains a direct argument array:

```lua
sweets.bind("MOD+Shift+B", "spawn", {
    "env", "GDK_BACKEND=x11", "gtk4-demo",
})
```

Sweets supplies its private `DISPLAY`; do not hard-code a display number. See
[XWayland](XWayland.md#force-an-application-to-use-x11) for toolkit examples.
