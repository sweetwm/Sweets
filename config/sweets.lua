-- Sweets default configuration
--
-- !!! Do not edit the installed copy! Updates may overwrite it !!!
--
-- Put your changes in:
--   ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
--
-- Sweets loads this file first, then your user file.
-- To create your file with commented examples, run:
--
--   sweets --init-config
--

-- sweets.include("machine.lua", { optional = true })

-- === Color Palette === --

-- Colors use #RRGGBB[AA].
local colors = {
    magenta = "#C27AFF",
    gray = "#333338",
    red = "#F7768E",
    yellow = "#E0AF68",
    background = "#12121c",
    dim = "#000000A6",
}

-- === XWayland === --

sweets.xwayland({
    enabled = false,
    primary_output = false, -- Connector or { make, model, serial }; false uses the selected output.
})

-- === General === --

sweets.general({
    icon_theme = "hicolor", -- Theme fallback for switcher and tab icons; false disables it.
    background = colors.background,
    -- Centered below wallpaper; false hides it. source can also be a local .svg path.
    -- background_artwork = { source = "builtin:sweets", width = 220, opacity = 25 },
    -- background = { mode = "gradient", top_left = "#A85BFF", top_right = "#39B8FF",
    --     bottom_left = "#6FE2FF", bottom_right = "#6F4CFF" },
    -- background = { mode = "radial", center = "#373057", edge = "#1F1B2E",
    --     center_x = 50, center_y = 50, radius = 100 },
    -- background = { mode = "layered", base = "#12121c", blobs = {
    --     { color = "#7C4DFF", opacity = 35, x = 82, y = 78, radius = 120 },
    -- } },
    mod_key = "SUPER",
    workspace_mode = "shared",
    workspace_count = 10,
    focus_cross_monitor = true,
    focus_direction_only_overlap = false,
    move_cross_monitor = true,
    drag_center_cursor = true,
    drag_toggle_floating = false,
    spawn_origin_placement = true,
    spawn_origin_timeout = 30,
})

-- === Layout === --

sweets.layout({
    master = 50,
    default = "tile",
    master_count = 1,
    center_when_single_stack = false,
    master_position = "left",
    new_window = "after_focused",
    reorder_ratio = 0.3,           -- 0.1 through 0.9
    floating_placement = "center", -- center | cascade
    floating_step = 50,
    gaps_step = 5,
    cycle = { "tile", "monocle", "centered", "grid", "columns", "deck", "dwindle", "scrolling" },
})

-- === Appearance ===

sweets.gaps({
    inner = 8,
    outer = 8,
    smart = false,
})

-- Borders
sweets.border({
    width = 4,
    smart = false,
    focused = colors.magenta,
    unfocused = colors.gray,
    urgent = colors.red,
    unresponsive = colors.yellow,
})

sweets.window({
    corner_radius = 0,
    -- opacity = { focused = 0.95, unfocused = 0.85, fullscreen = 1.0 },
})

sweets.notify({
    position = "top", -- "top" or "bottom"
})

sweets.special({
    dim = colors.dim,
    blur = false,
    hide_on_workspace_change = false,
})

sweets.overview({
    style = "grid", -- "grid" or "scrolling"
    columns = 0,
    gap = 32,
    max_scale = 0.5,
    empty = "show",           -- "show", "hide" or "one"
    backdrop = colors.dim,
    tile = colors.background, -- Or "wallpaper" for the output background.
    numbers = false,
    hint_keys = "asdfghjklqwertyuiopzxcvbnm",
    shadow = false, -- Uses sweets.shadow styling independently of window shadows.
    corner_radius = 8,
    selected = colors.magenta,
    selected_width = 4, -- Also sets the faint hover ring; 0 hides both rings.
})

-- sweets.gesture({ fingers = 3, direction = "vertical", action = "overview" })
-- Open Overview during a file drag, then hold over a workspace to enter it.
-- sweets.hot_corner("top-left", "toggle_overview")

