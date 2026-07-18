-- Default Sweets configuration.
-- Installed as system defaults; copy to ~/.config/sweets/sweets.lua and edit.
-- Reload at runtime with MOD+Shift+R.

-- Color palette, colors are #RRGGBB[AA]
local colors = {
    magenta = "#C27AFF",
    gray = "#333338",
    red = "#F7768E",
    background = "#12121c",
    dim = "#000000A6",
}

-- General settings. mod_key expands the "MOD" token used in bindings below.
sweets.general({
    mod_key = "SUPER",              -- SUPER | ALT | CTRL | SHIFT
    background = colors.background, -- empty-desktop fill color, #RRGGBB[AA]
    -- How workspaces map to monitors:
    --   "shared"      one global set; MOD+N jumps focus to the monitor showing
    --                 workspace N, returns a hidden workspace to its home
    --                 monitor, or opens an empty one on the current monitor
    --   "per_monitor" each monitor has its own workspaces (dwm-style)
    workspace_mode = "shared",
    -- Number of usable workspaces, 1..10 (default 10). Switching to or moving a
    -- window past this is ignored; also match the bind loop at the bottom
    workspace_count = 10,
    -- Follow a window to its new workspace after a workspace_move bind.
    -- false (default) keeps focus where it is; true switches to the target
    workspace_move_follow = false,
    -- Let directional focus (focus_left/right/up/down) cross into the next
    -- monitor when there is no window that way on the current one (default true)
    focus_cross_monitor = true,
    -- Let directional move (move_left/right/up/down) carry a window into the
    -- next monitor when it is at the edge of the current one (default true)
    move_cross_monitor = true,
    -- When a MOD+drag starts, recenter the window under the cursor so it
    -- follows balanced under the pointer
    drag_center_cursor = true,
})

-- Private special workspace overlay visuals. Alpha controls dim strength.
sweets.special({
    dim = colors.dim, -- dimmer color behind special windows, #RRGGBB[AA]
})

-- Tiling layout. master is the master column width percentage (tile layout).
sweets.layout({
    master = 50,
    -- Where new windows open: "master" (becomes master, dwm-style) or
    -- "stack" (master stays put, window joins the stack, XMonad-style)
    new_window = "master",
    -- How far (0.1-0.9) you must drag a tiled window across a neighbor before
    -- a MOD+left-drag drop reorders past it. Lower = reorder sooner
    reorder_ratio = 0.1,
    -- Layout new workspaces start in: "tile" (master/stack), "monocle"
    -- (one window fills the area; switch focus to cycle), "dwindle"
    -- (fibonacci spiral), "centered" (centered master, stacks on both
    -- sides), "grid" (even grid, every window the same size), "columns"
    -- (equal-width full-height columns in one row), or "deck" (master plus a
    -- stack collapsed into one slot; switch focus to cycle the stack).
    -- Per-workspace at runtime via the "layout"/"cycle_layout" actions below
    default = "tile",
    -- Which side the master area sits on: "left" (default), "right", "top",
    -- or "bottom". Per-workspace at runtime via the "master_position"/
    -- "cycle_master_position" actions below
    master_position = "left",
    -- Ordered set of layouts the "cycle_layout" action steps through. Omit to
    -- cycle every layout in registry order; list only the ones you use, in the
    -- order you want, to trim and reorder the cycle (no duplicates)
    cycle = { "tile", "dwindle", "centered", "grid", "columns", "monocle", "deck" },
})

-- Tiled-window spacing in pixels. Smart gaps remove the outer margin when
-- exactly one tiled window is visible (dwm-style)
sweets.gaps({
    inner = 8,    -- inner gap size in pixels
    outer = 8,    -- outer gap size in pixels
    smart = true, -- smart gaps remove the outer margin when exactly one window is visible
})

-- Window border visuals. width 0 disables borders; colors are #RRGGBB[AA].
-- Smart borders drop the border when exactly one tiled window is on the
-- workspace (like smart gaps), across every layout.
sweets.border({
    width = 2,                -- window border width in pixels
    radius = 0,               -- outer corner radius in logical pixels
    smart = false,            -- hide the border when a single window is open
    focused = colors.magenta, -- color of the focused window border
    unfocused = colors.gray,  -- color of the unfocused window border
    urgent = colors.red,      -- color of an unfocused window demanding attention
})

