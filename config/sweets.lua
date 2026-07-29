-- Copy this maintained example to
-- ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua and edit the values.
-- The configuration guide records the built-in defaults for every field.

sweets.general({
    background = "#06080A",
    -- MOD in every binding below resolves to this modifier.
    mod_key = "SUPER",
})

sweets.layout({
    master = 50,
})

-- Gaps use logical pixels. Smart gaps remove the outer margin when exactly one
-- tiled window is visible; floating windows do not affect that count.
sweets.gaps({
    inner = 8,
    outer = 8,
    smart = true,
})

-- Borders wrap the client content in logical pixels. Smart borders hide only
-- for a sole tiled window; floating windows retain their border.
sweets.border({
    width = 2,
    smart = false,
    focused = "#C27AFF",
    unfocused = "#333338",
    urgent = "#F7768E",
})

-- Named cursor-shape requests and compositor move/resize grabs use this
-- XCursor size. Omit theme to follow XCURSOR_THEME or the system default.
sweets.cursor({
    size = 24,
    -- theme = "Adwaita",
})

sweets.keyboard({
    -- Empty XKB names inherit the XKB/environment defaults.
    rules = "",
    model = "",
    layout = "",
    variant = "",
    options = "",
    repeat_delay = 200,
    repeat_rate = 25,
})

-- Monitor names are connector names from the Sweets log. Positions are logical
-- coordinates; modes are physical pixels. Scale uses exact 1/120 increments.
-- Refresh is matched to the closest advertised rate within 0.5 Hz. Every field
-- is optional, but a rule must set at least one. Unlisted monitors use backend
-- defaults and automatic placement.
-- sweets.monitor("DP-1", {
--     position = { -2560, 0 },
--     mode = { 2560, 1440 },
--     refresh_hz = 144,
--     scale = 1.5,
--     transform = "normal",
--     enabled = true,
-- })
-- sweets.monitor("eDP-1", { enabled = false })

-- A pinned workspace returns to this connector after reconnect. If the
-- connector is absent, the workspace remains usable on a surviving monitor.
-- sweets.workspace(1, { monitor = "eDP-1" })
-- sweets.workspace(4, { monitor = "DP-1" })

-- These explicit recovery bindings replace the equivalent built-in defaults.
-- Commands are direct argv tables: Sweets never sends them through a shell.
sweets.bind("MOD+Return", "spawn", { "foot" })
sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit")
sweets.bind("MOD+Shift+Q", "quit")
sweets.bind("MOD+Shift+R", "reload")

-- Environment applies to future binding spawns and startup commands.
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")

-- Startup commands run once after Sweets is ready. Use direct argv only.
-- sweets.exec_once({ "mako" })
-- sweets.exec_once({ "waybar" })

-- Examples:
-- sweets.bind("MOD+B", "spawn", { "firefox" })
-- sweets.bind("MOD+E", "spawn", { "foot", "nvim" })
-- sweets.bind("MOD+D", "spawn", { "fuzzel" })
-- sweets.bind("MOD+F", "toggle_fullscreen")
-- sweets.unbind("MOD+Space")
