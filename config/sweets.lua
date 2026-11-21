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
--
sweets.xwayland({
    enabled = false,
    primary_output = false,
})

-- === General === --
--
sweets.general({
    -- quit_timeout = 30, -- Seconds to wait for a polite quit.
    icon_theme = "hicolor",
    insert_hint = false,
    mod_key = "SUPER",
    workspace_mode = "shared",
    background_artwork = false,
    workspace_count = 10,
    focus_cross_monitor = true,
    focus_direction_only_overlap = false,
    exit_cover_on_open = { maximized = false, fullscreen = false },
    move_cross_monitor = true,
    drag_center_cursor = true,
    drag_toggle_floating = false,
    spawn_origin_placement = true,
    spawn_origin_timeout = 30,
})

-- === Layout === --
--
sweets.layout({
    master = 50,
    default = "tile",
    -- maximize = "edges", -- Fill the work area without gaps or decorations.
    master_count = 1,
    center_when_single_stack = false,
    master_position = "left", -- "auto" puts the master at the top in portrait.
    new_window = "after_focused",
    reorder_ratio = 0.3,
    floating_placement = "center",
    floating_step = 50,
    gaps_step = 5,
    cycle = { "tile", "monocle", "centered", "grid", "columns", "deck", "dwindle", "scrolling" },
})

-- === Appearance ===
--
sweets.gaps({
    inner = 8,
    outer = 8,
    smart = false,
})

-- Borders
--
sweets.border({
    width = 4,
    smart = false,
    focused = { "#C27AFF", "#7AA2F7", "#7DCFFF", angle = 45 },
    unfocused = colors.gray,
    urgent = colors.red,
    unresponsive = colors.yellow,
})

-- Window decoration
--
sweets.window({
    corner_radius = 0,
    opacity = { dragged = 0.7 },
})

sweets.cursor({
    size = 24,
    hide_on_key_press = false,
    inactive_timeout = 0,
})

sweets.notify({
    position = "top",
})

sweets.special({
    dim = colors.dim,
})

sweets.overview({
    style = "scrolling",
    columns = 0,
    gap = 32,
    max_scale = 0.5,
    empty = "one",
    backdrop = colors.dim,
    hint_keys = "asdfghjklqwertyuiopzxcvbnm",
    tile = "wallpaper",
    numbers = false,
    shadow = true,
    corner_radius = 0,
    selected = colors.magenta,
    selected_width = 0,
})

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

-- sweets.hot_corner("top-left", "toggle_overview", nil, { delay = 300 })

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
    direction = "right", -- "auto" grows the strip down in portrait.
})

-- sweets.bind("MOD+Alt+Home", "move_column_first")
-- sweets.bind("MOD+Ctrl+2", "focus_column", 2)
-- sweets.bind("MOD+Alt+C", "center_visible_columns")
-- sweets.bind_scroll("MOD+Alt+ScrollDown", "strip_step", "next")
-- sweets.bind_scroll("MOD+Alt+ScrollUp", "strip_step", "prev")
-- sweets.bind("MOD+Alt+F9", "strip_step", "next")
-- sweets.bind("MOD+Alt+F10", "strip_step", "prev")

-- === Window groups and tabs ===
sweets.tabs({
    -- position = "bottom", -- Put the tab bar below the window.
    height = 34,
    new_window = "group",
    new_tab_position = "next",
    gap = 8,
    middle_click_close = false,
    scroll_to_switch = true,
    spacing = 6,
    corner_radius = 0,
    hide_when_single = false,
    font = "Sans 10",
    align = "left",
    icons = false,
    border = { width = 4, color = "#C27AFF" },
    text = { focused = "#ffffff", active = "#ffffff", inactive = "#ffffff", urgent = "#ffffff" },
    colors = {
        focused = "#C27AFF",
        active = "#585b70",
        inactive = "#28282800",
        urgent = "#f9e2af",
    },
})

-- === Bindings ===

