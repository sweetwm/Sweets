# Workspaces

See [Monitors and workspaces](Monitors-and-Workspaces.md#pin-a-workspace).

## Private special workspace

Sweets also provides one persistent workspace outside the numbered set. Show
or hide it with `special_toggle`, and send the focused window there with
`special_move`. The latter does not reveal it. For example:

```lua
sweets.special({ dim = "#000000A6" })
sweets.bind("MOD+s", "special_toggle")
sweets.bind("MOD+Shift+s", "special_move")
```

It behaves like an ordinary workspace for layouts, focus, tiled and floating
windows, resizing, fullscreen, maximize, and minimize. New ordinary windows
open there while it is visible unless an explicit opening rule chooses another
workspace or monitor. Closing its final window hides it automatically.

The visible workspace is a modal overlay on the selected monitor. Use an
explicit output-focus action to move it to another monitor; merely moving the
pointer never moves it. It is intentionally absent from the numbered workspace
protocol. See [Configuration](Configuration.md#private-special-workspace) for
the visual and security contract.
