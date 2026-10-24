-- Sweets configuration
--
-- Sweets loads the installed defaults first, then this file. Add only the
-- settings you want to change. Everything you leave out keeps its default,
-- including defaults changed by later Sweets updates
--
-- Saving this file reloads it. Check it with `sweets --check-config`.
--
-- Undeclared variables are errors. Use true/false, quote strings, and declare
-- variables before use
--
-- You can split your config into files under the same config root.
-- Includes use paths relative to the current file and reload automatically:
--
--   sweets.include("rules.lua")
--   sweets.include("parts/monitors.lua")
--
-- Examples. Remove the leading "-- " from a block to use it

-- sweets.general({
--     mod_key = "SUPER",
-- })

-- sweets.gaps({
--     inner = 12,
--     outer = 12,
-- })

-- sweets.bind("MOD+D", "spawn", { "fuzzel" })


-- Enable the private rootless XWayland server for X11 apps.
-- Requires Xwayland 24.1.0+; changing enabled needs a restart.
-- sweets.xwayland({
--     enabled = false,
--     primary_output = "DP-2", -- Reloads live; false clears the preference.
-- })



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

-- Floating mouse resize modes: horizontal, vertical, or directional.
-- Directional mode picks a side or corner from the pointer's starting position.
-- sweets.bind_mouse("MOD+BTN_RIGHT", "resize_window", { mode = "directional" })
-- sweets.bind_mouse("MOD+Shift+BTN_RIGHT", "resize_window", { mode = "horizontal" })
-- sweets.bind_mouse("MOD+Ctrl+BTN_RIGHT", "resize_window", { mode = "vertical" })
