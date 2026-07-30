# IPC and `sweetctl`

Sweets provides an owner-only local control socket for diagnostics and existing
compositor actions. It does not provide remote control, shell execution, or
force-kill commands.

## Install

Build the workspace and install both binaries:

```sh
cargo build --release --locked --workspace --all-features
sudo install -Dm755 target/release/sweets /usr/local/bin/sweets
sudo install -Dm755 target/release/sweetctl /usr/local/bin/sweetctl
```

## Inspect the session

Available queries are:

```sh
sweetctl version
sweetctl outputs
sweetctl workspaces
sweetctl views
sweetctl inputs
sweetctl config
sweetctl status
```

`views` includes bounded window titles and application IDs. Do not publish its
output without reviewing it.

Put `--json` before the command to print one compact response envelope:

```sh
sweetctl --json outputs
```

## Actions

Directional actions accept `left`, `right`, `up`, or `down`:

```sh
sweetctl focus left
sweetctl focus-output right
sweetctl move down
sweetctl move-to-output right
```

Workspace and presentation actions are:

```sh
sweetctl workspace 2
sweetctl move-to-workspace 4
sweetctl toggle-floating
sweetctl toggle-fullscreen
sweetctl toggle-maximize
sweetctl minimize
sweetctl restore-minimized
sweetctl close
```

Administration actions are:

```sh
sweetctl reload
sweetctl output-power DP-1 off
sweetctl output-power DP-1 on
sweetctl quit
```

Window, workspace, reload, and output-power actions are rejected while the
secure session lock is active. Clean quit remains available as a recovery path.
Each successful action reports whether it changed compositor state or was a
no-op.

## Socket discovery and safety

Sweets creates:

```text
$XDG_RUNTIME_DIR/sweets-$WAYLAND_DISPLAY.sock
```

The runtime directory must be absolute, owned by the current user, and
inaccessible to other users. The socket has mode `0600`, and Sweets verifies
the peer user ID. IPC is disabled without stopping the compositor if these
checks fail.

Sweets exports the exact path as `SWEETS_SOCKET` to startup applications,
configured commands, and the activation environment. `sweetctl` uses that
variable first. Its fallback derives the path from `XDG_RUNTIME_DIR` and
`WAYLAND_DISPLAY`.

Each compositor instance has a different Wayland display and IPC socket.
Shutdown removes only the socket inode created by that instance.

## Exit status

- `0`: the query or action completed.
- `2`: command-line usage was invalid.
- `3`: socket discovery or connection failed.
- `4`: transport, protocol, formatting, or server error.

IPC failure does not affect keybindings, the terminal recovery path, native VT
switching, or normal logout.
