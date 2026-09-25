-- Sweets default configuration
--
-- Do not edit the installed copy. Updates may overwrite it.
--
-- Put your changes in:
--   ${XDG_CONFIG_HOME:-$HOME/.config}/sweets/sweets.lua
--
-- Sweets loads this file first, then your user file. Add only the settings you
-- want to override. To create your file, run one of:
--
--   sweets --init-config          # commented examples; defaults stay live
--   sweets --init-config --full   # a copy of every default
--
-- A full copy overrides everything it declares, so later default changes will
-- not reach those settings.
-- Saving your file reloads it. Use MOD+Shift+R or `sweets msg reload` to retry.
-- See the configuration guide for defaults and emergency bindings.
--
-- You can split your config into files under the same config root.
-- Includes use paths relative to the current file and reload automatically:
--
--   sweets.include("rules.lua")
--   sweets.include("parts/monitors.lua")
--
-- Undeclared variables are errors. Use true/false, quote strings, and declare
-- variables before use.

-- === Palette ===

-- Colors use #RRGGBB[AA].
local colors = {
    magenta = "#C27AFF",
    gray = "#333338",
    red = "#F7768E",
    yellow = "#E0AF68",
    background = "#12121c",
    dim = "#000000A6",
}

-- === Startup ===

-- Active defaults

-- Start the private rootless XWayland server. Requires Xwayland 24.1.0+.
-- Native Wayland apps still work if XWayland fails.
sweets.xwayland({
    enabled = true,
})

-- Optional examples

-- Set environment variables for future commands.
-- sweets.env("MOZ_ENABLE_WAYLAND", "1")

-- Run commands once after startup. Use direct argv only.
-- sweets.exec_once({ "mako" })
-- sweets.exec_once({ "waybar" })
-- sweets.exec_once({ "veilad" })

-- Limit screen capture, clipboard, and fake input to named programs.
-- Allow your screen-sharing portal first. Changes need a restart.
-- sweets.permissions({ enforce = true })
-- sweets.permission({
--     program = "/usr/lib/xdg-desktop-portal-wlr",
--     protocol = "screencopy",
--     mode = "allow",
-- })
-- sweets.permission({ program = "/usr/bin/grim", protocol = "screencopy", mode = "allow" })

-- === General ===

sweets.general({
    background = colors.background,
    -- Modifier used by every MOD binding.
    mod_key = "SUPER", -- SUPER | ALT | CTRL | SHIFT
    -- "shared" is global. "per_monitor" gives each monitor its own set.
    workspace_mode = "shared",
    -- "select" focuses the output showing a workspace, "swap" brings it here
    workspace_shown_elsewhere = "select",
    -- Usable workspaces (1-10). Update the binding loop below to match.
    workspace_count = 10,
    -- Follow windows moved to another workspace.
    workspace_move_follow = false,
    -- Re-pressing the current workspace's key returns to the previous one.
    workspace_back_and_forth = false,
    -- Let relative workspace actions wrap from the last workspace to the first.
    workspace_wrap = false,
    -- Let relative workspace actions pass over workspaces with no windows.
    workspace_skip_empty = false,
    -- Disable cross-application middle-click paste for clients launched afterward.
    -- primary_selection = false,
    -- Continue directional focus onto adjacent monitors.
    focus_cross_monitor = true,
    -- Move windows across monitor edges.
    move_cross_monitor = true,
    -- Center tiled windows when a MOD+left drag starts.
    drag_center_cursor = true,
    -- Snap a dragged or resized floating window to the work area and to the
    -- other floating windows on its output.
    snap = {
        enabled = false,
        -- Capture distances, in logical pixels.
        monitor_gap = 10,
        window_gap = 10,
        -- Land a gap short of flush, where a tiled window would sit.
        respect_gaps = false,
    },
    -- Resize a window by dragging its border, with no modifier held.
    resize_on_border = false,
    -- Extra logical pixels outside the border that still count as the border.
    resize_border_grab = 8,
    -- Where a MOD+left dragged tiled window would land. A colour, a gradient
    -- table like a border colour, or false.
    insert_hint = false,
    -- Frame rate for windows kept drawing by the render_unfocused window rule
    -- below. A cap from 1 to 60; nothing is paced unless a rule asks for it.
    render_unfocused_fps = 15,
    -- Restart a crashed screen locker at most three times while the session
    -- remains locked. Leave this unset if your locker supervises itself.
    -- lock_restart = { "swaylock" },
    -- Open a window started by a spawn binding on the workspace the binding
    -- ran on, even if you switched away while it started. Works for apps that
    -- read XDG_ACTIVATION_TOKEN, such as GTK 4 apps and foot.
    spawn_origin_placement = true,
    -- Seconds a launched app has to open its window, from 1 to 600.
    spawn_origin_timeout = 30,
    -- What closing a laptop lid does to the built-in screen. "disable_panel"
    -- turns it off and moves its windows to the other monitors; "none" leaves
    -- the outputs alone. A lid switch binding runs either way.
    lid_switch = "disable_panel", -- disable_panel | none
    -- Who acts on the power key. "system" leaves it to logind, which powers
    -- the machine off. "compositor" asks logind to leave it alone so the
    -- XF86PowerOff binding below runs instead; bind that key before setting
    -- this, or the key does nothing.
    power_key = "system", -- system | compositor
})

-- === Layout ===

sweets.layout({
    master = 50,
    -- Initial layout for new workspaces.
    default = "tile",
    -- Windows in the master area of tile, centered and deck, from 1 to 16.
    master_count = 1,
    -- Side occupied by the master area.
    master_position = "left", -- left | right | top | bottom
    -- Insert at master, at stack end, or after the focused tile.
    new_window = "master", -- master | stack | after_focused
    -- Drag threshold for reordering. Lower values reorder sooner.
    reorder_ratio = 0.3, -- 0.1 through 0.9
    -- Logical pixels one keyboard floating move or resize action travels.
    floating_step = 50, -- 1 through 1024
    -- Logical pixels one runtime gaps adjustment travels.
    gaps_step = 5, -- 1 through 4096
    -- Layout cycle order. Entries must be unique.
    cycle = { "tile", "monocle", "centered", "grid", "columns", "deck", "dwindle", "scrolling" },
    -- Margin no window may claim, taken after layer-shell exclusive zones.
    -- One number applies to all four edges, an omitted side in a table is 0.
    -- struts = { top = 0, bottom = 0, left = 0, right = 0 },
})

