# Window management

Sweets remembers whether a window was tiled or floating when it is maximized,
fullscreen, or minimized. Managed X11 windows use the same behavior.

## Maximize and fullscreen

The default maximize shortcut is `Super+Shift+F`.

A maximized window fills the area left by panels. It keeps the configured outer
gap and border. Other windows on that workspace are hidden.

Fullscreen covers the complete monitor. It has no gaps or border.

## Minimize and restore

The default shortcuts are:

- `Super+M`: minimize the focused window.
- `Super+Shift+M`: restore the most recently minimized window.

A minimized window keeps its workspace and previous state. It does not occupy a
tile, receive input, or keep the session awake.

Restoring a window returns it to its original workspace and focuses it.
Compatible taskbars can also minimize, restore, activate, maximize, fullscreen,
and close windows.

## Master position

Each workspace keeps its own layout and master position. The `tile` layout
starts with the master on the left.

`Super+I` cycles clockwise:

```text
left → top → right → bottom → left
```

`Super+Shift+I` cycles counterclockwise:

```text
left → bottom → right → top → left
```

Changing the master position keeps the tiled order and focus.

## Monocle layout

The `monocle` layout gives every tiled window the complete usable work area and
shows only the most recently focused tiled window. `Super+J` and `Super+K`
cycle through the hidden tiled stack. Floating windows remain visible above the
monocle window.

Monocle does not use the master ratio or master position, and maximizing an
already-full tiled monocle window is a no-op. Fullscreen remains available
because it also covers panels and other reserved output areas.

## Centered layout

The `centered` layout places the master in the center. Other windows alternate
between the two sides.

With one window, it fills the work area. With two windows, Sweets uses an even
two-way split.

`Super+I` and `Super+Shift+I` switch between these orientations:

```text
vertical columns ↔ horizontal rows
```

Master resizing changes both sides evenly. Resizing a stack changes only that
side.

## Grid layout

The `grid` layout packs tiled windows row by row into
`ceil(sqrt(window count))` columns. A short final row stretches across the full
width. Vertical divider weights are independent per row, while horizontal
divider weights resize adjacent rows.

## Columns layout

The `columns` layout gives every tiled window one full-height column. Dragging
a shared divider changes the two adjacent column widths. These proportions are
remembered when switching layouts.

`Super+I` and `Super+Shift+I` rotate through four orientations. Left and right
produce vertical columns in forward and reverse order; top and bottom produce
horizontal rows in forward and reverse order. Tiled order and focus do not
change.

## Deck layout

The `deck` layout keeps the first tiled window in a master slot. Every other
tiled window shares one deck slot, where only the most recently focused member
is shown. `Super+J` and `Super+K` cycle through the deck members, and floating
windows remain visible above both tiled slots.

Master resizing moves only the divider between the master and deck slots.
`Super+I` and `Super+Shift+I` rotate the master through left, top, right, and
bottom while preserving tiled order and focus.

## Dwindle layout

The `dwindle` layout recursively takes a portion of the remaining work area for
each tiled window, alternating between two split directions. Every tiled window
remains visible, and the last window fills the final remainder.

`Super+I` and `Super+Shift+I` rotate the complete pattern through left, top,
right, and bottom without changing tiled order or focus. The orientations begin
with these repeating direction pairs:

```text
left: left → top       top: top → right
right: right → bottom  bottom: bottom → left
```

Grow and shrink adjust the focused window's nearest recursive divider. Pointer
edge and corner resizing can move the corresponding divider on each axis.

The installed `Super+W` binding cycles through `tile`, `monocle`, `centered`,
`grid`, `columns`, `deck`, and `dwindle`. Add Shift to cycle backward.

Bind a specific layout with:

```lua
sweets.bind("MOD+Ctrl+W", "layout", "monocle")
sweets.bind("MOD+W", "layout", "centered")
sweets.bind("MOD+G", "layout", "grid")
sweets.bind("MOD+C", "layout", "columns")
sweets.bind("MOD+Ctrl+D", "layout", "deck")
sweets.bind("MOD+Ctrl+Shift+D", "layout", "dwindle")
```

## Common bindings

```lua
sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")
sweets.bind("MOD+I", "cycle_master_position")
sweets.bind("MOD+Shift+I", "cycle_master_position_reverse")
```

## Dialogs and attention

Dialogs with a parent open as floating windows on the parent's workspace.
Opening a dialog does not automatically take keyboard focus.

An unfocused window can request attention. Its border uses the configured urgent
color until the window receives focus.

See [XWayland](XWayland.md) for X11-specific behavior.
