-- Example Sweets configuration.
-- Copy to ~/.config/sweets/sweets.lua and edit to taste.
-- Reload at runtime with MOD+Shift+R.

-- General settings. mod_key expands the "MOD" token used in bindings below.
sweets.general({
    mod_key = "SUPER", -- SUPER | ALT | CTRL | SHIFT
})

-- Master-stack layout. gaps is in pixels; master is the master column width %.
sweets.layout({
    gaps = 8,
    master = 50,
    -- Where new windows open: "master" (becomes master, dwm-style) or
    -- "stack" (master stays put, window joins the stack, XMonad-style).
    new_window = "master",
})

-- Window border visuals. width 0 disables borders; colors are #RRGGBB[AA].
sweets.border({
    width = 2,
    focused = "#C27AFF",
    unfocused = "#333338",
})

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