-- Animations. The top-level enabled is the master switch: false makes every
-- animation instant without touching the settings below. Each animation is its
-- own block. workspace_switch is the slide played when you change workspace:
--   enabled   turn just this animation on/off
--   duration  slide length in ms (0 = instant)
--   direction slide axis: "auto" (prefers horizontal) | "horizontal" | "vertical"
--   curve     cubic-bezier control points "x1,y1,x2,y2" (like CSS cubic-bezier).
--             x1/x2 stay in 0..1; y may pass 1 to overshoot and settle back.
-- The sliding workspace is clipped to its own monitor, so it never shows on a
-- neighbor screen regardless of direction or monitor arrangement.
sweets.animations({
    enabled = true, -- master switch (false = every animation instant)
    workspace_switch = {
        enabled = true,
        duration = 220,
        direction = "auto",
        curve = "0.33,1.0,0.68,1.0",
    },
    -- window_open animates a whole window (content and border) on first map.
    -- A tiled open is clipped behind the window_move edge while keeping its own
    -- duration and curve. type is "fade" or "zoom"; initial_scale is zoom-only.
    -- enabled/duration (ms, 0 = instant)/curve as above.
    window_open = {
        enabled = true,
        type = "fade",
        initial_scale = 0.8,
        duration = 200,
        curve = "0.33,1.0,0.68,1.0",
    },
    -- window_move slides and resizes tiled windows to their new slot when the
    -- layout changes (open, close, layout switch, master resize) instead of
    -- snapping; content stays natural-size behind an animated clip.
    -- enabled/duration (ms, 0 = instant)/curve as above.
    window_move = {
        enabled = true,
        duration = 250,
        curve = "0.33,1.0,0.68,1.0",
    },
    -- window_close fades the closing window (content and border) out in place
    -- while the survivors reclaim its slot. Refused closes never fade.
    -- enabled/duration (ms, 0 = instant)/curve as above.
    window_close = {
        enabled = true,
        duration = 200,
        curve = "0.33,1.0,0.68,1.0",
    },
})

-- Tab strip styling for tabbed groups. height is the strip height in pixels;
-- font is a Pango description; colors are #RRGGBB[AA]. Omit this section to keep
-- the defaults.
-- sweets.tabbar({
--     height = 24,                  -- tab strip height in pixels
--     gap = 4,                      -- horizontal spacing between tabs
--     font = "Sans 10",             -- Pango font for tab titles
--     active_bg = colors.magenta,   -- focused tab background
--     active_fg = "#FFFFFF",        -- focused tab title color
--     inactive_bg = "#212127",      -- unfocused tab background
--     inactive_fg = "#B7B7C2",      -- unfocused tab title color
-- })

-- Config-error bar styling. The bar shows on every monitor when sweets.lua
-- fails to load or reload. Omit this section to keep the default red look.
-- font is a Pango description ("Family [Style] Size"); colors are #RRGGBB[AA].
-- sweets.notify({
--     background = "#420F0F", -- bar background
--     text = "#FFFFFF",       -- title and message text
--     accent = "#ED4545",     -- left accent stripe
--     font = "Monospace 10",  -- message font; the title is the same, bolded
-- })

-- Keyboard behavior. numlock locks the numpad on at startup so the keypad
-- types digits without pressing Num Lock each session; set false to leave it off.
-- repeat_rate is held-key repeats per second (higher = faster); repeat_delay is
-- the ms held before repeating starts (lower = sooner)
sweets.keyboard({
    numlock = true,     -- lock the numpad on by default
    repeat_rate = 25,   -- key repeats per second (0 disables repeat)
    repeat_delay = 600, -- ms held before repeat begins
    -- XKB names. Omit any field to use the system XKB default for it.
    -- layout = "us,lv", -- comma-separated layouts for layout switching
    -- variant = ",apostrophe",
    -- options = "grp:alt_shift_toggle,caps:escape",
    -- model = "pc105",
    -- rules = "evdev",
})

-- Cursor appearance. size is the xcursor size in logical pixels; theme is an
-- installed xcursor theme name (omit to use the backend default theme).
-- This sets the compositor cursor and exports XCURSOR_SIZE/XCURSOR_THEME for
-- xcursor-based clients (XWayland, SDL, many native Wayland apps).
-- GTK and most Electron/Chromium and Firefox apps read the cursor from
-- GSettings instead, so to make them match run once (relaunch the apps after):
--   gsettings set org.gnome.desktop.interface cursor-theme 'breeze_cursors'
--   gsettings set org.gnome.desktop.interface cursor-size 24
sweets.cursor({
    size = 24, -- cursor size in logical pixels
    -- theme = "Adwaita", -- installed xcursor theme name
})

