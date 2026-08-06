# IPC and `sweets msg`

Use `sweets msg` to inspect and control the active Sweets session. The command
connects only to a compositor owned by the same user.

## Inspect the session

| Command | Shows |
| --- | --- |
| `sweets msg version` | Sweets and IPC versions |
| `sweets msg outputs` | Connected outputs and their settings |
| `sweets msg workspaces` | Workspace assignments and active workspaces |
| `sweets msg special-workspace` | Private special-workspace visibility, host output, and window IDs |
| `sweets msg views` | Managed windows and their IDs |
| `sweets msg rule VIEW_ID` | The opening rule result for one window |
| `sweets msg inputs` | Input devices and effective settings |
| `sweets msg frames` | Output frame timing and counters |
| `sweets msg config` | Active configuration and reload state |
| `sweets msg status` | Session and graphics status |
| `sweets msg xwayland` | XWayland state and display information |

Window titles, application IDs, and X11 metadata come from applications. Review
that text before publishing command output.

In `workspace_mode = "per_monitor"`, `workspaces` contains one entry for each
number on each monitor. Equal numeric IDs are independent; use the `output`
field to identify the instance. Shared mode continues to report one entry per
number.

The special workspace is deliberately separate from numbered workspaces. A
view reports its workspace as either a numbered location or `special`; query
`special-workspace` for its visibility and host monitor.

Use `--json` for a compact machine-readable response:

```sh
sweets msg --json outputs
```

## Subscribe to changes

Subscribe to selected event types:

```sh
sweets msg subscribe focus workspace output config lock shutdown
sweets msg --json subscribe all
```

Available filters are:

- `focus`
- `view`
- `workspace`
- `output`
- `input`
- `config`
- `lock`
- `shutdown`

The first line confirms the subscription. Later lines report matching changes.
Run the corresponding query when you need the complete current state.

Window title changes and pointer motion do not generate events.

## Window and workspace actions

Directions are `left`, `right`, `up`, and `down`.

```sh
sweets msg focus left
sweets msg focus-output right
sweets msg move down
sweets msg move-to-output right
sweets msg workspace 2
sweets msg move-to-workspace 4
sweets msg special-toggle
sweets msg special-move
sweets msg toggle-floating
sweets msg toggle-fullscreen
sweets msg toggle-maximize
sweets msg minimize
sweets msg restore-minimized
sweets msg close
```

## Administration actions

```sh
sweets msg reload
sweets msg output-power DP-1 off
sweets msg output-power DP-1 on
sweets msg quit
```

Window, workspace, reload, and output-power actions are unavailable while the
session is locked. `quit` remains available for recovery.

Successful actions report whether they changed anything.

## Socket discovery

Sweets exports the active socket path as `SWEETS_SOCKET`. Programs started by
Sweets inherit it automatically.

Without that variable, `sweets msg` looks for:

```text
$XDG_RUNTIME_DIR/sweets-$WAYLAND_DISPLAY.sock
```

Run `sweets msg` from a terminal opened by the Sweets session you want to
control. Each nested or native Sweets instance has a different socket.

The runtime directory and socket must be private to the current user. Sweets
disables IPC if it cannot verify their ownership and permissions.

## Exit status

- `0`: the command completed.
- `2`: command-line usage was invalid.
- `3`: socket discovery or connection failed.
- `4`: the request or response failed.

IPC failure does not disable keybindings or normal logout.
