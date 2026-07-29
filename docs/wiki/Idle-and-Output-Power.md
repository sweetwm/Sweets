# Idle and output power

Sweets supports external idle tools through `ext-idle-notify-v1`,
`idle-inhibit-v1`, and wlr output-power management.

Sweets does not choose when to lock or suspend. Your idle tool and locker own
that policy.

## Veila

Run Veila using direct argument lists:

```lua
sweets.exec_once({ "veilad" })
sweets.exec_once({ "veila", "idle" })
sweets.bind("MOD+Shift+L", "spawn", { "veila", "lock" })
```

## Idle inhibitors

A visible application can inhibit ordinary idle. The inhibitor stops applying
when its window is hidden on another workspace, fully covered by fullscreen or
the lock screen, closed, or destroyed.

## Power-off versus disabled

Temporary power-off preserves the monitor's logical position, workspace,
windows, focus history, panels, and connector identity. It only stops native
scanout.

`sweets.monitor("DP-1", { enabled = false })` is different. It removes the
monitor from the active desktop. An output-power client cannot turn a
configured-disabled monitor back on.
