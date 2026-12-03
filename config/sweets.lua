-- Sweets default configuration
--
-- !!! Do not edit the installed copy! Updates may overwrite it !!!
--
-- Put your changes in:
--   ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
--
-- Sweets loads this file first, then generated managed settings, then your user file.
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
    quit_timeout = 30,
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
    maximize = "edges",
    master_count = 1,
    center_when_single_stack = false,
    master_position = "left",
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
-- Add span = "monitor" to share a gradient across the monitor.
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
    focus_under_pointer_on_close = false,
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
    direction = "auto",
})

-- === Window groups and tabs ===
sweets.tabs({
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
    titles = true,
    icons = false,
    border = { width = 4, color = "#C27AFF" },
    text = { focused = "#ffffff", active = "#ffffff", inactive = "#ffffff", urgent = "#ffffff" },
    colors = {
        focused = "#C27AFF",
        active = "#585b70",
        inactive = "#28282800",
        urgent = "#f9e2af",
    },
    locked = { focused = "#F7768E", active = "#7D0D2D" },
})

-- === Bindings ===

local windows = { category = "Windows" }
local focus = { category = "Focus" }
local move_resize = { category = "Move and resize" }
local outputs = { category = "Outputs" }
local workspaces = { category = "Workspaces" }
local layout = { category = "Layout" }
local apps = { category = "Apps" }
local system = { category = "System" }
local tabs = { category = "Tabs and groups" }

-- Maximize / minimize window
sweets.bind("MOD+Shift+F", "toggle_maximize", windows)
sweets.bind("MOD+M", "minimize", windows)
sweets.bind("MOD+Shift+M", "restore_minimized", windows)

-- Focus window
sweets.bind("MOD+H", "focus_left", focus)
sweets.bind("MOD+L", "focus_right", focus)
sweets.bind("MOD+Left", "focus_left", focus)
sweets.bind("MOD+Right", "focus_right", focus)
sweets.bind("MOD+Up", "focus_up", focus)
sweets.bind("MOD+Down", "focus_down", focus)
sweets.bind("MOD+Ctrl+U", "focus_urgent", "or_last", focus)

-- Move window
sweets.bind("MOD+Shift+Left", "move_left", move_resize)
sweets.bind("MOD+Shift+Right", "move_right", move_resize)
sweets.bind("MOD+Shift+Up", "move_up", move_resize)
sweets.bind("MOD+Shift+Down", "move_down", move_resize)

-- Outputs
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
    sweets.bind("MOD+Ctrl+" .. key, "focus_output_" .. direction, outputs)
    sweets.bind("MOD+Ctrl+Shift+" .. key, "move_output_" .. direction, outputs)
end

-- Workspaces
for number = 1, 9 do
    sweets.bind("MOD+" .. number, "workspace", number, workspaces)
    sweets.bind("MOD+Shift+" .. number, "workspace_move", number, workspaces)
end

sweets.bind("MOD+0", "workspace", 10, workspaces)
sweets.bind("MOD+Shift+0", "workspace_move", 10, workspaces)

-- Special Workspace
sweets.bind("MOD+S", "special_toggle", workspaces)
sweets.bind("MOD+Shift+S", "special_move", workspaces)

-- Resize the focused tiled window.
sweets.bind("MOD+Shift+equal", "resize_grow_vertical", move_resize)
sweets.bind("MOD+Shift+minus", "resize_shrink_vertical", move_resize)
sweets.bind("MOD+KP_Add", "resize_grow", move_resize)
sweets.bind("MOD+KP_Subtract", "resize_shrink", move_resize)
sweets.bind("MOD+Shift+KP_Add", "resize_grow_vertical", move_resize)
sweets.bind("MOD+Shift+KP_Subtract", "resize_shrink_vertical", move_resize)

-- Rotate the active layout.
sweets.bind("MOD+R", "cycle_master_position", layout)
sweets.bind("MOD+Shift+R", "cycle_master_position_reverse", layout)

-- Cycle through the configured layouts.
sweets.bind("MOD+O", "toggle_overview", layout)

sweets.bind("MOD+C", "cycle_layout", layout)
sweets.bind("MOD+Shift+C", "cycle_layout_reverse", layout)
sweets.bind("Alt+R", "reset_layout", layout)
sweets.bind("Alt+Shift+R", "reset_all_layouts", layout)
sweets.bind("MOD+Return", "launch_terminal", apps)

-- Shortcut control
sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit", system)

-- Tabs and groups
sweets.bind("MOD+G T", "group_toggle", tabs)
sweets.bind("MOD+G L", "group_leave", tabs)
sweets.bind("Alt+Tab", "tab", "next", tabs)
sweets.bind("Alt+Shift+Tab", "tab", "prev", tabs)

-- Rofi
sweets.bind("MOD+d", "spawn", { "rofi", "-show", "drun" }, apps)