-- Pointer follow behavior. The follow defaults match Sweets' keyboard-driven
-- workflow; hide_when_following keeps the cursor invisible after an automatic
-- warp until the next real pointer movement/button/scroll.
sweets.pointer({
    follow_focus = true,         -- follow the focused window
    follow_focus_restore = true, -- restore the last pointer spot (false = center)
    follow_workspace = true,     -- follow the workspace the cursor is on
    follow_new_window = true,    -- follow new windows as they are opened
    hide_when_following = false, -- keep the cursor visible after following
})

-- Optional libinput pointer-device behavior. Sweets resets configurable fields
-- to libinput defaults, then applies the global block and matching selector
-- blocks in order on startup and hot reload.
-- sweets.input({
--     tap = true,
--     tap_drag = true,
--     tap_drag_lock = false,
--     natural_scroll = true,
--     left_handed = false,
--     middle_emulation = false,
--     disable_while_typing = true,
--     accel_speed = 0.0,          -- -1.0 to 1.0
--     accel_profile = "adaptive", -- adaptive | flat
-- })
-- Selectors: "pointer" matches all pointers; "touchpad" matches tapping-capable
-- pointers; "mouse" matches non-touchpad pointers; "name:TEXT" matches a
-- case-insensitive device-name substring. Run `sweetctl inputs` to list names.
-- sweets.input("touchpad", {
--     tap = true,
--     natural_scroll = true,
--     disable_while_typing = true,
-- })
-- sweets.input("mouse", {
--     natural_scroll = false,
--     accel_profile = "flat",
-- })
-- sweets.input("name:ELAN", {
--     accel_speed = -0.25,
-- })

-- Optional switch bindings. These run a shell command when libinput reports a
-- hardware switch transition. Nothing happens unless you opt in. Selectors:
--   lid:closed | lid:open | tablet_mode:on/off | keypad_slide:on/off
-- sweets.bindswitch("lid:closed", "veila")
-- sweets.bindswitch("lid:closed", "sweetctl output all power off")
-- sweets.bindswitch("lid:open", "sweetctl output all power on")

-- Start programs once per Sweets session, after its Wayland and IPC sockets
-- are ready. These do not run again when you reload sweets.lua. Choose either
-- an XDG desktop autostart entry or exec_once for each program, not both.
-- sweets.exec_once("waybar")
-- sweets.exec_once("veilad")
-- sweets.exec_once("awww-daemon")

-- Optional monitor rules. Names come from the compositor log or `sweetctl outputs`.
-- Omit this section to use backend-preferred modes and automatic placement.
-- sweets.monitor("DP-4", {
--     position = { 0, 0 },
--     scale = 1.5,
--     mode = { 3840, 2160 },
--     refresh_hz = 60,
--     transform = "normal", -- normal | 90 | 180 | 270 | flipped | flipped-90 | flipped-180 | flipped-270
--     enabled = true,       -- set false to start this output powered off
-- })

-- Optional workspace ownership. Switching to a pinned workspace selects the
-- owning monitor when it is connected; moving a window there moves it to that
-- monitor's workspace.
-- sweets.workspace(1, { monitor = "DP-4" })
-- sweets.workspace(2, { monitor = "DP-2" })
-- sweets.workspace(3, { monitor = "DP-1" })

-- Window rules match exact app_id/title values. They apply in order; later
-- matching fields override earlier ones. backend is xdg or xwayland. A rule
-- targeting a hidden workspace or other monitor follows the window there.
-- focus = false suppresses auto-focus; focus alone cannot force it. size is
-- { width, height } for floating windows: each value is pixels when > 1 or a
-- fraction of the output when <= 1. position places a floating window: an
-- anchor name (center, top-left, top, top-right, left, right, bottom-left,
-- bottom, bottom-right) or { x, y } top-left coords (px > 1, fraction <= 1).
-- maximized = true opens maximized; fullscreen = true opens fullscreen (not
-- both in one rule).
-- sweets.rule({ app_id = "org.wezfurlong.wezterm", workspace = 2 })
-- sweets.rule({ title = "Picture-in-Picture", floating = true, focus = false })
-- sweets.rule({ backend = "xwayland", app_id = "steam", monitor = "DP-1" })
-- sweets.rule({ app_id = "org.gnome.Nautilus", floating = true, size = { 900, 700 } })
-- sweets.rule({ app_id = "mpv", floating = true, size = { 0.5, 0.5 }, position = "top-right" })
-- sweets.rule({ app_id = "scratch", floating = true, position = { 0.1, 0.1 } })
-- sweets.rule({ app_id = "org.gimp.GIMP", maximized = true })
-- sweets.rule({ app_id = "mpv", fullscreen = true })

