-- Sweets uses these defaults when this file is absent. Copy this example to
-- ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua and edit the values.

sweets.general({
    background = "#06080A",
    -- MOD in every binding below resolves to this modifier.
    mod_key = "SUPER",
})

sweets.layout({
    master = 50,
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

-- These explicit recovery bindings replace the equivalent built-in defaults.
-- Commands are direct argv tables: Sweets never sends them through a shell.
sweets.bind("MOD+Return", "spawn", { "foot" })
sweets.bind("MOD+Shift+Q", "quit")
sweets.bind("MOD+Shift+R", "reload")

-- Environment applies to future binding spawns and startup commands.
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")
-- sweets.env("XCURSOR_SIZE", "24")

-- Startup commands run once after Sweets is ready. Use direct argv only.
-- sweets.exec_once({ "mako" })
-- sweets.exec_once({ "waybar" })

-- Examples:
-- sweets.bind("MOD+B", "spawn", { "firefox" })
-- sweets.bind("MOD+E", "spawn", { "foot", "nvim" })
-- sweets.bind("MOD+D", "spawn", { "fuzzel" })
-- sweets.unbind("MOD+Space")
