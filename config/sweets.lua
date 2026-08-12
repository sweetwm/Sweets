-- Sweets default configuration
--
-- Do not customize the installed copy of this file. It is managed by Sweets
-- and may be overwritten by the next install or update.
--
-- Put personal changes in:
--   ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
--
-- Sweets loads this default first, then applies the user file on top. Your user
-- file can contain only the settings you want to override. To use this entire
-- file as a starting point after a default local install, run:
--
--   mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/sweets"
--   cp /usr/local/share/sweets/sweets.lua \
--      "${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua"
--
-- If Sweets was installed with a different prefix, adjust the source path.
-- Saving the user file reloads it automatically. MOD+Shift+R and
-- `sweets msg reload` remain available for a manual retry. The configuration
-- guide documents the built-in values and emergency bindings.
--
-- Large user configurations may be split into files below the same config
-- root. Includes run inline, resolve relative to the including file, and are
-- watched for automatic reload:
--
--   sweets.include("rules.lua")
--   sweets.include("parts/monitors.lua")
--
-- Reads of undeclared variables are errors. Use true/false for booleans, quote
-- strings, and declare local or shared variables before using them.

-- Color palette, colors are #RRGGBB[AA]
local colors = {
    magenta = "#C27AFF",
    gray = "#333338",
    red = "#F7768E",
    background = "#12121c",
    dim = "#000000A6",
}

-- Startup commands run once after Sweets is ready. Use direct argv only!
-- sweets.exec_once({ "mako" })
-- sweets.exec_once({ "waybar" })
-- sweets.exec_once({ "veilad" })

-- Start Sweets' private rootless XWayland compatibility server. This requires
-- Xwayland 24.1.0 or newer; 24.1.13 is the accepted release. A missing or
-- failed server never prevents native Wayland applications from running.
sweets.xwayland({
    enabled = true,
})

sweets.general({
    background = colors.background,
    -- MOD in every binding below resolves to this modifier.
    mod_key = "SUPER", -- SUPER | ALT | CTRL | SHIFT
    -- "shared" uses one global numbered set. "per_monitor" gives every
    -- monitor its own dwm-style numbered set. Missing config defaults to shared.
    workspace_mode = "shared",
    -- Number of usable workspaces, from 1 through 10. Workspace actions above
    -- this count are ignored; shorten the binding loop below to match.
    workspace_count = 10,
    -- Follow a window to its new workspace after a workspace_move action.
    -- false keeps focus on the current workspace.
    workspace_move_follow = false,
    -- Let directional focus continue onto an adjacent monitor when the current
    -- monitor has no window in that direction.
    focus_cross_monitor = true,
    -- Let directional movement carry a window onto an adjacent monitor when it
    -- reaches the edge of the current monitor.
    move_cross_monitor = true,
    -- Center a tiled window under the cursor when MOD+left-drag starts.
    -- Floating windows and client-requested moves preserve their grab point.
    drag_center_cursor = true,
})

sweets.layout({
    master = 50,
    -- New workspaces start in "tile", "monocle", "centered", "grid",
    -- "columns", "deck", or "dwindle".
    default = "tile",
    -- Side occupied by the master area. Tile, columns, deck, and dwindle use
    -- all four values; centered uses left/right as the vertical axis and
    -- top/bottom as the horizontal axis. Grid and monocle ignore it.
    master_position = "left", -- left | right | top | bottom
    -- "master" makes a new tiled window the master; "stack" keeps the
    -- existing master and appends the new window to the stack.
    new_window = "master",
    -- Fraction of a neighboring tile the dragged window's leading edge crosses
    -- before a MOD+left-drag drop reorders past it. Lower reorders sooner.
    reorder_ratio = 0.3, -- 0.1 through 0.9
    -- Ordered layouts visited by the forward and reverse cycle actions. Omit
    -- this field to use the complete registry order shown here. Entries must
    -- be unique.
    cycle = { "tile", "monocle", "centered", "grid", "columns", "deck", "dwindle" },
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
    width = 4,
    smart = false,
    focused = colors.magenta,
    unfocused = colors.gray,
    urgent = colors.red,
})

-- A layout style partially overrides global appearance for tiled windows while
-- that layout is active. Floating windows continue to use sweets.border and
-- sweets.window.
-- Omitted layouts and fields inherit the corresponding global configuration.
-- sweets.layout_style("monocle", {
--     border = { width = 0 },
--     gaps = { inner = 0, outer = 0, smart = false },
--     window = { corner_radius = 0 },
-- })

-- Managed windows use compositor-owned antialiased corners. The radius is in
-- logical pixels. Fullscreen windows and tiled windows whose outer margin is
-- removed by smart gaps remain square.
sweets.window({
    corner_radius = 12,
})