-- Open new windows floating on the current numbered workspace
-- sweets.bind("MOD+Alt+F", "toggle_open_as_floating")

-- Temporarily turn all monitors or one connector off and back on.
-- sweets.bind("MOD+F12", "monitor_power", "toggle", { monitor = "all" })
-- sweets.bind("MOD+Shift+F12", "monitor_power", "toggle", { monitor = "DP-2" })

-- Tint regions red when the display redraws them.
-- sweets.bind("MOD+Alt+D", "toggle_debug_damage")

-- Maximize / minimize window
sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")

-- Focus window
sweets.bind("MOD+H", "focus_left")
sweets.bind("MOD+L", "focus_right")
sweets.bind("MOD+Left", "focus_left")
sweets.bind("MOD+Right", "focus_right")
sweets.bind("MOD+Up", "focus_up")
sweets.bind("MOD+Down", "focus_down")

-- Move window
sweets.bind("MOD+Shift+Left", "move_left")
sweets.bind("MOD+Shift+Right", "move_right")
sweets.bind("MOD+Shift+Up", "move_up")
sweets.bind("MOD+Shift+Down", "move_down")

-- Workspace
-- sweets.workspace(2, { layout = "tile", master = 65, master_count = 2, master_position = "top" })
-- sweets.workspace(5, { layout = "scrolling", direction = "down" })
-- sweets.workspace(7, { layout = "scrolling", direction = "auto" })
-- A workspace's scrolling fields override the monitor and global defaults.
-- sweets.monitor("DP-1", { scrolling = { column_width = 0.333, column_widths = { 0.25, 0.333, 0.5 } } })
-- sweets.workspace(8, { layout = "scrolling", scrolling = { column_width = 0.75, focus = "center" } })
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

-- Override general.workspace_move_follow for one binding.
-- sweets.bind("MOD+Ctrl+3", "workspace_move", 3, { follow = true })
-- sweets.bind("MOD+Ctrl+Shift+3", "workspace_move", 3, { follow = false })

-- Special Workspace
sweets.bind("MOD+S", "special_toggle")
sweets.bind("MOD+Shift+S", "special_move")

-- Resize the focused tiled window.
sweets.bind("MOD+Shift+equal", "resize_grow_vertical")
sweets.bind("MOD+Shift+minus", "resize_shrink_vertical")
sweets.bind("MOD+KP_Add", "resize_grow")
sweets.bind("MOD+KP_Subtract", "resize_shrink")
sweets.bind("MOD+Shift+KP_Add", "resize_grow_vertical")
sweets.bind("MOD+Shift+KP_Subtract", "resize_shrink_vertical")

-- Rotate the active layout.
sweets.bind("MOD+R", "cycle_master_position")
sweets.bind("MOD+Shift+R", "cycle_master_position_reverse")

-- Cycle through the configured layouts.
sweets.bind("MOD+O", "toggle_overview")

sweets.bind("MOD+C", "cycle_layout")
sweets.bind("MOD+Shift+C", "cycle_layout_reverse")
sweets.bind("Alt+R", "reset_layout")
sweets.bind("Alt+Shift+R", "reset_all_layouts")
sweets.bind("MOD+Return", "launch_terminal")

-- Shortcut control
sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit")

-- Tabs and groups
sweets.bind("MOD+G T", "group_toggle")
sweets.bind("MOD+G L", "group_leave")
sweets.bind("Alt+Tab", "tab", "next")
sweets.bind("Alt+Shift+Tab", "tab", "prev")

-- Rofi
sweets.bind("MOD+d", "spawn", { "rofi", "-show", "drun" })

-- Slow touchpad scrolling in Firefox.
-- sweets.window_rule({ app_id = "firefox", touchpad_scroll_factor = 0.6 })

-- Omit sensitive windows or notifications from captures.
-- sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", block_out_from = "screen_capture", block_out_style = "hide" })
-- sweets.layer_rule({ namespace = "mako", block_out_from = "screen_capture", block_out_style = "hide" })
