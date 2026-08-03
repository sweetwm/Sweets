# IPC and `sweets msg`

Sweets provides an owner-only local control socket for diagnostics and existing
compositor actions. It does not provide remote control, shell execution, or
force-kill commands.

## Install

Build the workspace and install the `sweets` binary:

```sh
cargo build --release --locked --workspace --all-features
sudo install -Dm755 target/release/sweets /usr/local/bin/sweets
```

## Inspect the session

Available queries are:

```sh
sweets msg version
sweets msg outputs
sweets msg workspaces
sweets msg views
sweets msg rule VIEW_ID
sweets msg inputs
sweets msg frames
sweets msg config
sweets msg status
sweets msg xwayland
```

`views` includes bounded window titles and application IDs. IPC protocol v2
also reports each view as `xdg` or `x11`; X11 entries include separately
bounded class and instance metadata. Native entries use `null` for those X11
fields. All client metadata is untrusted. Do not publish it without review.

`rule VIEW_ID` explains one mapped view selected from `views`. It reports the
bounded initial rule identity, the accepted rule generation used for
resolution, and every resolved opening-policy field. Geometry retains typed
fraction or logical-pixel units. An unknown or no-longer-mapped ID returns
`not_found`; the query never enables metadata events.

`config` reports the active rule count and whether the last accepted reload
changed the window-rule set or the visible desktop. Those flags are separate:
a rules-only reload can be accepted for future windows without moving anything
currently visible.

`frames` reports the fixed-refresh clock for each output: active state,
interval, last submission and presentation, next predicted target, presentation
and callback sequences, and cumulative callback, FIFO, and commit-timing
counters. Timestamps are monotonic nanoseconds for diagnostics within the
current boot. The query takes one bounded snapshot and does not enable logging
or a recurring timer.

`status` includes Linux DRM timeline explicit-synchronization support and
effective state, the bounded pending acquire-wait count and limit, completed
wait counters, and degraded registration failures. It never exposes timeline
handles or file descriptors. Nested sessions report the capability as
unsupported and ineffective.

`xwayland` reports configured and startup-effective enablement, bounded server
lifecycle, private `DISPLAY`, generation, consecutive failures and failure
limit, pending retry delay, stable-reset interval, restart-required and
stale-display flags, and separate managed, pending, plus unmanaged window
counts. `disabled` reflects startup configuration, `backoff` means an automatic
restart is pending, and `unavailable` means the server could not start or
reached its consecutive-failure limit. The query never exposes X11 content.

Put `--json` before the command to print one compact response envelope:

```sh
sweets msg --json outputs
```

The current wire version is `3`. Version mismatch fails explicitly with
`unsupported_version`; the installed `sweets` executable provides both the
compositor and client paths, so their protocol versions always match.

## Subscribe to changes

Subscriptions avoid polling complete snapshots:

```sh
sweets msg subscribe focus workspace output config lock shutdown
sweets msg --json subscribe all
```

The filters are `focus`, `view`, `workspace`, `output`, `input`, `config`,
`lock`, and `shutdown`. Filters must be explicit and unique; `all` expands to
the complete set. The first line acknowledges the filters and current global
sequence. Later lines are lightweight typed notifications with increasing
sequence numbers. Run the corresponding query when complete state is needed.

Focus events identify the newly focused view. View events list mapped view IDs,
workspace events list active workspace IDs, and output/input events list their
current stable IDs. Config events report generation, pending, and failure
state. Lock events report the secure-lock state. Shutdown is sent before a
clean compositor teardown.

Window title changes and pointer motion do not generate events. One event of
each changed category is emitted per event-loop turn.

## Actions

Directional actions accept `left`, `right`, `up`, or `down`:

```sh
sweets msg focus left
sweets msg focus-output right
sweets msg move down
sweets msg move-to-output right
```

Workspace and presentation actions are:

```sh
sweets msg workspace 2
sweets msg move-to-workspace 4
sweets msg toggle-floating
sweets msg toggle-fullscreen
sweets msg toggle-maximize
sweets msg minimize
sweets msg restore-minimized
sweets msg close
```

Administration actions are:

```sh
sweets msg reload
sweets msg output-power DP-1 off
sweets msg output-power DP-1 on
sweets msg quit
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
configured commands, and the activation environment. `sweets msg` uses that
variable first. Its fallback derives the path from `XDG_RUNTIME_DIR` and
`WAYLAND_DISPLAY`.

Each compositor instance has a different Wayland display and IPC socket.
Shutdown removes only the socket inode created by that instance.

Subscriber output is nonblocking and capped at 64 KiB per client. A subscriber
that does not read is disconnected instead of delaying the compositor.
Writable polling is enabled only while queued bytes remain, so an idle
subscription does not cause continuous wakeups.

## Exit status

- `0`: the query or action completed.
- `2`: command-line usage was invalid.
- `3`: socket discovery or connection failed.
- `4`: transport, protocol, formatting, or server error.

IPC failure does not affect keybindings, the terminal recovery path, native VT
switching, or normal logout.