-- A rejected configuration is shown in a compositor-owned bar on every
-- monitor. These fields are optional; omit this section for the default red
-- style. Colors are #RRGGBB[AA], and font is a Pango font description.
-- sweets.notify({
--     background = "#420F0F",
--     text = "#FFFFFF",
--     accent = "#ED4545",
--     font = "Monospace 10",
-- })

-- The private special workspace appears as a modal overlay on its host monitor.
-- Other monitors remain interactive, and its windows keep their own layout and
-- floating state while hidden.
sweets.special({
    dim = colors.dim,
})

-- Named cursor-shape requests and compositor move/resize grabs use this
-- XCursor size. Omit theme to follow XCURSOR_THEME or the system default.
sweets.cursor({
    size = 24,
    -- theme = "Adwaita",
})

-- Keep the pointer aligned with explicit focus and workspace changes, plus newly
-- focused managed windows. Remembered positions scale with the window when it
-- moves or resizes. Every master follow switch defaults to false.
sweets.pointer({
    follow_focus = true,
    follow_focus_restore = true, -- restore the last pointer spot (false = center)
    follow_workspace = true, -- follow explicit workspace switches
    follow_new_window = true, -- follow newly focused managed windows
    follow_new_window_dialogs = false, -- keep pointer position for dialogs
    hide_when_following = false, -- keep the cursor visible after following
})

sweets.keyboard({
-- Empty XKB names inherit the XKB/environment defaults
--  rules = "",
--  model = "",
--  layout = "",
--  variant = "",
--  options = "",
    repeat_delay = 200,
    repeat_rate = 25,
    numlock = true,
})

-- Physical libinput pointer settings are optional. Sweets restores each
-- supported property to that device's libinput default, applies this global
-- block, then applies every matching selector block in declaration order.
--
-- sweets.input({
--     natural_scroll = false,
--     left_handed = false,
--     middle_emulation = false,
--     accel_speed = 0.0,
--     accel_profile = "adaptive",
-- })
-- sweets.input("touchpad", {
--     tap = true,
--     tap_drag = true,
--     tap_drag_lock = false,
--     natural_scroll = true,
--     disable_while_typing = true,
-- })
-- sweets.input("name:ELAN", {
--     accel_speed = -0.25,
-- })

-- Native lid and convertible-mode switches do nothing unless explicitly
-- bound. Commands are direct argv, run once per real transition, and remain
-- available while the session is locked so open/power or suspend policy works.
-- Prefer one locker/policy command that sequences secure lock and power state.
--
-- sweets.bind_switch("lid:closed", "spawn", { "veila", "lock" })
-- sweets.bind_switch("lid:open", "spawn", { "notify-send", "Lid opened" })
-- sweets.bind_switch("tablet_mode:on", "spawn", { "wvkbd-mobintl" })
-- sweets.bind_switch("tablet_mode:off", "spawn", { "pkill", "wvkbd-mobintl" })

-- Monitor names are connector names from the Sweets log. Positions are logical
-- coordinates; modes are physical pixels. Scale uses exact 1/120 increments.
-- Refresh is matched to the closest advertised rate within 0.5 Hz. Every field
-- is optional, but a rule must set at least one. Unlisted monitors use backend
-- defaults and automatic placement.
--
-- sweets.monitor("DP-1", {
--     position = { -2560, 0 },
--     mode = { 2560, 1440 },
--     refresh_hz = 144,
--     scale = 1.5,
--     transform = "normal",
--     enabled = true,
--     adaptive_sync = "on_demand", -- fixed desktop! VRR for opted-in fullscreen rules
-- })

-- A pinned workspace returns to this connector after reconnect. If the
-- connector is absent, the workspace remains usable on a surviving monitor.
--
-- sweets.workspace(1, { monitor = "eDP-1" })
-- sweets.workspace(4, { monitor = "DP-1" })

-- Window rules match exact initial metadata in declaration order. Opening
-- properties resolve once before the first configure/map and affect only future
-- windows after a reload. Live appearance properties re-resolve existing
-- managed windows after every valid reload without moving, resizing, or
-- refocusing them. One rule may contain either property group or both. Use
-- `sweets msg windows` and `sweets msg window-rule WINDOW_ID` to inspect retained identity
-- and opening policy.
--
-- sweets.window_rule({
--     backend = "xdg",
--     app_id = "org.mozilla.firefox",
--     workspace = 2,
-- })
-- sweets.window_rule({
--     title = "Picture-in-Picture",
--     floating = true,
--     focus = false,
--     size = { 960, 540 },
--     position = "top-right",
--     stacking = "above",
--     corner_radius = { -- override individual corners for this future window
--         top_left = 18,
--         top_right = 18,
--         bottom_right = 8,
--         bottom_left = 8,
--     },
-- })
-- sweets.window_rule({
--     backend = "xwayland",
--     app_id = "steam", -- X11 class, not instance
--     monitor = "DP-1",
--     adaptive_sync = true,
-- })
-- sweets.window_rule({ app_id = "mpv", fullscreen = true })