-- Optional application environment. Future commands launched by Sweets inherit
-- these values; duplicate names keep the last value.
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")
-- sweets.env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
-- sweets.env("GTK_IM_MODULE", "fcitx")

-- Keybindings. A spec can be a key or a whitespace-separated sequence; the
-- action has an optional third argument (a spawn command or workspace number).
sweets.bind("MOD+Return", "spawn", "foot")  -- spawn a terminal
sweets.bind("MOD+q", "close")               -- close the focused window
sweets.bind("MOD+Shift+q", "quit")          -- quit the compositor
sweets.bind("MOD+Shift+r", "reload")        -- reload the configuration
sweets.bind("MOD+Shift+e", "dismiss_error") -- hide the config-error bar
sweets.bind("MOD+space", "toggle_floating") -- toggle floating mode
sweets.bind("MOD+f", "fullscreen")          -- toggle fullscreen mode
sweets.bind("MOD+Shift+f", "maximize")      -- toggle maximize (full usable area)
sweets.bind("MOD+m", "minimize")            -- minimize the focused window
sweets.bind("MOD+Shift+m", "unminimize")    -- restore the last minimized window
sweets.bind("MOD+s", "special_toggle")      -- show or hide the special workspace
sweets.bind("MOD+Shift+s", "special_move")  -- move focused window to special

-- Layout of the active workspace. cycle_layout steps through the layouts;
-- "layout" sets one directly ("tile", "monocle", "dwindle", "centered", "grid",
-- "columns", "deck")
sweets.bind("MOD+w", "cycle_layout") -- switch to the next layout
-- sweets.bind("MOD+Shift+w", "cycle_layout", "prev") -- cycle backward
-- sweets.bind("MOD+t", "layout", "tile")
-- sweets.bind("MOD+Shift+w", "layout", "monocle")
-- grid_balance resets the grid layout to even rows/columns (no-op elsewhere)
sweets.bind("MOD+u", "grid_balance")

-- Tabbed groups: turn any tiled window into a tabbed container. "group" toggles
-- a group on the focused window (new windows then open as tabs inside it);
-- "cycle_tab"/"move_tab" step/reorder tabs; "eject" pops the focused tab out.
sweets.bind("MOD+a", "group")
sweets.bind("MOD+Tab", "cycle_tab")
-- sweets.bind("MOD+Shift+Tab", "cycle_tab", "prev")
-- sweets.bind("MOD+Shift+comma", "move_tab", "prev")
-- sweets.bind("MOD+Shift+period", "move_tab")
sweets.bind("MOD+e", "eject")

-- Which side the master area sits on. cycle_master_position rotates through
-- left/right/top/bottom; "master_position" sets one directly
sweets.bind("MOD+i", "cycle_master_position")
-- sweets.bind("MOD+Shift+Left", "master_position", "left")
-- sweets.bind("MOD+Shift+Right", "master_position", "right")
-- sweets.bind("MOD+Shift+Up", "master_position", "top")
-- sweets.bind("MOD+Shift+Down", "master_position", "bottom")

-- Resize the focused tiled window. =/- change the master/stack width; Shift
-- changes the focused stack window's height. Keypad equivalents are included.
sweets.bind("MOD+equal", "resize_grow")
sweets.bind("MOD+minus", "resize_shrink")
sweets.bind("MOD+Shift+equal", "resize_grow_vertical")
sweets.bind("MOD+Shift+minus", "resize_shrink_vertical")
sweets.bind("MOD+KP_Add", "resize_grow")
sweets.bind("MOD+KP_Subtract", "resize_shrink")
sweets.bind("MOD+Shift+KP_Add", "resize_grow_vertical")
sweets.bind("MOD+Shift+KP_Subtract", "resize_shrink_vertical")

-- Browser chords: press and release MOD+b, then press the final key (XMonad / Emacs / Vim)-style
sweets.bind("MOD+b f", "spawn", "firefox")
sweets.bind("MOD+b c", "spawn", "chromium")

-- Workspaces 1..9: switch with MOD+N, move the focused window with MOD+Shift+N.
-- To use fewer workspaces, set workspace_count above and shorten this loop to
-- match (e.g. `for i = 1, 5`); binds past workspace_count are ignored anyway.
for i = 1, 9 do
    sweets.bind("MOD+" .. i, "workspace", i)
    sweets.bind("MOD+Shift+" .. i, "workspace_move", i)
end
-- Workspace 10 is bound to MOD+0
sweets.bind("MOD+0", "workspace", 10)
sweets.bind("MOD+Shift+0", "workspace_move", 10)