-- Scrolling layout
sweets.scrolling({
    -- Width of a column: up to 1 is a share of the screen, above 1 is pixels
    column_width = 0.5,
    -- Widths cycle_column_width steps through, in this order
    column_widths = { 0.333, 0.5, 0.667, 1.0 },
    -- How far one resize_grow or resize_shrink changes a column's width
    resize_step = 0.1, -- 0.01 through 0.5
    -- Where focusing a column puts it: fit | center | center_on_overflow
    focus = "fit",
    -- How much of a window must already be shown for the pointer to scroll to
    -- it; 0 never scrolls
    follow_min_visible = 0.0,
    -- Whether focus_left and focus_right wrap at the ends of the strip
    wrap_focus = false,
    -- Workspaces only column: fill | center | start
    single_column = "fill",
    -- Strip narrower than the screen: center | start
    narrow_strip = "center",
    -- Which way the strip grows from its first column: right | left | down | up
    direction = "right",
})

-- === Appearance ===

-- Active defaults

-- Gaps use logical pixels. Smart gaps hide outer gaps for one tiled window.
-- The outer margin takes one number for all four edges, or a table naming any
-- of top, bottom, left, and right; an omitted side is 0.
sweets.gaps({
    inner = 8,
    outer = 8,
    smart = true,
})

-- Borders use logical pixels. Smart borders hide for one tiled window.
--
-- Each colour is one #RRGGBB[AA] string, or a table of up to 8 gradient stops
-- with an optional angle in degrees clockwise from left-to-right:
--     focused = { colors.magenta, colors.blue, angle = 45 },
sweets.border({
    width = 4,
    smart = false,
    focused = colors.magenta,
    unfocused = colors.gray,
    urgent = colors.red,
    -- A window that ignored a close for five seconds; see force_close.
    unresponsive = colors.yellow,
    -- Optional live markers; leave unset to use the ordinary focus paint.
    -- pinned = colors.blue,
    -- above = colors.green,
    -- captured = colors.red,
})

-- Managed window corner radius in logical pixels.
-- Fullscreen and smart-gap single windows stay square.
--
-- `opacity` is one number for every state, or a table naming `focused`,
-- `unfocused` and `dragged`. A window rule overrides it for one window.
-- Borders and popups keep their own opacity. See animations.window_opacity to
-- crossfade the step.
--
-- `dragged` applies while a pointer move grab is carrying the window, which is
-- what makes it easy to see where a window is being placed. It is absent by
-- default, and an absent value is the focus state's own opacity, so nothing
-- changes until one is written.
--
-- `dim_inactive` is either a black strength from 0.0 through 1.0, a
-- #RRGGBB[AA] overlay colour, or false. A window rule may use false to clear a
-- dim selected by an earlier rule.
-- `modal_parent` affects a window while a mapped modal child names it as
-- parent. `dim` has the same shape as dim_inactive; `focus = "dialog"` sends an
-- explicit focus of the parent to the dialog. Both are disabled by default.
sweets.window({
    corner_radius = 12,
 -- opacity = { focused = 1.0, unfocused = 0.92, dragged = 0.7 },
 -- dim_inactive = 0.15,
 -- modal_parent = { dim = "#00000066", focus = "dialog" },
})

-- Drop shadow behind managed windows
--
-- `range` is how far the falloff reaches in logical pixels and `render_power`
-- how fast it decays. `offset` moves the shadow, `scale` grows or shrinks it,
-- and `sharp` replaces the falloff with a hard edge. `color` accepts one color
-- or a gradient, and its alpha is the shadow's strength; `color_inactive`
-- applies while another window holds focus and defaults to `color`.
--
-- The shadow is drawn around the window, never through it, so a translucent
-- window still shows the desktop rather than its own shadow. A `scale` below
-- 1 with no offset is therefore hidden behind its own window.
--
-- Fullscreen, maximized and smart-gap single windows draw none, the way they
-- stay square. Two adjacent tiled windows cast into the same gap, so at small
-- gaps set `floating_only` and keep shadows for the windows lifted off the
-- desktop. A window rule overrides both.
--
-- sweets.shadow({
--     enabled = true,
--     range = 20,
--     render_power = 3, -- 1 through 4
--     offset = { 0, 6 },
--     scale = 1.0, -- 0.05 through 2.0
--     sharp = false,
--     floating_only = false,
--     color = "#000000B0",
--     color_inactive = "#00000060",
-- })

-- A layer-shell surface casts one only where a rule asks, because its
-- rectangle is not always its visual shape: a notification daemon often owns a
-- full-output surface and draws one small toast inside it. `corner_radius` is
-- the shape Sweets assumes; it rounds the shadow and any blur Sweets draws for
-- that surface, and never clips the client's own pixels or its input region.
--
-- One number rounds every corner; a table names the corners that are round and
-- leaves the rest square, for a bar whose top edge sits against the screen.
--
-- sweets.layer_rule({ namespace = "waybar", shadow = true, corner_radius = 12 })
-- sweets.layer_rule({
--     namespace = "waybar",
--     shadow = true,
--     corner_radius = { bottom_right = 14, bottom_left = 14 },
-- })

-- Layer rules take exclude too, over namespace and layer.
--
-- sweets.layer_rule({ layer = "top", exclude = { namespace = "mako" }, blur = true })

-- dim_around darkens the rest of the output behind one surface, which makes a
-- launcher or a prompt stand out. A window only draws one while it floats.
-- Several on one output never stack: it is darkened once, in the strongest
-- colour asked for, the special workspace's dim below included. `false`
-- clears an earlier rule.
--
-- sweets.layer_rule({ namespace = "fuzzel", dim_around = "#00000099" })
-- sweets.window_rule({ app_id = "gcr-prompter", floating = true, dim_around = "#000000B3" })

-- Dim color behind the special workspace overlay.
sweets.special({
    dim = colors.dim,
})

-- Optional examples

-- Override tiled appearance for one layout. Omitted fields inherit.
-- Settings resolve global, then monitor, then workspace, then layout, and a
-- window rule wins over all four. Floating windows skip the layout step.
-- sweets.layout_style("monocle", {
--     border = { width = 0 },
--     gaps = { inner = 0, outer = 0, smart = false },
--     window = { corner_radius = 0 },
-- })

-- Style the config error bar. Omit this block for the default style.
-- Colors use #RRGGBB[AA]. Font uses a Pango description.
-- sweets.notify({
--     background = "#420F0F",
--     text = "#FFFFFF",
--     accent = "#ED4545",
--     font = "Monospace 10",
-- })

-- === Input ===

-- Active defaults

-- Cursor theme and size. Omit theme to use XCURSOR_THEME or the system default.
sweets.cursor({
    size = 24,
    -- theme = "Adwaita",
    -- Hide the cursor while you type. Moving, clicking or scrolling the mouse
    -- brings it back. Typing on a virtual keyboard never hides it.
    hide_on_key_press = false,
    -- Hide the cursor after this many seconds without mouse input. 0 never
    -- hides it. Typing does not count as mouse input, so the cursor still
    -- goes away while you write
    inactive_timeout = 0, -- 0 through 3600 seconds
})

