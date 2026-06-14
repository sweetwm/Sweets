#ifndef SWEETS_CONFIG_H
#define SWEETS_CONFIG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

// Compositor action a keybinding can trigger. The Lua layer maps action names
// to these; dispatch lives in input/keybindings.c so Lua never runs on the
// input path
enum sweets_action {
	SWEETS_ACTION_NONE,
	SWEETS_ACTION_SPAWN,
	SWEETS_ACTION_CLOSE,
	SWEETS_ACTION_QUIT,
	SWEETS_ACTION_RELOAD,
	SWEETS_ACTION_FOCUS_NEXT,
	SWEETS_ACTION_FOCUS_PREV,
	SWEETS_ACTION_TOGGLE_FLOATING,
	SWEETS_ACTION_WORKSPACE_SWITCH,
	SWEETS_ACTION_WORKSPACE_MOVE,
};

struct sweets_keybinding {
	uint32_t modifiers; // wlr modifier mask
	xkb_keysym_t keysym;
	enum sweets_action action;
	char *spawn_command; // owned; SPAWN only
	int arg;	     // 0-based workspace index for switch/move
};

// Typed configuration. The Lua C API is confined to src/config/; the rest of
// the compositor only reads this struct.
struct sweets_config {
	uint32_t mod_key; // expands the "MOD" token in binding specs
	int gaps;
	int master_percent;

	int border_width;	 // window border thickness in pixels (0 = off)
	float border_focused[4]; // RGBA of the focused window's border
	float border_unfocused[4]; // RGBA of unfocused windows' borders

	struct sweets_keybinding *bindings;
	size_t binding_count;
	size_t binding_capacity;
};

// Built-in defaults, used on first run and whenever a load fails.
struct sweets_config *sweets_config_default(void);

// Load from `path` (NULL resolves the default XDG location). A missing file is
// not an error: it returns the defaults. Returns NULL only on a Lua/parse
// error, after logging it, so the caller can keep the previous config.
struct sweets_config *sweets_config_load(const char *path);

void sweets_config_destroy(struct sweets_config *config);

// Append a binding (takes ownership of spawn_command). False on allocation
// failure. Exposed for the default-binding builder and the Lua layer.
bool sweets_config_add_binding(
	struct sweets_config *config, struct sweets_keybinding binding);

#endif