-- Live appearance properties use that same retained initial identity. Opacity
-- affects the complete window content tree, not its compositor border or
-- independent popups. Client alpha still participates:
-- Foot background alpha 0.70 with opacity 0.75 produces effective alpha 0.525.
-- Blur is independent from transparency and must be enabled globally as well
-- as for a matching window. "optimized" is the low-cost default and samples
-- only the output background; "scene" also includes ordinary lower windows.
-- A nested `popups` table applies its own absolute opacity and blur policy to
-- every XDG popup owned by the matched window, including nested menus. Popup
-- blur still requires the global master. `blur = true` supplies whole-popup
-- blur only without a non-empty client region; `false` vetoes client blur.
-- Popup opacity affects client content, not the backdrop effect beneath it.
-- `corner_radius` clips only that backdrop effect to the visual popup shape;
-- use one integer or a four-corner table like `window.corner_radius`.
-- Popup policy does not affect input-method or client-emulated popups.
--
-- sweets.blur({
--     enabled = true,
--     mode = "optimized",
--     strength = 8, -- 1 through 15
--     noise = 0.02, -- 0.0 through 0.25
-- })
--
-- sweets.window_rule({
--     backend = "xdg",
--     app_id = "foot",
--     workspace = 2, -- opening property; applies after relaunch
--     opacity = 0.88,
--     blur = true,
--     blur_mode = "optimized",
-- })
-- sweets.window_rule({
--     backend = "xwayland",
--     app_id = "XTerm", -- X11 class, not instance
--     opacity = 0.92,
-- })
-- sweets.window_rule({
--     app_id = "org.gnome.Nautilus",
--     popups = {
--         opacity = 0.9,
--         blur = true,
--         blur_mode = "optimized",
--         corner_radius = 18,
--     },
-- })

-- Layer rules match the client-chosen layer-shell namespace and/or its current
-- committed layer. Both matchers are exact and case-sensitive. Appearance is
-- live: a valid reload restyles mapped layer roots, and a client layer change
-- re-resolves the same ordered rules. Opacity applies to the root and ordinary
-- subsurfaces; independent XDG popups keep their own appearance.
--
-- Blur still requires sweets.blur({ enabled = true }). `blur = true` supplies
-- compositor blur when the root tree has no non-empty client-requested region;
-- `blur = false` vetoes client blur in that root tree. Use a nested `popups`
-- table to style XDG popup opacity, blur force/veto, mode, and backdrop corner
-- radius separately.
-- Exact non-empty client popup regions remain authoritative.
--
-- sweets.layer_rule({
--     namespace = "rofi",
--     layer = "overlay", -- "background", "bottom", "top", or "overlay"
--     opacity = 0.92,
--     blur = true,
--     blur_mode = "optimized",
--     blur_ignore_alpha = 0.35, -- do not blur through transparent launcher pixels
-- })
-- sweets.layer_rule({
--     namespace = "waybar",
--     popups = { opacity = 0.85, blur = true, blur_mode = "scene", corner_radius = 12 },
-- })

-- Maximize the focused window, minimize it, or restore the most recently
-- minimized window on its original workspace.
sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")

-- Spatial focus. MOD+J/K already provide emergency next/previous cycling.
sweets.bind("MOD+H", "focus_left")
sweets.bind("MOD+L", "focus_right")
sweets.bind("MOD+Left", "focus_left")
sweets.bind("MOD+Right", "focus_right")
sweets.bind("MOD+Up", "focus_up")
sweets.bind("MOD+Down", "focus_down")

-- Shifted H/J/K/L already provide emergency movement.
sweets.bind("MOD+Shift+Left", "move_left")
sweets.bind("MOD+Shift+Right", "move_right")
sweets.bind("MOD+Shift+Up", "move_up")
sweets.bind("MOD+Shift+Down", "move_down")

-- Select adjacent outputs, or add Shift to move the focused window there.
for _, binding in ipairs({
    { "H", "left" },
    { "L", "right" },
    { "K", "up" },
    { "J", "down" },
    { "Left", "left" },
    { "Right", "right" },
    { "Up", "up" },
    { "Down", "down" },
}) do
    local key, direction = binding[1], binding[2]
    sweets.bind("MOD+Ctrl+" .. key, "focus_output_" .. direction)
    sweets.bind("MOD+Ctrl+Shift+" .. key, "move_output_" .. direction)
end