-- Animations are off by default. Windows can open and close with your own
-- GLSL: copy share/sweets/shaders/reveal.glsl or dissolve.glsl into a
-- shaders folder next to your sweets.lua.
-- sweets.animations({
--     overview = { enabled = true, duration = 220, curve = "default" },
--     enabled = true,
--     window_open = { type = "shader", shader = "shaders/reveal.glsl" },
--     window_close = { type = "shader", shader = "shaders/reveal.glsl" },
-- })

-- === Input ===
-- Run `sweets msg identify-input` to find the device name for a selector.

-- Custom curves require libinput 1.23; accel_speed does not affect them.
-- sweets.input("mouse", {
--     accel_profile = "custom",
--     accel_curve = { step = 1.0, points = { 0, 1, 2.5, 4.5, 7 } },
--     scroll_curve = { step = 0.1, points = { 0, 0.015, 0.04, 0.075, 0.12 } },
-- })

sweets.cursor({
    size = 24,
    hide_on_key_press = false,
    inactive_timeout = 0,
})

-- sweets.bind("MOD+Ctrl+F6", "hide_cursor")
-- sweets.bind("MOD+Ctrl+F7", "show_cursor")

sweets.pointer({
    focus_follows_mouse = true,
    swallow_focus_click = false,
    follow_focus = true,
    follow_focus_restore = true,
    follow_workspace = true,
    follow_new_window = true,
    follow_new_window_dialogs = false,
    hide_when_following = false,
})

sweets.keyboard({
    repeat_delay = 200,
    repeat_rate = 25,
    numlock = true,
})

-- Scrolling layout
--
sweets.scrolling({
    column_width = 0.5,
    column_widths = { 0.333, 0.5, 0.667, 1.0 },
    member_sizes = { 0.3333, 0.5, 0.6667, 1.0 },
    resize_step = 0.1,
    focus = "fit",
    follow_min_visible = 0.0,
    wrap_focus = false,
    drag_edge_scroll = false,
    single_column = "fill",
    narrow_strip = "center",
    direction = "right",
})

-- === Rules and effects ===

-- Reopen a floating app where it was last closed, on each monitor.
-- sweets.window_rule({ app_id = "org.gnome.Nautilus", floating = true, remember_geometry = true })
-- sweets.window_rule({ app_id = "XTerm", instance = "scratch", floating = true })
-- Slow touchpad pinch zoom in a native Wayland app; reopen it after changing.
-- sweets.window_rule({ app_id = "firefox", pinch_factor = 0.75 })
-- sweets.window_rule({ title = "Picture-in-Picture", floating = true, focus_on_hover = false })

sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")

-- Focus and movement

-- Show the selected window beside the recent-windows list.
-- sweets.recent_windows({ previews = true })
-- Close the highlighted entry while holding Alt in the switcher.
-- sweets.bind("Alt+Delete", "close_recent_selection")

-- MOD+J/K are emergency next/previous bindings.
sweets.bind("MOD+H", "focus_left")
sweets.bind("MOD+L", "focus_right")
sweets.bind("MOD+Left", "focus_left")
sweets.bind("MOD+Right", "focus_right")
sweets.bind("MOD+Up", "focus_up")
sweets.bind("MOD+Down", "focus_down")

-- Shifted H/J/K/L are emergency movement bindings.
sweets.bind("MOD+Shift+Left", "move_left")
sweets.bind("MOD+Shift+Right", "move_right")
sweets.bind("MOD+Shift+Up", "move_up")
sweets.bind("MOD+Shift+Down", "move_down")

-- Outputs and workspaces

-- Try monitors in order, returning to the preferred one when it reconnects.
-- sweets.workspace(1, { monitor = { { make = "DEL", serial = "HOME1" }, "DP-1", "eDP-1" } })

