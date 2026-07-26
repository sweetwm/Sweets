-- Sweets uses these defaults when this file is absent. Copy this example to
-- ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua and edit the values.

sweets.general({
    background = "#06080A",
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