-- Default directional focus and movement:
--   MOD+h/j/k/l and MOD+Arrows        focus left/down/up/right (j/k cycle)
--   MOD+Shift+h/j/k/l and MOD+Shift+Arrows  move the focused window
-- Rebind any of these keys in your user config to override the default.

-- Focus directionally in all four directions
sweets.bind("MOD+j", "focus_next")      -- focus the next window
sweets.bind("MOD+k", "focus_prev")      -- focus the previous window
sweets.bind("MOD+h", "focus_left")      -- focus the left window
sweets.bind("MOD+l", "focus_right")     -- focus the right window
-- Arrow keys focus directionally in all four directions.
sweets.bind("MOD+Left", "focus_left")   -- focus the left window
sweets.bind("MOD+Right", "focus_right") -- focus the right window
sweets.bind("MOD+Up", "focus_up")       -- focus the up window
sweets.bind("MOD+Down", "focus_down")   -- focus the down window

-- Move the focused window directionally; at the edge it crosses to the next
-- monitor (see move_cross_monitor). A window in a tabbed group carries the whole
-- group, on-workspace and across monitors
sweets.bind("MOD+Shift+h", "move_left")      -- move the window/group left
sweets.bind("MOD+Shift+l", "move_right")     -- move the window/group right
sweets.bind("MOD+Shift+k", "move_up")        -- move the window/group up
sweets.bind("MOD+Shift+j", "move_down")      -- move the window/group down
-- Arrow keys move directionally too.
sweets.bind("MOD+Shift+Left", "move_left")   -- move the window/group left
sweets.bind("MOD+Shift+Right", "move_right") -- move the window/group right
sweets.bind("MOD+Shift+Up", "move_up")       -- move the window/group up
sweets.bind("MOD+Shift+Down", "move_down")   -- move the window/group down

-- Eject the focused tab from its group, then move it as a lone window (same
-- keys, one modifier over). On an ungrouped window these just move it
sweets.bind("MOD+Alt+Shift+h", "move_eject_left")
sweets.bind("MOD+Alt+Shift+l", "move_eject_right")
sweets.bind("MOD+Alt+Shift+k", "move_eject_up")
sweets.bind("MOD+Alt+Shift+j", "move_eject_down")
sweets.bind("MOD+Alt+Shift+Left", "move_eject_left")
sweets.bind("MOD+Alt+Shift+Right", "move_eject_right")
sweets.bind("MOD+Alt+Shift+Up", "move_eject_up")
sweets.bind("MOD+Alt+Shift+Down", "move_eject_down")

-- Media keys. These bind the laptop/keyboard XF86 multimedia keys to external
-- helper commands via "spawn", so the matching tool must be installed:
--   volume/mute -> wpctl (PipeWire/WirePlumber); on PulseAudio use pactl instead
--   brightness  -> brightnessctl
--   playback    -> playerctl
-- Volume: step 5%, capped at 100% so apps cannot be boosted past unity.
sweets.bind("XF86AudioRaiseVolume", "spawn",
    "wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+")
sweets.bind("XF86AudioLowerVolume", "spawn",
    "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-")
sweets.bind("XF86AudioMute", "spawn",
    "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle")
sweets.bind("XF86AudioMicMute", "spawn",
    "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle")
-- PulseAudio equivalents if you do not run PipeWire:
--   pactl set-sink-volume @DEFAULT_SINK@ +5%
--   pactl set-sink-volume @DEFAULT_SINK@ -5%
--   pactl set-sink-mute @DEFAULT_SINK@ toggle
--   pactl set-source-mute @DEFAULT_SOURCE@ toggle

-- Backlight brightness: step 5%.
sweets.bind("XF86MonBrightnessUp", "spawn", "brightnessctl set 5%+")
sweets.bind("XF86MonBrightnessDown", "spawn", "brightnessctl set 5%-")

-- Media playback control.
sweets.bind("XF86AudioPlay", "spawn", "playerctl play-pause")
sweets.bind("XF86AudioPause", "spawn", "playerctl play-pause")
sweets.bind("XF86AudioNext", "spawn", "playerctl next")
sweets.bind("XF86AudioPrev", "spawn", "playerctl previous")
sweets.bind("XF86AudioStop", "spawn", "playerctl stop")

-- Optional: split a large config across files with sweets.include. Paths are
-- relative to this file (absolute paths and a leading ~ also work). Each file
-- loads inline where the call appears and shares this same scope, so later files
-- and lines override earlier ones. Included files are watched for hot reload too,
-- so editing bindings.lua alone reloads. List the files the running config was
-- built from with `sweetctl config-sources`.
-- sweets.include("bindings.lua")
-- sweets.include("rules.lua")
-- sweets.include("monitors.lua")