-- Select adjacent outputs. Add Shift to move the focused window.
for _, binding in ipairs({
    { "H",     "left" },
    { "L",     "right" },
    { "K",     "up" },
    { "J",     "down" },
    { "Left",  "left" },
    { "Right", "right" },
    { "Up",    "up" },
    { "Down",  "down" },
}) do
    local key, direction = binding[1], binding[2]
    sweets.bind("MOD+Ctrl+" .. key, "focus_output_" .. direction)
    sweets.bind("MOD+Ctrl+Shift+" .. key, "move_output_" .. direction)
end

for number = 1, 9 do
    sweets.bind("MOD+" .. number, "workspace", number)
    sweets.bind("MOD+Shift+" .. number, "workspace_move", number)
end
sweets.bind("MOD+0", "workspace", 10)
sweets.bind("MOD+Shift+0", "workspace_move", 10)

-- Move a whole scrolling column, including minimized windows and hidden tabs.
-- sweets.bind("MOD+Alt+Shift+2", "workspace_move_column", 2)

sweets.bind("MOD+S", "special_toggle")

-- Focus a matching app, or launch it when none is open.
-- sweets.bind("MOD+Alt+B", "focus_window", { app_id = "firefox" }, {
--     spawn = { "firefox" }, cooldown = 1000,
-- })
sweets.bind("MOD+Shift+S", "special_move")

-- Show one utility and its dialogs from a shared scratchpad.
-- sweets.bind("MOD+Ctrl+F9", "special_next", "tools")
-- sweets.bind("MOD+Ctrl+F10", "special_prev", "tools")
-- sweets.bind("MOD+Ctrl+F11", "special_all", "tools")

-- Layout

-- Resize the focused tiled window.
sweets.bind("MOD+Shift+equal", "resize_grow_vertical")
sweets.bind("MOD+Shift+minus", "resize_shrink_vertical")
sweets.bind("MOD+KP_Add", "resize_grow")
sweets.bind("MOD+KP_Subtract", "resize_shrink")
sweets.bind("MOD+Shift+KP_Add", "resize_grow_vertical")
sweets.bind("MOD+Shift+KP_Subtract", "resize_shrink_vertical")

-- Rotate the active layout.
sweets.bind("MOD+I", "cycle_master_position")
sweets.bind("MOD+Shift+I", "cycle_master_position_reverse")

-- Cycle through the configured layouts.
sweets.bind("MOD+O", "toggle_overview")
-- sweets.bind("MOD+J", "toggle_overview_hints")

sweets.bind("MOD+W", "cycle_layout")
sweets.bind("MOD+Shift+W", "cycle_layout_reverse")

-- Restore configured layout sizes and orientation.
sweets.bind("MOD+U", "reset_layout")
sweets.bind("MOD+Shift+U", "reset_all_layouts")

-- Open an installed terminal automatically. Set your favorite in your user config:
-- sweets.bind("MOD+Return", "spawn", { "kitty" })
sweets.bind("MOD+Return", "launch_terminal")

-- Shortcut control

sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit")

-- Hide a shortcut from the bindings list without disabling it.
-- sweets.bind("MOD+Ctrl+F12", "layout", "tile", { show_in_overlay = false })

-- Leave a launcher mode after an unbound key.
-- sweets.mode("launch", function()
--     sweets.bind("T", { { "spawn", { "foot" } }, { "mode", "default" } })
--     sweets.bind("Escape", "mode", "default")
-- end, { unmatched = "exit" })
-- sweets.bind("MOD+Alt+R", "mode", "launch")

-- Open just this terminal as a floating window.
-- sweets.bind("MOD+Alt+Return", "spawn", {
--     command = { "foot" }, floating = true,
--     size = { 900, 600 }, position = "center",
-- })

-- Commands and media

-- Match the active layout's base symbol instead of the Latin fallback.
-- sweets.bind("MOD+Cyrillic_ef", "spawn", { "foot" }, { layout_dependent = true })

-- Tap for play/pause; hold for the next track.
-- sweets.bind("F10", "spawn", { "playerctl", "play-pause" }, {
--     hold = { after = 500, action = "spawn", argument = { "playerctl", "next" } },
-- })

