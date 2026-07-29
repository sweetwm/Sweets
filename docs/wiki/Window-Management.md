# Window management

Sweets keeps tiled or floating placement when a window is maximized,
fullscreen, or minimized.

## Maximize

Press `Super+Shift+F`.

A maximized window fills the area left by panels while keeping the configured
outer gap and normal border policy. Other ordinary windows on the workspace
are hidden until maximize ends. Panels and applicable top or overlay surfaces
remain available.

Maximize is different from fullscreen. Fullscreen covers the complete monitor,
has no border or gap, and can use direct scanout. Switching between maximize
and fullscreen keeps one underlying normal state.

## Minimize and restore

Press `Super+M` to minimize the focused window. Press `Super+Shift+M` to restore
the most recently minimized window.

A minimized window keeps its workspace and prior tiled, floating, maximized,
or fullscreen state. It does not occupy a tile, render, receive input, or keep
the session awake. Focus moves to another available window.

Restore returns the window to its original workspace and focuses it. Supported
taskbars can also minimize, restore, activate, maximize, and fullscreen windows.

You can bind the same actions yourself:

```lua
sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")
```
