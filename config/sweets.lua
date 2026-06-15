-- Example Sweets configuration.
-- Copy to ~/.config/sweets/sweets.lua and edit to taste.
-- Reload at runtime with MOD+Shift+R.

-- Color palette, colors are #RRGGBB[AA]
local colors = {
    magenta = "#C27AFF",
    gray = "#333338",
}

-- General settings. mod_key expands the "MOD" token used in bindings below.
sweets.general({
    mod_key = "SUPER", -- SUPER | ALT | CTRL | SHIFT
})

-- Master-stack layout. master is the master column width percentage.
sweets.layout({
    master = 50,
    -- Where new windows open: "master" (becomes master, dwm-style) or
    -- "stack" (master stays put, window joins the stack, XMonad-style)
    new_window = "master",
})

-- Tiled-window spacing in pixels. Smart gaps remove the outer margin when
-- exactly one tiled window is visible (dwm-style)
sweets.gaps({
    inner = 8,
    outer = 8,
    smart = true,
})

-- Window border visuals. width 0 disables borders; colors are #RRGGBB[AA].
sweets.border({
    width = 2,
    focused = colors.magenta,
    unfocused = colors.gray,
})

-- Optional monitor rules. Names come from the compositor log or `sweetsctl outputs`.
-- Omit this section to use backend-preferred modes and automatic placement.
-- sweets.monitor("DP-4", {
--     position = { 0, 0 },
--     scale = 1.5,
--     mode = { 3840, 2160 },
--     refresh_hz = 60,
-- })

-- Optional workspace ownership. Switching to a pinned workspace selects the
-- owning monitor when it is connected; moving a window there moves it to that
-- monitor's workspace.
-- sweets.workspace(1, { monitor = "DP-4" })
-- sweets.workspace(2, { monitor = "DP-2" })
-- sweets.workspace(3, { monitor = "DP-1" })

-- Keybindings. Spec is "MOD+Shift+Key"; the action is a name, with an optional
-- third argument (a command for "spawn", a workspace number for "workspace").
sweets.bind("MOD+Return", "spawn", "foot")
sweets.bind("MOD+q", "close")
sweets.bind("MOD+Shift+q", "quit")
sweets.bind("MOD+Shift+r", "reload")
sweets.bind("MOD+j", "focus_next")
sweets.bind("MOD+k", "focus_prev")
sweets.bind("MOD+h", "focus_left")
sweets.bind("MOD+l", "focus_right")
-- Arrow keys focus directionally in all four directions.
sweets.bind("MOD+Left", "focus_left")
sweets.bind("MOD+Right", "focus_right")
sweets.bind("MOD+Up", "focus_up")
sweets.bind("MOD+Down", "focus_down")

sweets.bind("MOD+space", "toggle_floating")

-- Workspaces 1..9: switch with MOD+N, move the focused window with MOD+Shift+N.
for i = 1, 9 do
    sweets.bind("MOD+" .. i, "workspace", i)
    sweets.bind("MOD+Shift+" .. i, "workspace_move", i)
end
-- Workspace 10 is bound to MOD+0
sweets.bind("MOD+0", "workspace", 10)
sweets.bind("MOD+Shift+0", "workspace_move", 10)