sweets.bind("XF86AudioRaiseVolume", "spawn", { "wpctl", "set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+", },
    { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86AudioLowerVolume", "spawn", { "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "5%-", },
    { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86AudioMute", "spawn", { "wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle", },
    { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioMicMute", "spawn", { "wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle", },
    { all_modes = true, allow_when_locked = true })

-- Backlight brightness: step 5%.
sweets.bind("XF86MonBrightnessUp", "spawn", { "brightnessctl", "set", "5%+", },
    { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86MonBrightnessDown", "spawn", { "brightnessctl", "set", "5%-", },
    { all_modes = true, allow_when_locked = true, repeating = true })

-- Turn the touchpad off and on again. A reload restores the configured value.
sweets.bind("XF86TouchpadToggle", "toggle_input", "touchpad")

-- Media playback control.
sweets.bind("XF86AudioPlay", "spawn", { "playerctl", "play-pause", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioPause", "spawn", { "playerctl", "play-pause", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioNext", "spawn", { "playerctl", "next", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioPrev", "spawn", { "playerctl", "previous", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioStop", "spawn", { "playerctl", "stop", }, { all_modes = true, allow_when_locked = true })

-- === Window groups and tabs ===
-- sweets.tabs({
--     new_window = "tile", -- "group" joins the focused tiled group
--     middle_click_close = true,
--     scroll_to_switch = true,
--     height = 24,
--     gap = 4,
--     spacing = 0,
--     corner_radius = 4,
--     border = { width = 0, color = "#333338" },
--     hide_when_single = false,
--     font = "Sans 10",
--     align = "left",
--     icons = true,
--     text = { focused = "#ffffff", active = "#ffffff", inactive = "#ffffff", urgent = "#ffffff" },
--     colors = {
--         focused = "#89b4fa",
--         active = "#585b70",
--         inactive = "#282828",
--         urgent = "#f9e2af",
--     },
-- })
-- sweets.window_rule({ app_id = "mpv", group = false })
-- sweets.window_rule({ sandbox_engine = "org.flatpak", sandbox_app_id = "org.mozilla.firefox", workspace = 2 })
-- On scrolling layout this toggles the complete column.
-- sweets.bind("MOD+G", "group_toggle")
-- sweets.bind("MOD+Ctrl+G", "group_lock_toggle")
-- sweets.bind("MOD+Ctrl+Alt+T", "tab_bar_toggle")
-- sweets.bind("MOD+Ctrl+Shift+T", "tab_bar_reset")
-- sweets.bind("MOD+Comma", "consume_or_expel_left")
-- sweets.bind("MOD+Period", "consume_or_expel_right")
-- sweets.bind("MOD+Tab", "tab", "next")
-- sweets.bind("MOD+Shift+Tab", "tab", "prev")
-- sweets.bind("MOD+Alt+Left", "group_join_left")
-- sweets.bind("MOD+Alt+Right", "group_join_right")
-- sweets.bind("MOD+Alt+Up", "group_join_up")
-- sweets.bind("MOD+Alt+Down", "group_join_down")
-- sweets.bind("MOD+Alt+G", "group_leave")
-- sweets.bind("MOD+Alt+Tab", "tab_move", "next")

-- sweets.bind("MOD+Ctrl+Alt+P", "set_floating_geometry", { width = 0.7, height = 480, position = "top-right" })
-- sweets.bind("MOD+Ctrl+Alt+H", "move_floating_left", "edge")
-- sweets.bind("MOD+Ctrl+Alt+Shift+H", "grow_floating_left", "edge")

-- Reserve time before native vblank; smaller budgets can miss a refresh.
-- sweets.monitor("DP-1", { max_render_time = 6 })

-- === Process environment ===
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")
-- sweets.unset_env("QT_QPA_PLATFORMTHEME")

-- Run these only over exposed desktop space.
-- sweets.bind_mouse("BTN_RIGHT", "spawn", { "fuzzel" }, { context = "desktop" })
-- sweets.bind_scroll("ScrollDown", "workspace_relative_next", { context = "desktop", cooldown = 200 })
