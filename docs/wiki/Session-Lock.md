# Session lock

Sweets supports lock clients such as SweetLock, Veila, and Gtklock.

Install one locker and add a binding to `sweets.lua`:

```lua
sweets.bind("MOD+Shift+L", "spawn", { "sweetlock" })
```

Run `sweets --check-config`, reload with `Super+Shift+R`, then use the binding.

Sweets covers every output before confirming the lock. Windows, panels,
notifications, popups, the normal cursor, screenshots, and screen sharing stay
hidden until a valid unlock.

This protection also covers X11 applications. They cannot receive input, share
clipboard data, or appear in captures while the session is locked.

If the locker crashes, every output stays black. Start a replacement locker
from SSH or another VT using the same `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY`.
The replacement can unlock the existing session without restarting Sweets.

See [Idle and output power](Idle-and-Output-Power.md) for Veila screen-off and
wake behavior. Waking a monitor returns to the secure lock screen.