-- Follow explicit focus, workspace changes, and newly focused windows.
sweets.pointer({
    -- Moving the pointer into a window focuses it. Set false for click-to-focus.
    -- Moving onto another monitor still selects it either way.
    focus_follows_mouse = true,
    follow_focus = true,
    -- Restore the last position. false centers the pointer.
    follow_focus_restore = true,
    -- Follow workspace switches.
    follow_workspace = true,
    -- Follow newly focused windows.
    follow_new_window = true,
    -- Keep the pointer in place for dialogs.
    follow_new_window_dialogs = false,
    -- Keep the cursor visible after following.
    hide_when_following = false,
})

sweets.keyboard({
    -- Empty XKB names inherit the XKB/environment defaults.
    -- rules = "",
    -- model = "",
    -- layout = "",
    -- variant = "",
    -- options = "",
    -- Track the XKB group per window instead of for the whole seat.
    -- track_layout = "window",
    repeat_delay = 200,
    repeat_rate = 25,
    numlock = true,
})

-- Optional examples

-- Optional libinput settings. The global block applies before matching device
-- blocks. Matching blocks apply in declaration order.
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
--     disable_while_trackpointing = true,
--     click_method = "clickfinger",
--     tap_button_map = "lmr",
--     scroll_factor = { horizontal = 0.4, vertical = 0.6 },
-- })
-- Turn the touchpad off only while a mouse is plugged in. Not every touchpad
-- offers this; sweets msg input reports it under unsupported_settings.
-- sweets.input("touchpad", { enabled = "disabled_on_external_mouse" })
-- sweets.input("name:ELAN", {
--     accel_speed = -0.25,
-- })
-- sweets.input("name:Trackball", {
--     scroll_method = "on_button_down",
--     scroll_button = "BTN_SIDE",
--     scroll_button_lock = true,
-- })
-- sweets.input("name:SynPS/2 Synaptics TouchPad", { enabled = false })

-- Switch the active keyboard layout without an XKB option. The argument is
-- next, prev, or a position in the `layout` list above starting at 1. XKB
-- compiles at most four layouts and drops the rest.
--
-- sweets.bind("MOD+space", "keyboard_layout", "next")
-- sweets.bind("MOD+Shift+space", "keyboard_layout", "prev")
-- sweets.bind("MOD+F1", "keyboard_layout", 1)

-- A modifier tap can run an action after release. Pressing another key,
-- clicking, or scrolling while it is held cancels the tap; both key edges
-- still reach the focused application.
-- sweets.bind("Super_L", "spawn", { "fuzzel" }, { on = "release" })

-- Bind a physical key by its XKB code (the number shown by wev). For example,
-- `code:51` follows that key position across layout changes. AltGr,
-- ISO_Level3_Shift, and Mod5 name level 3; ISO_Level5_Shift names level 5.
-- sweets.bind("MOD+code:51", "special_toggle")
-- sweets.bind("AltGr+Return", "spawn", { "foot" })

-- Lid and tablet switches require explicit bindings.
-- Commands use direct argv and also run while locked.
--
-- sweets.bind_switch("lid:closed", "spawn", { "veila", "lock" })
-- sweets.bind_switch("lid:open", "spawn", { "notify-send", "Lid opened" })
-- sweets.bind_switch("tablet_mode:on", "spawn", { "wvkbd-mobintl" })
-- sweets.bind_switch("tablet_mode:off", "spawn", { "pkill", "wvkbd-mobintl" })

-- === Outputs and workspaces ===

-- Optional examples

-- Monitors

-- Run `sweets msg outputs` for connector names and monitor identities.
-- Positions are logical; modes are physical. Each rule needs one field.
-- Unlisted monitors use backend defaults and automatic placement unless a
-- fallback rule supplies per-output defaults. The fallback never changes a
-- monitor named by connector or description; it cannot set position, enabled,
-- or focus_at_startup.
-- sweets.monitor("*", { scale = "auto", mode = "highest_refresh" })
--
-- Name a monitor by what it reports about itself and the rule survives moving
-- the cable to another port. Every field you give must match. A connector rule
-- wins over this one; two identical panels differ only in `serial`.
--
-- sweets.monitor({ make = "DEL", model = "S2719DGF" }, {
--     -- "preferred", "highest", or "highest_refresh" instead of a size.
--     -- A keyword still picks correctly after a firmware update.
--     mode = "highest_refresh",
--     -- A number, or "auto" to derive one from the monitor's size. "auto"
--     -- picks what GNOME would; write a number if you prefer another.
--     scale = 1.5,
--     -- This monitor's own colour behind windows, overriding
--     -- general.background.
--     background = "#101018",
--     -- Start the session selected on this monitor, with the pointer
--     -- in its middle. Applies once.
--     focus_at_startup = true,
-- })
--
-- sweets.monitor("DP-1", {
--     position = { -2560, 0 },
--     mode = { 2560, 1440 },
--     refresh_hz = 144,
--     scale = 1.5,
--     transform = "normal",
--     enabled = true,
--     -- Fixed desktop. VRR only for opted-in fullscreen rules.
--     adaptive_sync = "on_demand",
--     -- Crushed blacks: try "limited". Washed out: try "full".
--     rgb_range = "limited",
--     -- Layout overrides for this monitor. Omitted fields inherit.
--     gaps = { inner = 4, outer = 4 },
--     border = { width = 2 },
--     window = { corner_radius = 6 },
--     -- Replaces sweets.layout's struts on this monitor.
--     struts = { top = 0 },
-- })

-- Workspaces

-- Pin a workspace to a connector or to the EDID identity shown by
-- `sweets msg outputs`. A description follows its panel across ports.
--
-- sweets.workspace(1, { name = "web", monitor = "eDP-1" })
-- sweets.workspace(4, { name = "code", monitor = "DP-1" })
-- sweets.workspace(2, { monitor = { make = "DEL", serial = "123" } })
-- Names label panels and IPC; actions still use workspace numbers.
--
-- Give a workspace its own starting layout and appearance. `layout` is where
-- it starts and returns on reload; cycle_layout still changes it.
--
-- sweets.workspace(3, {
--     layout = "monocle",
--     gaps = { inner = 0, outer = 0, smart = false },
--     border = { width = 0 },
--     window = { corner_radius = 0 },
-- })

-- === Animations ===

-- Name a curve once and use it by name below. The built-in names are
-- "default", "linear", "ease", "ease_in", "ease_out" and "ease_in_out"
-- Declaration must come before the uses that read it
sweets.curve("standard", { 0.33, 1.0, 0.68, 1.0 })
-- sweets.curve("my_curve", { 0.1, 0.1, 0.2, 1.0 })

