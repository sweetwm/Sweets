# Window management

Sweets keeps tiled or floating placement when a window is maximized,
fullscreen, or minimized.

Managed X11 windows use these same policies through Sweets' supervised
XWayland server. X11 dialogs, menus, tooltips, urgency, focus models, normal
size hints, and border requests are translated at the shell boundary rather
than managed as a separate desktop. See [XWayland](XWayland.md) for runtime,
mixed-DPI, and application guidance.

## Maximize

The installed Lua config binds `Super+Shift+F`.

A maximized window fills the area left by panels while keeping the configured
outer gap and normal border policy. Other ordinary windows on the workspace
are hidden until maximize ends. Panels and applicable top or overlay surfaces
remain available.

Maximize is different from fullscreen. Fullscreen covers the complete monitor,
has no border or gap, and can use direct scanout. Switching between maximize
and fullscreen keeps one underlying normal state.

## Minimize and restore

The installed Lua config binds `Super+M` to minimize the focused window and
`Super+Shift+M` to restore the most recently minimized window.

A minimized window keeps its workspace and prior tiled, floating, maximized,
or fullscreen state. It does not occupy a tile, render, receive input, or keep
the session awake. Focus moves to another available window.

Restore returns the window to its original workspace and focuses it. Supported
taskbars can also minimize, restore, activate, maximize, and fullscreen windows.

Sweets publishes both the modern ext foreign-toplevel list and the older wlr
foreign-toplevel management protocol. Modern taskbars can observe each mapped
window's stable identifier, title, application ID, and close lifecycle. The wlr
protocol remains the control path for window actions.

These desktop-wide lists are hidden from applications launched through a
restricted Wayland security context.

## Master position

Each workspace keeps its own layout and master position. The tile layout starts
on the left.
`Super+I` cycles clockwise:

`left → top → right → bottom → left`

`Super+Shift+I` cycles counterclockwise:

`left → bottom → right → top → left`

Changing position keeps tiled order and focus. Geometry, borders, hit testing,
popups, and input resize axes advance together through the held-presentation
transaction, so clients never see a partially rotated layout.

## Centered layout

The `centered` layout places the master in a centered column and alternates
stack windows between the right and left columns. With one window it fills the
work area. With two windows it uses a normal two-way split because centering one
side window would be unbalanced.

Centered has two orientations. `Super+I` and `Super+Shift+I` both toggle between
them because forward and reverse are identical for a two-state cycle:

`vertical (left/right stacks) ↔ horizontal (top/bottom stacks)`

The horizontal form is the exact rotated topology: the master becomes a
centered row and stack windows alternate bottom/top. Pointer master resize grows
the centered area symmetrically, and stack resize changes only the selected side
column or row.

`Super+W` toggles the visible workspace through the complete layout cycle:

`tile → centered → tile`

The cycle starts from that workspace's latest requested layout, so repeated
presses and reversals during an active presentation transaction still land on
the parity-correct result. Select either layout directly instead with:

```lua
sweets.bind("MOD+W", "layout", "centered")
sweets.bind("MOD+Shift+W", "layout", "tile")
```

You can bind the same actions yourself:

```lua
sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")
sweets.bind("MOD+I", "cycle_master_position")
sweets.bind("MOD+Shift+I", "cycle_master_position_reverse")
```

## Dialogs and attention

Cross-client dialogs can use XDG foreign handles to establish their parent.
Sweets places a late-parented dialog on its parent's workspace, floats it over
the parent, and keeps existing keyboard focus unless the dialog is focused
normally.

An application system bell associated with an unfocused window marks that
window urgent. The urgent border clears when the window receives focus. A bell
for the focused window, an unknown surface, or no particular window does not
move focus.