-- Switch workspaces, or add Shift to move the focused window. Whether the move
-- follows the window is controlled by general.workspace_move_follow.
for number = 1, 9 do
    sweets.bind("MOD+" .. number, "workspace", number)
    sweets.bind("MOD+Shift+" .. number, "workspace_move", number)
end
sweets.bind("MOD+0", "workspace", 10)
sweets.bind("MOD+Shift+0", "workspace_move", 10)

-- Show or hide the private special workspace, or move the focused window into
-- it without revealing it.
sweets.bind("MOD+S", "special_toggle")
sweets.bind("MOD+Shift+S", "special_move")

-- Resize the focused tiled window along the physical horizontal or vertical
-- axis
sweets.bind("MOD+Shift+equal", "resize_grow_vertical")
sweets.bind("MOD+Shift+minus", "resize_shrink_vertical")
sweets.bind("MOD+KP_Add", "resize_grow")
sweets.bind("MOD+KP_Subtract", "resize_shrink")
sweets.bind("MOD+Shift+KP_Add", "resize_grow_vertical")
sweets.bind("MOD+Shift+KP_Subtract", "resize_shrink_vertical")

-- Rotate the active layout around the workspace
sweets.bind("MOD+I", "cycle_master_position") -- clockwise
sweets.bind("MOD+Shift+I", "cycle_master_position_reverse") -- counterclockwise

-- Cycle through tile, monocle, centered, grid, columns, deck, and dwindle
sweets.bind("MOD+W", "cycle_layout") -- cycle forward
sweets.bind("MOD+Shift+W", "cycle_layout_reverse") -- cycle backward

-- Restore the active layout's configured proportions and orientation without
-- changing window order
sweets.bind("MOD+U", "reset_layout") -- reset current layout
sweets.bind("MOD+Shift+U", "reset_all_layouts") -- reset all layouts

-- Toggle the shortcuts inhibit state
sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit")

-- Select a layout directly instead of cycling
-- sweets.bind("MOD+Ctrl+M", "layout", "monocle")

-- Environment applies to future binding spawns and startup commands
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")

-- Media keys. These bind the laptop/keyboard XF86 multimedia keys to external
-- helper commands via "spawn", so the matching tool must be installed:
--   volume/mute -> wpctl (PipeWire/WirePlumber); on PulseAudio use pactl instead
--   brightness  -> brightnessctl
--   playback    -> playerctl
-- Volume: step 5%, capped at 100% so apps cannot be boosted past unity.
sweets.bind("XF86AudioRaiseVolume", "spawn",
    { "wpctl", "set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+" }) -- increase volume
sweets.bind("XF86AudioLowerVolume", "spawn",
    { "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "5%-" }) -- decrease volume
sweets.bind("XF86AudioMute", "spawn",
    { "wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle" }) -- toggle mute
sweets.bind("XF86AudioMicMute", "spawn",
    { "wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle" })           -- toggle mic mute

-- PulseAudio equivalents if you do not run PipeWire:
--   pactl set-sink-volume @DEFAULT_SINK@ +5%
--   pactl set-sink-volume @DEFAULT_SINK@ -5%
--   pactl set-sink-mute @DEFAULT_SINK@ toggle
--   pactl set-source-mute @DEFAULT_SOURCE@ toggle

-- Backlight brightness: step 5%.
sweets.bind("XF86MonBrightnessUp", "spawn", { "brightnessctl", "set", "5%+" }) -- increase brightness
sweets.bind("XF86MonBrightnessDown", "spawn", { "brightnessctl", "set", "5%-" }) -- decrease brightness

-- Media playback control.
sweets.bind("XF86AudioPlay", "spawn", { "playerctl", "play-pause" }) -- play/pause
sweets.bind("XF86AudioPause", "spawn", { "playerctl", "play-pause" }) -- play/pause
sweets.bind("XF86AudioNext", "spawn", { "playerctl", "next" }) -- next track
sweets.bind("XF86AudioPrev", "spawn", { "playerctl", "previous" }) -- previous track
sweets.bind("XF86AudioStop", "spawn", { "playerctl", "stop" }) -- stop

-- Examples:
-- Key sequences wait one second after each accepted step. Release MOD+B before
-- pressing the unmodified final key in these browser chords.
-- sweets.bind("MOD+B f", "spawn", { "firefox" })
-- sweets.bind("MOD+B c", "spawn", { "chromium" })
-- sweets.bind("MOD+E", "spawn", { "foot", "nvim" })
-- sweets.bind("MOD+D", "spawn", { "fuzzel" })
--
-- Emergency bindings may be replaced with sweets.bind or removed with
-- sweets.unbind when they are not also declared elsewhere in this file.
-- sweets.unbind("MOD+Space")