sweets.animations({
    enabled = false,
    -- Seeds duration and curve for every family below
    defaults = {
        curve = "standard",
    },
    -- Paces every geometry motion: moving, resizing and both at once
    window_move = {
        enabled = true,
        duration = 220,
    },
    -- Crossfades a window's border between the colours set by sweets.border
    -- when focus or urgency moves
    border = {
        enabled = true,
        duration = 160,
    },
    -- Crossfades a window between the opacity its focus and drag states
    -- resolve. Does nothing until sweets.window or a window rule sets them
    -- apart. Set enabled = false, or duration = 0, for an instant step
    window_opacity = {
        enabled = true,
        duration = 160,
    },
    window_open = {
        enabled = true,
        -- "slide" travels in whole; "slide_fade" also fades on the way
        type = "fade", -- fade | zoom | slide | slide_fade
        scale = 0.8,
        -- "auto" enters from the work-area edge this window's slot lies along
        direction = "auto", -- auto | left | right | up | down
        -- "auto" travels exactly far enough to start outside the screen, which
        -- depends on the window's own size and position
        distance = "auto", -- auto | 0..=4096
        duration = 220,
     -- curve = "my_curve",
    },
    window_close = {
        enabled = true,
        type = "fade", -- fade | zoom | slide | slide_fade
        scale = 0.8,
        -- "auto" enters from the work-area edge this window's slot lies along
        direction = "auto", -- auto | left | right | up | down
        distance = "auto", -- auto | 0..=4096
        duration = 220,
    },
    window_minimize = {
        enabled = true,
        type = "fade", -- fade | zoom | slide | slide_fade
        scale = 0.8,
        -- "auto" enters from the work-area edge this window's slot lies along
        direction = "auto", -- auto | left | right | up | down
        distance = "auto", -- auto | 0..=4096
        duration = 220,
    },
    -- Layer surfaces that reserve no space: launchers, notifications, OSDs
    layer_open = {
        enabled = true,
        -- "slide" travels in whole; "slide_fade" also fades on the way
        type = "fade", -- fade | slide | slide_fade
        -- "auto" slides from the edge the surface is anchored to
        direction = "auto", -- auto | left | right | up | down
        -- "auto" travels exactly far enough to start outside the screen, which
        -- depends on the surface's own size and position
        distance = "auto", -- auto | 0..=4096
        duration = 160,
    },
    layer_close = {
        enabled = true,
        type = "fade", -- fade | slide | slide_fade
        direction = "auto", -- auto | left | right | up | down
        distance = "auto", -- auto | 0..=4096
        duration = 160,
    },
    workspace_switch = {
        enabled = true,
        duration = 220,
        direction = "auto",
    },
    special_workspace = {
        enabled = true,
        type = "fade", -- fade | zoom | slide | slide_fade
        scale = 0.8,
        -- "auto" enters from the work-area edge this window's slot lies along
        direction = "auto", -- auto | left | right | up | down
        distance = "auto", -- auto | 0..=4096
        duration = 220,
    },
})

-- === Rules and effects ===

-- Optional examples

-- Window rules

-- Match opening metadata in declaration order.
-- Opening properties affect future windows. Appearance updates live.
-- Inspect matches with `sweets msg windows` and
-- `sweets msg window-rule WINDOW_ID`.
--
-- app_id and title take a bare string, which matches exactly, or a table
-- naming one of exact | prefix | suffix | contains, plus optional ignore_case.
--
-- sweets.window_rule({ app_id = { prefix = "org.mozilla." }, opacity = 0.95 })
-- sweets.window_rule({
--     title = { contains = "Picture-in-Picture" },
--     floating = true,
-- })
--
-- exclude carves a hole in a rule, taking the same matcher fields. Several
-- exclusions go in a list, and each clause is complete in itself.
--
-- sweets.window_rule({
--     app_id = { suffix = "term" },
--     exclude = { title = { contains = "mpv" } },
--     blur = true,
-- })
-- sweets.window_rule({
--     app_id = "chromium",
--     exclude = { { dialog = true }, { title = "Save File" } },
--     workspace = 2,
-- })
--
-- at_startup matches a window mapped within 60 seconds of compositor start,
-- measured from start rather than from config load.
--
-- sweets.window_rule({
--     app_id = "org.gnome.Fractal",
--     at_startup = true,
--     workspace = 4,
-- })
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
--     -- What an activation request from this window does.
--     -- ignore | set_urgent | focus. Omitted: focus when the request carries a
--     -- recognized seat serial, otherwise mark urgent.
--     on_xdg_activate = "set_urgent",
--     -- Override individual corners for this future window. An omitted corner
--     -- is square.
--     corner_radius = {
--         top_left = 18,
--         top_right = 18,
--         bottom_right = 8,
--         bottom_left = 8,
--     },
-- })
-- sweets.window_rule({
--     backend = "xwayland",
--     -- X11 class, not instance.
--     app_id = "steam",
--     monitor = "DP-1",
--     adaptive_sync = true,
-- })
-- A window rule's monitor may also be { make = "DEL", serial = "123" }.
-- sweets.window_rule({ app_id = "mpv", fullscreen = true })
-- sweets.window_rule({ app_id = "spotify", special = "music" })
-- sweets.window_rule({ app_id = "firefox", scroll_factor = 0.75 })
-- sweets.window_rule({ app_id = "sweets-aspect-demo", floating = true, keep_aspect_ratio = true })

-- Window appearance

