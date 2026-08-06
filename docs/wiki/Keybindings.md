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
| `MOD+=` or `MOD+KP_Add` | Grow horizontally, or follow a single-axis layout after rotation |
| `MOD+-` or `MOD+KP_Subtract` | Shrink horizontally, or follow a single-axis layout after rotation |
| `MOD+Shift+=` or `MOD+Shift+KP_Add` | Grow the focused tiled window vertically |
| `MOD+Shift+-` or `MOD+Shift+KP_Subtract` | Shrink the focused tiled window vertically |
| `MOD+I` | Cycle the master position clockwise |
| `MOD+Shift+I` | Cycle the master position counterclockwise |
| `MOD+U` | Reset the visible workspace's active layout |
| `MOD+Shift+U` | Reset the active layout on every enabled workspace |

## Add a binding

```lua
sweets.bind("MOD+N", "spawn", { "firefox", "--new-window" })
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

## Key sequences

Separate combinations with whitespace to create an XMonad-, Emacs-, or
Vim-style sequence:

```lua
sweets.bind("MOD+B f", "spawn", { "firefox" })
sweets.bind("MOD+B c", "spawn", { "chromium" })
sweets.bind("Ctrl+X Ctrl+S", "reload")
```

A sequence contains one through eight combinations. Each combination has exact
modifiers: `MOD+B f` means press and release `MOD+B`, then press unmodified
`f`. Continuing to hold `MOD` while pressing `f` does not match.

After an accepted prefix, Sweets waits one second for the next step and
refreshes that deadline after every accepted step. A mismatch cancels the
sequence and consumes that press and release. A timeout cancels the sequence,
and the next key is handled normally.

One binding cannot be the prefix of another because that would make immediate
dispatch ambiguous. For example, `MOD+B` cannot coexist with `MOD+B f`, while
`MOD+B f` and `MOD+B c` can coexist. Reloading bindings, replacing the keymap,
entering session lock, or switching VTs cancels a pending sequence.

While a focused client inhibits shortcuts, ordinary sequences are forwarded
to it and do not enter sequence state. A sequence ending in
`toggle_shortcuts_inhibit` remains compositor-owned so it can serve as the
configured escape hatch.

## Remove a binding

```lua
sweets.unbind("MOD+Space")
sweets.unbind("MOD+B f")
```

Unbinding removes the exact sequence. Defining the same sequence twice in one
configuration layer is an error.

## Actions

| Action | Argument |
| --- | --- |
| `spawn` | Command table |
| `close` | None |
| `quit` | None |
| `reload` | None |
| `toggle_floating` | None |
| `special_toggle` | None; show or hide the private special workspace |
| `special_move` | None; move the focused window into the special workspace without showing it |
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
| `resize_grow_vertical`, `resize_shrink_vertical` | None |

Resize actions use physical screen axes. Grow enlarges the focused tiled window
against an adjacent window. In Tile with exactly two tiled windows, Deck, and
Columns, the unshifted actions follow the layout's single owned axis after a
Top or Bottom rotation. Otherwise, an action with no boundary on its axis does
nothing.

## Commands do not use a shell

Pass the executable and each argument as separate values:

```lua
sweets.bind("MOD+N", "spawn", { "firefox", "--new-window" })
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
