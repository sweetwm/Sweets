# Troubleshooting

## Sweets is missing from the login screen

Check the installed files:

```sh
test -x /usr/local/bin/sweets
test -x /usr/local/bin/sweets-session
desktop-file-validate /usr/share/wayland-sessions/sweets.desktop
```

Log out after installing the session entry.

## The launcher cannot find Sweets

Install `sweets` and `sweets-session` in `/usr/local/bin`.

For a test, set an absolute binary path:

```sh
SWEETS_BINARY=/absolute/path/to/sweets sweets-session
```

## `XDG_RUNTIME_DIR` is missing or unsafe

Your display manager or PAM session must create a private runtime directory.

Do not replace it with a shared or world-writable directory.

Sweets disables IPC without stopping the compositor when it cannot prove that
the runtime directory and socket are private. Check the session log for
`IPC disabled`, then repair the login session rather than pointing
`XDG_RUNTIME_DIR` at `/tmp`.

## `sweets msg` cannot connect

Run `sweets msg` from a terminal started by the same Sweets instance. Sweets
exports the exact socket as `SWEETS_SOCKET`.

If that variable was lost, `sweets msg` falls back to:

```text
$XDG_RUNTIME_DIR/sweets-$WAYLAND_DISPLAY.sock
```

Check discovery without changing compositor state:

```sh
sweets msg version
sweets msg status
```

Do not copy a socket path from another nested or native Sweets instance.

## X11 applications do not start

Inspect the supervised runtime first:

```sh
sweets msg xwayland
```

`disabled` means startup configuration turned XWayland off. `backoff` includes
the bounded retry delay and consecutive failure count. `unavailable` means the
runtime was missing or reached the six-failure limit; native Wayland clients
remain usable. A configuration change marked `restart required` takes effect
at the next Sweets login.

Confirm that `Xwayland -version` reports at least 24.1.0. Version 24.1.13 is the
accepted runtime. Do not export a display copied from another compositor.
Applications started by Sweets receive the private display automatically.

After a crash, wait for `state: ready`. Sweets normally reclaims the same
display. If `stale display: yes` appears, restart a launcher or terminal that
was already running before using it to open another X11 application. See the
[XWayland guide](XWayland.md) for toolkit overrides and trust limitations.

## The config does not work

Validate it:

```sh
sweets --check-config
```

Check another file:

```sh
sweets --check-config /path/to/sweets.lua
```

Common causes:

- A section is declared twice.
- A field name is unknown.
- A value has the wrong type.
- The same keybinding is declared twice.
- A monitor rule overlaps another active monitor.
- A command uses a shell string instead of a Lua table.

An invalid startup config uses built-in defaults. An invalid reload keeps the
last valid config.

If an opening rule does not appear to match, inspect the actual identity:

```sh
sweets msg views
sweets msg rule VIEW_ID
sweets msg config
```

The rule query shows whether the window is native XDG or XWayland, the exact
case-sensitive app ID/class and initial title, its resolved policy, and the
rule generation used. Existing windows are intentionally not re-ruled after
a reload; close and relaunch the application before judging an edit.

## Check the logs

Each normal login creates a private session log under:

```text
${XDG_STATE_HOME:-$HOME/.local/state}/sweets/sessions/
```

The stable `sweets.log` symlink points to the current session. Show recent
entries with:

```sh
tail -200 "${XDG_STATE_HOME:-$HOME/.local/state}/sweets/sweets.log"
```

The launcher retains the newest ten matching session logs. It does not remove
unrelated files in the archive directory.

Use another log path:

```sh
SWEETS_SESSION_LOG=/tmp/sweets-session.log sweets-session
```

If a display manager attaches Sweets to a virtual terminal, compositor output
stays on that terminal. Start the launcher with `--debug-log`, set
`SWEETS_SESSION_DEBUG_LOG=1`, or select an installed **Sweets (Debug Log)**
session entry to force diagnostics into the session log. This changes the log
destination only; it does not enable verbose render profiling.

Broken-pipe messages can appear after Sweets exits while applications are still
connected.

## An old systemd target is used

Check the active file:

```sh
systemctl --user cat sweets-session.target
```

A target under `~/.config/systemd/user` overrides the installed target. Remove
or update the old file, then reload systemd:

```sh
systemctl --user daemon-reload
```

## Browser or OBS screen sharing fails

First confirm that direct capture works:

```sh
grim -o DP-4 /tmp/sweets-capture.png
```

Replace `DP-4` with an active output name. Then check that the Sweets portal
preference is installed and both services are reachable:

```sh
test -f /usr/local/share/xdg-desktop-portal/sweets-portals.conf
busctl --user status org.freedesktop.portal.Desktop
busctl --user status org.freedesktop.impl.portal.desktop.wlr
```

Check current-session portal logs:

```sh
journalctl --user -b \
  -u xdg-desktop-portal.service \
  -u xdg-desktop-portal-wlr.service
```

If direct Grim capture works but the portal used an old Wayland environment,
restart the portal frontend and wlr backend from a Sweets terminal:

```sh
systemctl --user restart \
  xdg-desktop-portal.service \
  xdg-desktop-portal-wlr.service
```

Then retry the application. Sweets supports monitor sources, not per-window or
virtual-output sources.

## Test from a TTY

Run:

```sh
sweets-session
```

Press `Super+Shift+Q` to return to the TTY.

Keep another recovery path available during early testing.