-- Opacity affects window content, not borders or popups. It is one number for
-- both focus states, or a table naming them.
-- Blur also requires sweets.blur({ enabled = true }).
-- "optimized" samples the background. "scene" includes lower windows.
-- Use `popups` to style owned XDG popups separately.
--
-- sweets.blur({
--     enabled = true,
--     mode = "optimized",
--     strength = 8, -- 1 through 15
--     noise = 0.02, -- 0.0 through 0.25
--     saturation = 1.0, -- 0.0 (grey) through 4.0
--     brightness = 1.0, -- 0.0 through 2.0
--     contrast = 1.0, -- 0.0 (flat grey) through 2.0
-- })
--
-- sweets.window_rule({
--     backend = "xdg",
--     app_id = "foot",
--     -- Opening property. Applies after relaunch.
--     workspace = 2,
--     opacity = 0.88,
--     blur = true,
--     blur_mode = "optimized",
-- })
-- sweets.window_rule({
--     backend = "xwayland",
--     -- X11 class, not instance.
--     app_id = "XTerm",
--     opacity = 0.92,
-- })
-- sweets.window_rule({
--     app_id = "mpv",
--     -- Keep one window opaque in every state, dragging included, whichever
--     -- window holds focus.
--     opacity = 1.0,
-- })
-- sweets.window_rule({
--     app_id = "zen",
--     -- Or set the states apart for one window only.
--     opacity = { focused = 0.95, unfocused = 0.8, dragged = 0.6 },
-- })
-- sweets.window_rule({
--     app_id = "foot",
--     -- Overrides sweets.shadow for this window, floating_only included.
--     shadow = false,
-- })
-- sweets.window_rule({
--     app_id = "org.keepassxc.KeePassXC",
--     -- Overrides sweets.border for this window. Each field is independent, so
--     -- naming one state leaves the others inherited.
--     border = { focused = "#F7768E", unfocused = "#7D0D2D" },
-- })
-- -- No border at all. A later rule's border = true gives the width back.
-- sweets.window_rule({ app_id = "mpv", border = false })
-- sweets.window_rule({
--     app_id = "foot",
--     -- A rule width wins over layout_style and sweets.border alike.
--     border = { width = 2, focused = { "#C27AFF", "#7AA2F7", angle = 45 } },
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

-- Keeping the screen awake

-- idle_inhibit holds the idle timers off while its mode is satisfied, for X11
-- clients, which cannot inhibit at all, and for players that inhibit
-- unreliably. none | always | focus | fullscreen. Every mode needs the window
-- on screen, so minimizing it or hiding its workspace releases it. This adds
-- inhibition and never removes a client's own; a locked session never inhibits.
-- A well-behaved Wayland player already inhibits by itself and needs no rule.
--
-- sweets.window_rule({ backend = "xwayland", app_id = "vlc", idle_inhibit = "fullscreen" })

-- Keeping a hidden window drawing

-- A window that is on screen nowhere gets no frame callbacks, so a client that
-- draws only when told a frame is due freezes there - which is what a shared
-- window does the moment you switch workspaces. render_unfocused keeps it
-- drawing at general.render_unfocused_fps. It is still composited on no
-- output. Minimized windows are never paced.
--
-- Set it on the window being captured, not the tool capturing it: a rule on
-- OBS keeps OBS's own window drawing and does nothing for its sources. Each
-- one keeps a client rendering that would otherwise be idle, so name the
-- windows you actually share rather than a broad match. On more than one
-- monitor, a window is hidden only once its own monitor switches away.
--
-- sweets.window_rule({ app_id = "org.mozilla.firefox", render_unfocused = true })

-- Per-window opt-outs

-- animation = false excludes one window from its own open, close and minimize
-- animations, for a prompt that should just appear or a helper that opens and
-- closes constantly. Moving and resizing are not covered: a relayout moves
-- every affected window on one clock, so excluding one would leave it jumping
-- while its neighbours travel. Its neighbours still reflow around it normally.
--
-- sweets.window_rule({ app_id = "gcr-prompter", animation = false })
-- sweets.window_rule({ app_id = "dropdown", animation = {
--     open = { type = "slide", direction = "down", duration = 260 },
--     minimize = false,
-- } })

-- shortcuts_inhibit = false refuses that window's requests to take over the
-- keyboard, so your bindings keep working while it has focus. Only a client
-- that actually asks is affected: a VM viewer, a remote desktop client, or a
-- browser page using the Keyboard Lock API. Most applications never ask, and
-- the rule does nothing for those. The window is told its request was
-- declined, and toggle_shortcuts_inhibit cannot grant it either - remove the
-- rule and relaunch to allow it again.
--
-- sweets.window_rule({ app_id = "org.gnome.Boxes", shortcuts_inhibit = false })

-- maximize_requests, minimize_requests and fullscreen_requests control later
-- state changes requested by the application itself. false refuses both
-- directions where the protocol provides them. This does not block your
-- bindings or IPC actions. Use maximized = false or fullscreen = false above
-- for the state requested before the first map instead. Refusing fullscreen
-- can expose assumptions in games, so test the application in windowed mode.
-- Remove the rule and relaunch to change the policy of an existing window.
--
-- sweets.window_rule({
--     app_id = "org.example.Game",
--     maximize_requests = false,
--     minimize_requests = false,
--     fullscreen_requests = false,
-- })

-- Capture privacy

-- block_out_from replaces a window with a solid black rectangle in screen
-- captures. The screen itself is unchanged, and the window's popups, border
-- and blur go with it.
--
-- This reduces accidental exposure. It is not a confidentiality guarantee: it
-- controls only what Sweets hands to a capture request.
--
-- screencast     blocks screen sharing, calls and recorders
-- screen_capture blocks every capture, screenshots included
-- none           blocks nothing, and releases an earlier matching rule
--
-- Sweets cannot tell a screen share from a screenshot tool - both ask over the
-- same interfaces - so what the modes select is whether a request is part of a
-- continuing stream or a single copy. Screenshot tools that ask the newer way,
-- grim among them, count as a stream, so screencast blocks those too. Use
-- screen_capture when the answer is "never captured".
--
-- Match on app_id rather than a live title: a rule always uses the identity
-- the window had when it opened.
--
-- sweets.window_rule({
--     app_id = "org.keepassxc.KeePassXC",
--     block_out_from = "screencast",
-- })
--
-- The same field, and the same three values, on a layer-shell surface.
--
-- sweets.layer_rule({ namespace = "notifications", block_out_from = "screencast" })

-- Pinned windows

-- A pinned window stays on its monitor across every workspace - the answer for
-- a Picture-in-Picture video, a notes window, or a chat window. pin implies
-- floating, so size and position are the only other fields worth writing. It
-- is not the special workspace: nothing is dimmed and nothing else changes.
--
-- Only an ordinary floating window can be pinned. pin = true beside
-- floating = false, maximized or fullscreen in one rule is a config error, and
-- maximizing, fullscreening or tiling a pinned window later drops the pin.
--
-- sweets.window_rule({
--     title = "Picture-in-Picture",
--     pin = true,
--     size = { 480, 270 },
--     position = { anchor = "bottom-right", x = 32, y = 32 },
-- })

-- Layer rules

-- Match namespaces and layers. A bare namespace string matches exactly and
-- case-sensitively; it also takes the same pattern table window rules accept.
-- Appearance updates live. Opacity covers roots and regular subsurfaces.
-- Blur also requires sweets.blur({ enabled = true }).
-- Use `popups` to style owned XDG popups separately.
--
-- sweets.layer_rule({
--     namespace = { suffix = "-notifications" },
--     animation_distance = 60,
-- })
--
-- sweets.layer_rule({
--     namespace = "rofi",
--     layer = "overlay", -- "background", "bottom", "top", or "overlay"
--     opacity = 0.92,
--     blur = true,
--     blur_mode = "optimized",
--     -- Ignore transparent launcher pixels.
--     blur_ignore_alpha = 0.35,
-- })
-- sweets.layer_rule({
--     namespace = "swaync",
--     -- Opt one surface out of layer_open and layer_close. Others keep both.
--     animation = false,
-- })

-- sweets.layer_rule({
--     namespace = "sweetwall",
--     -- Override where this surface's slide comes from. "auto" derives the
--     -- edge from the anchor: a corner-anchored surface enters from the side,
--     -- and one anchored to all four edges or to nothing rises from below.
--     -- Naming an edge here changes one surface without fixing the direction
--     -- for every other.
--     animation_direction = "left",
-- })

-- sweets.layer_rule({
--     namespace = "mako",
--     -- Override how far this surface's slide travels. "auto" measures the
--     -- surface's own edge, so a launcher that must clear the screen and a
--     -- notification that should barely move can differ without either of
--     -- them changing the other. A number here is logical pixels.
--     animation_distance = 60,
-- })
-- sweets.layer_rule({
--     namespace = "waybar",
--     popups = {
--         opacity = 0.85,
--         blur = true,
--         blur_mode = "scene",
--         corner_radius = 12,
--     },
-- })

-- === Key bindings ===

-- Active defaults

-- Window state

sweets.bind("MOD+Shift+F", "toggle_maximize")
sweets.bind("MOD+M", "minimize")
sweets.bind("MOD+Shift+M", "restore_minimized")

-- Tell the focused window it is fullscreen without moving it: the window hides
-- its own chrome and keeps its slot, border and gaps. Useful for sharing a
-- browser presentation while your notes stay on screen beside it. MOD+F is
-- ordinary fullscreen. XWayland windows refuse, and not every client reacts.
-- sweets.bind("MOD+Ctrl+Shift+F", "toggle_windowed_fullscreen")

-- End the focused window's application when it will not close: SIGTERM, then
-- SIGKILL three seconds later. Its other windows close too. XWayland windows
-- refuse, because they all share one Xwayland process.
-- sweets.bind("MOD+Ctrl+Q", "force_close")

-- Recenter the focused floating window. Tiled windows are unaffected.
-- sweets.bind("MOD+C", "center_window")

-- Pin the focused floating window to its monitor: it then stays visible on
-- whichever workspace that monitor shows. Tiled, maximized and fullscreen
-- windows refuse; maximizing or tiling a pinned window drops the pin.
-- sweets.bind("MOD+P", "toggle_pin")

-- Change runtime stacking without rewriting the opening rule. A valid reload
-- clears this temporary override and restores the retained opening class.
-- sweets.bind("MOD+A", "toggle_above")
-- sweets.bind("MOD+Shift+A", "toggle_below")

-- Temporarily make the focused window fully opaque in every state. Press
-- again to restore its configured opacity; a valid reload also clears it.
-- sweets.bind("MOD+O", "toggle_opacity")

-- Give every ordinary window on the selected workspace one floating state.
-- If any is tiled they all float; press again to tile them. Pinned, minimized,
-- maximized and fullscreen windows are left alone.
-- sweets.bind("MOD+F", "toggle_all_floating")

-- Move and resize the focused floating window by layout.floating_step. A move
-- stays on the window's own output; move_output_* crosses to another monitor.
-- sweets.bind("MOD+Ctrl+Left", "move_floating_left")
-- sweets.bind("MOD+Ctrl+Right", "move_floating_right")
-- sweets.bind("MOD+Ctrl+Up", "move_floating_up")
-- sweets.bind("MOD+Ctrl+Down", "move_floating_down")
-- sweets.bind("MOD+Ctrl+equal", "resize_floating_grow")
-- sweets.bind("MOD+Ctrl+minus", "resize_floating_shrink")
-- sweets.bind("MOD+Ctrl+Shift+equal", "resize_floating_grow_vertical")
-- sweets.bind("MOD+Ctrl+Shift+minus", "resize_floating_shrink_vertical")

-- Focus and movement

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

-- Return to the window focused before this one. Pressing it again comes back.
-- sweets.bind("MOD+Tab", "focus_last")

-- Focus the window that has been asking for attention the longest.
-- sweets.bind("MOD+A", "focus_urgent")

-- Outputs and workspaces

-- Select adjacent outputs. Add Shift to move the focused window.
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

-- Cycle monitors instead of naming a direction. Worth binding from three
-- monitors up, where a direction runs out at the edge and these wrap.
-- sweets.bind("MOD+Ctrl+Tab", "focus_output_next")
-- sweets.bind("MOD+Ctrl+Shift+Tab", "focus_output_prev")
-- sweets.bind("MOD+Ctrl+Shift+N", "move_output_next")
-- sweets.bind("MOD+Ctrl+Shift+P", "move_output_prev")
-- sweets.bind("MOD+Alt+Tab", "workspace_swap_output_next")

-- Switch workspaces. Add Shift to move the focused window.
-- general.workspace_move_follow controls whether focus follows.
for number = 1, 9 do
    sweets.bind("MOD+" .. number, "workspace", number)
    sweets.bind("MOD+Shift+" .. number, "workspace_move", number)
end
sweets.bind("MOD+0", "workspace", 10)
sweets.bind("MOD+Shift+0", "workspace_move", 10)

-- Relative workspace navigation. The `focus_or_workspace_*` actions first use
-- ordinary directional focus, then cross to the previous or next workspace
-- only when no window or monitor is available in that direction.
-- sweets.bind("MOD+Ctrl+Right", "workspace_relative_next")
-- sweets.bind("MOD+Ctrl+Left", "workspace_relative_prev")
-- sweets.bind("MOD+Ctrl+Shift+Right", "workspace_move_relative_next")
-- sweets.bind("MOD+Ctrl+Shift+Left", "workspace_move_relative_prev")
-- sweets.bind("MOD+Alt+Left", "focus_or_workspace_left")
-- sweets.bind("MOD+Alt+Right", "focus_or_workspace_right")

-- Find the first empty workspace on this monitor, or move the focused window
-- there. A numbered workspace key can also start its first application.
-- sweets.bind("MOD+N", "workspace_empty")
-- sweets.bind("MOD+Shift+N", "workspace_move_empty")
-- sweets.bind("MOD+2", "workspace", 2, {
--     spawn = { "firefox" },
--     cooldown = 1000,
-- })

-- Temporarily change power on the selected output without removing it.
-- sweets.bind("MOD+Ctrl+P", "monitor_power", "toggle")

-- Toggle the special workspace or move the focused window into it. Both take an
-- optional name, so several separate scratchpads can be bound; omitting it
-- addresses the built-in "default" one. Only one is shown at a time, so
-- toggling a second hides the first.
sweets.bind("MOD+S", "special_toggle")
sweets.bind("MOD+Shift+S", "special_move")
-- sweets.bind("MOD+M", "special_toggle", "music")
-- sweets.bind("MOD+Shift+M", "special_move", "music")
-- Show an empty scratchpad and launch its first window. A cooldown bounds
-- repeated launches while a slow application is still starting.
-- sweets.bind("MOD+grave", "special_toggle", "notes", {
--     spawn = { "foot", "--app-id", "sweets-notes" },
--     cooldown = 1000,
-- })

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
sweets.bind("MOD+W", "cycle_layout")
sweets.bind("MOD+Shift+W", "cycle_layout_reverse")

-- Restore configured layout sizes and orientation.
sweets.bind("MOD+U", "reset_layout")
sweets.bind("MOD+Shift+U", "reset_all_layouts")

-- Temporarily adjust or hide gaps on the selected workspace. Omit the target
-- to adjust inner gaps; outer changes all four sides together.
-- sweets.bind("MOD+equal", "gaps_grow")
-- sweets.bind("MOD+minus", "gaps_shrink", "outer")
-- sweets.bind("MOD+G", "toggle_gaps")

-- Promote the focused window to the master slot, or demote it again.
-- sweets.bind("MOD+Shift+Return", "swap_with_master")

-- Add a window to the master area, or give one back to the stack.
-- sweets.bind("MOD+bracketright", "add_master")
-- sweets.bind("MOD+bracketleft", "remove_master")

-- Roll the whole stack by one instead of swapping two windows, leaving focus
-- where it is, and jump to the master slot or back to the stack.
-- sweets.bind("MOD+Shift+J", "rotate_next")
-- sweets.bind("MOD+Shift+K", "rotate_prev")
-- Swap the focused tile with the next or previous tiled-order neighbour.
-- On a scrolling workspace the whole column moves, wrapping at the ends.
-- sweets.bind("MOD+Alt+J", "move_next")
-- sweets.bind("MOD+Alt+K", "move_prev")
-- sweets.bind("MOD+Return", "focus_master")

-- Scrolling layout: stack a window into the neighbouring column or take it out,
-- move a whole column, and jump to either end of the strip
-- sweets.bind("MOD+Comma", "consume_or_expel_left")
-- sweets.bind("MOD+Period", "consume_or_expel_right")
-- sweets.bind("MOD+Ctrl+Shift+Left", "move_column_left")
-- sweets.bind("MOD+Ctrl+Shift+Right", "move_column_right")
-- sweets.bind("MOD+Home", "focus_column_first")
-- sweets.bind("MOD+End", "focus_column_last")
-- Scrolling layout: step through column_widths, fill the screen with one
-- column and back, or widen a column into the space the others leave
-- sweets.bind("MOD+Ctrl+R", "cycle_column_width")
-- sweets.bind("MOD+Ctrl+Shift+R", "cycle_column_width_reverse")
-- sweets.bind("MOD+Ctrl+F", "toggle_full_width")
-- sweets.bind("MOD+Ctrl+E", "expand_column")

-- Shortcut control

sweets.bind("MOD+Escape", "toggle_shortcuts_inhibit")

-- Commands and media

-- Media keys require these external tools:
--   volume/mute -> wpctl (PipeWire/WirePlumber); on PulseAudio use pactl instead
--   brightness  -> brightnessctl
--   playback    -> playerctl
-- Volume changes by 5% and is capped at 100%.
--
-- Set allow_inhibiting = false on a keyboard binding that should still run
-- while a focused VM, game, or remote client inhibits shortcuts. The client
-- does not receive that key. Example (uncomment only if desired):
-- sweets.bind("MOD+1", "workspace", 1, { allow_inhibiting = false })
--
-- The lock screen ignores every binding unless it sets allow_when_locked. Only
-- a single-key spawn may set it, so nothing here can be used to get past the
-- lock. Remove it from a key you would rather not have working while locked.
--
-- all_modes = true keeps a default-set binding active in named modes.
-- repeating = true runs a binding again while its key is held, at the
-- sweets.keyboard repeat_delay and repeat_rate. It is off unless set, and the
-- toggles below leave it off. cooldown is the smallest gap in milliseconds
-- between two runs of any binding, and description is a short label for it.
sweets.bind("XF86AudioRaiseVolume", "spawn", { "wpctl", "set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+", }, { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86AudioLowerVolume", "spawn", { "wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "5%-", }, { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86AudioMute", "spawn", { "wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioMicMute", "spawn", { "wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle", }, { all_modes = true, allow_when_locked = true })

-- Backlight brightness: step 5%.
sweets.bind("XF86MonBrightnessUp", "spawn", { "brightnessctl", "set", "5%+", }, { all_modes = true, allow_when_locked = true, repeating = true })
sweets.bind("XF86MonBrightnessDown", "spawn", { "brightnessctl", "set", "5%-", }, { all_modes = true, allow_when_locked = true, repeating = true })

-- Turn the touchpad off and on again. A reload restores the configured value.
sweets.bind("XF86TouchpadToggle", "toggle_input", "touchpad")

-- Some laptops send brightness from two devices at once - an ACPI video bus
-- and a vendor hotkey device - so one press runs the binding twice and the
-- level jumps 10%. `libinput debug-events` shows whether yours does.

-- Keyboard backlight, on laptops that expose one as an LED class.
-- sweets.bind("XF86KbdBrightnessUp", "spawn", { "brightnessctl", "-d", "*::kbd_backlight", "set", "10%+", }, { all_modes = true, allow_when_locked = true, repeating = true })
-- sweets.bind("XF86KbdBrightnessDown", "spawn", { "brightnessctl", "-d", "*::kbd_backlight", "set", "10%-", }, { all_modes = true, allow_when_locked = true, repeating = true })

-- The lock key, where the keyboard has one. Sweets has no lock action: the
-- session locker is yours, and this spawns it.
-- sweets.bind("XF86ScreenSaver", "spawn", { "veila", "lock" })

-- Airplane mode, where the keyboard has a radio key.
-- sweets.bind("XF86RFKill", "spawn", { "rfkill", "toggle", "all" })

-- The power key. This needs general.power_key = "compositor" above: without
-- it logind still powers the machine off, and the binding runs as well.
-- sweets.bind("XF86PowerOff", "spawn", { "veila", "lock" })

-- Media playback control.
sweets.bind("XF86AudioPlay", "spawn", { "playerctl", "play-pause", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioPause", "spawn", { "playerctl", "play-pause", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioNext", "spawn", { "playerctl", "next", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioPrev", "spawn", { "playerctl", "previous", }, { all_modes = true, allow_when_locked = true })
sweets.bind("XF86AudioStop", "spawn", { "playerctl", "stop", }, { all_modes = true, allow_when_locked = true })

-- Optional examples

-- Toggle back to the workspace this monitor showed before. Works whether or
-- not general.workspace_back_and_forth is enabled.
-- sweets.bind("MOD+Grave", "workspace_previous")

-- Select a layout directly.
-- sweets.bind("MOD+Ctrl+M", "layout", "monocle")

-- PulseAudio commands for systems without PipeWire:
--   pactl set-sink-volume @DEFAULT_SINK@ +5%
--   pactl set-sink-volume @DEFAULT_SINK@ -5%
--   pactl set-sink-mute @DEFAULT_SINK@ toggle
--   pactl set-source-mute @DEFAULT_SOURCE@ toggle

-- Sequences allow one second between keys.
-- Release MOD+B before pressing the final key.
-- sweets.bind("MOD+B f", "spawn", { "firefox" })
-- sweets.bind("MOD+B c", "spawn", { "chromium" })
-- sweets.bind("MOD+E", "spawn", { "foot", "nvim" })
-- sweets.bind("MOD+D", "spawn", { "fuzzel" })
-- sweets.bind("MOD+Alt+F", {
--     { "toggle_floating" },
--     { "center_window" },
-- }, { description = "Float and centre" })
--
-- Override emergency bindings with sweets.bind or remove them with unbind.
-- sweets.unbind("MOD+Space")

-- === Mouse and scroll bindings ===

-- MOD+left drag moves a window and MOD+right drag resizes it from the pressed
-- quadrant. Both are built in; declare them to swap the buttons, or unbind one
-- to remove that gesture entirely.
-- sweets.bind_mouse("MOD+BTN_LEFT", "move_window")
-- sweets.bind_mouse("MOD+BTN_RIGHT", "resize_window")
-- sweets.bind_mouse("MOD+Shift+BTN_RIGHT", "resize_window", "keep_aspect")
-- sweets.bind_mouse("MOD+BTN_MIDDLE", "close")

-- A bound button is swallowed, and acts on the window it was pressed over.
-- Buttons that are not bound reach the application normally.

-- Scroll bindings read discrete wheel notches; a touchpad is left alone.
-- cooldown is the smallest gap in milliseconds between two runs, and works on
-- mouse and key bindings too.
--
-- While a modifier that has any scroll binding is held, no scrolling under it
-- reaches the application, in any direction.
-- sweets.bind_scroll("MOD+ScrollDown", "focus_next", { cooldown = 150 })
-- sweets.bind_scroll("MOD+ScrollUp", "focus_prev", { cooldown = 150 })

-- === Touchpad swipe gestures ===

-- Gesture declarations append across installed and user configuration layers,
-- so every example stays commented in the installed file. Direction locks
-- after a short initial movement. An exact direction wins over an axis-wide
-- declaration with the same finger count and modifiers.
-- sweets.gesture({ fingers = 3, direction = "horizontal", action = "workspace" })
-- sweets.gesture({ fingers = 3, direction = "vertical", action = "scroll_strip" })
-- sweets.gesture({ fingers = 4, direction = "up", action = "special_toggle" })
-- sweets.gesture({
--     fingers = 4,
--     direction = "down",
--     action = "spawn",
--     command = { "fuzzel" },
-- })

-- `mods` accepts the same modifier names as key bindings. swipe_distance is
-- logical gesture units; cancel_ratio commits a workspace swipe or fires a
-- discrete action after that share; min_speed_to_force is units/ms at release.
-- `natural` makes a left/up swipe advance and moves a scrolling strip with the
-- fingers. None of these settings consumes a swipe without a declaration.
-- sweets.gestures({
--     swipe_distance = 300,
--     cancel_ratio = 0.5,
--     min_speed_to_force = 30,
--     natural = true,
-- })

-- === Hot corners ===

-- A physical pointer entering one of these output corners runs the action once.
-- Declarations append across configuration layers, so installed examples stay
-- commented. The size is in logical pixels; no corners are active by default.
-- sweets.hot_corner("top-left", "special_toggle", "notes")
-- sweets.hot_corner("bottom-right", "spawn", { "fuzzel" }, { size = 4 })
-- sweets.hot_corner("top-right", "workspace_relative_next", nil, {
--     monitor = "DP-1",
--     fullscreen = true,
-- })

-- === Binding modes ===

-- The emergency MOD+Shift+Q binding asks for a second press within three
-- seconds before ending the session. A different quit binding can opt out:
-- sweets.bind("MOD+Ctrl+Shift+Q", "quit", "now")

-- A mode is a named binding set that replaces the global one until you leave
-- it. Bare arrow keys resize here, and mean whatever they normally mean once
-- Escape returns you to "default".
-- sweets.mode("resize", function()
--     sweets.bind("Left", "resize_shrink")
--     sweets.bind("Right", "resize_grow")
--     sweets.bind("Up", "resize_grow_vertical")
--     sweets.bind("Down", "resize_shrink_vertical")
--     sweets.bind("Escape", "mode", "default")
-- end)
-- sweets.bind("MOD+R", "mode", "resize")

-- Every mode must declare a binding back to "default", and modes do not nest.
-- If your exit binding is still wrong, MOD+Shift+R reloads from inside any
-- mode, locking the screen leaves it, and so does:
--   sweets msg reset-binding-mode

-- The active mode is announced on every monitor. position is top_left,
-- top_center, top_right, bottom_left, bottom_center, or bottom_right; a top
-- position sits below the config-error bar when one is showing.
-- sweets.mode_indicator({
--     position = "top_center",
--     margin = 12,
--     background = "#1C1F26E6",
--     text = "#FFFFFF",
--     accent = "#7AA2F7",
--     font = "Monospace 10",
-- })

-- MOD+Shift+slash lists every binding in the active set, including a mode's.
-- The next key press, click, or scroll closes it. Bindings with a description
-- come first; `sweets msg binds` prints the whole list in a terminal.
-- sweets.bindings_overlay({
--     columns = 2,
--     background = "#1C1F26F2",
--     text = "#E6E9F0",
--     accent = "#7AA2F7",
--     font = "Monospace 10",
-- })

-- === Recent-windows switcher ===

-- Hold a modifier and step through your windows most recently used first.
-- The optional scope is "workspace", "monitor", or "all" (the default).
-- The selection commits when you let the modifier go, so a quick tap swaps
-- the two windows you were using in that scope.
-- sweets.bind("Alt+Tab", "recent_next", "workspace")
-- sweets.bind("Alt+Shift+Tab", "recent_previous", "workspace")
-- To walk only windows of the focused application, use a filter table.
-- sweets.bind("Alt+grave", "recent_next", { scope = "all", filter = "app_id" })
-- sweets.bind("Alt+Shift+grave", "recent_previous", { scope = "all", filter = "app_id" })
-- Escape cancels an open walk; Return commits its selection immediately.

-- debounce is how long a window must be focused before it counts as recently
-- used, so windows crossed on the way somewhere else stay out of the list;
-- typing or clicking in a window counts immediately. open_delay holds the
-- panel back, so a quick tap never flashes it on screen.
-- sweets.recent_windows({
--     debounce = 750,
--     open_delay = 150,
--     max_windows = 12,
--     icon_size = 32,
--     background = "#1C1F26F2",
--     text = "#E6E9F0",
--     secondary = "#989FB0",
--     selection = "#4C7DFF",
--     font = "Sans 11",
-- })
