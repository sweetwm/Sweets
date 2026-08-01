# Startup applications

Sweets can start applications and desktop services after login.

## Start a command once

```lua
sweets.exec_once({ "mako" })
sweets.exec_once({ "waybar" })
sweets.exec_once({ "foot", "--title", "startup" })
```

Commands run after the Wayland session, outputs, and input are ready.

Each command uses a direct argument table. Shell syntax is not supported.

A missing program is logged. It does not stop Sweets.

Startup commands run once per Sweets session. Reloading the config does not run
them again. Changes take effect on the next Sweets login.

## Set environment values

```lua
sweets.env("MOZ_ENABLE_WAYLAND", "1")
```

These values apply to:

- Startup commands
- Programs opened by keybindings

After a reload, new programs use the new values. Running programs do not
change.

When XWayland is enabled and ready, Sweets supplies its private `DISPLAY` to
startup commands, keybindings, and the activation environment. During crash
backoff the same value is retained so long-lived launchers can recover. If a
replacement must use another display, future launches receive the new value
and `sweets msg xwayland` reports that existing processes may retain a stale one.
Never set or hard-code `DISPLAY` yourself.

Environment names can contain letters, digits, and underscores. The first
character must be a letter or underscore.

Sweets reserves its session variables. You cannot set:

- `WAYLAND_DISPLAY`
- `WAYLAND_SOCKET`
- `DISPLAY`
- `SWEETS_BACKEND`
- `SWEETS_SESSION`
- `XDG_CURRENT_DESKTOP`
- `XDG_SESSION_DESKTOP`
- `DESKTOP_SESSION`
- `XDG_SESSION_TYPE`

Configure cursor theme and size with `sweets.cursor`. Sweets passes those
values to startup applications and programs opened by keybindings. Existing
`XCURSOR_THEME` and `XCURSOR_SIZE` environment entries remain accepted, but
`sweets.cursor` takes precedence and also configures Sweets' own cursor.

## Desktop components

Sweets does not require a specific panel, wallpaper tool, launcher, notification
daemon, or clipboard manager.

Common choices include:

- Waybar
- Sweetbg
- Dunst or Mako
- Rofi or Fuzzel
- Cliphist with `wl-clipboard`

Install only the components you want.

Keep a working terminal shortcut and the `MOD+Shift+Q` exit shortcut.
