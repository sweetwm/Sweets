#ifndef SWEETS_CONFIG_H
#define SWEETS_CONFIG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <xkbcommon/xkbcommon.h>

// Action a keybinding triggers; dispatched in input/keybindings.c (no Lua on
// the input path)
enum sweets_action {
	SWEETS_ACTION_NONE,
	SWEETS_ACTION_SPAWN,
	SWEETS_ACTION_CLOSE,
	SWEETS_ACTION_QUIT,
	SWEETS_ACTION_RELOAD,
	SWEETS_ACTION_FOCUS_NEXT,
	SWEETS_ACTION_FOCUS_PREV,
	SWEETS_ACTION_FOCUS_LEFT,
	SWEETS_ACTION_FOCUS_RIGHT,
	SWEETS_ACTION_FOCUS_UP,
	SWEETS_ACTION_FOCUS_DOWN,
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

// Where a newly mapped window lands in the layout order
enum sweets_new_window {
	SWEETS_NEW_WINDOW_MASTER, // becomes the master (dwm-style: default)
	SWEETS_NEW_WINDOW_STACK,  // appended to the stack: master stays put
				  // (xmonad-style)
};

struct sweets_monitor_config {
	char *name; // owned output name, e.g. "DP-4"

	bool has_position;
	int x;
	int y;

	bool has_mode;
	int width;
	int height;
	int refresh_mhz; // 0 lets the backend choose

	bool has_scale;
	float scale;
};

struct sweets_workspace_config {
	int index;	    // 0-based workspace index
	char *monitor_name; // owned output name
};

// Typed config. The Lua C API stays in src/config/; the rest only reads this
struct sweets_config {
	uint32_t mod_key; // expands the "MOD" token in binding specs
	int gap_inner;	  // spacing between tiled windows
	int gap_outer;	  // spacing between tiles and usable-area edges
	bool smart_gaps;  // remove outer gaps for one tiled window
	int master_percent;

	int border_width;	 // window border thickness in pixels (0 = off)
	float border_focused[4]; // RGBA of the focused window's border
	float border_unfocused[4]; // RGBA of unfocused windows' borders

	bool pointer_follow_focus;
	bool pointer_follow_workspace;
	bool pointer_follow_new_window;
	bool pointer_hide_when_following;

	enum sweets_new_window new_window; // placement of newly mapped windows

	struct sweets_keybinding *bindings;
	size_t binding_count;
	size_t binding_capacity;

	struct sweets_monitor_config *monitors;
	size_t monitor_count;
	size_t monitor_capacity;

	struct sweets_workspace_config *workspaces;
	size_t workspace_count;
	size_t workspace_capacity;
};

// Built-in defaults, used on first run and whenever a load fails.
struct sweets_config *sweets_config_default(void);

// Load from `path` (NULL = default XDG location). A missing file returns the
// defaults; NULL is returned only on a parse error (logged), keeping the old
struct sweets_config *sweets_config_load(const char *path);

void sweets_config_destroy(struct sweets_config *config);

// Append a binding (takes ownership of spawn_command). False on alloc failure
bool sweets_config_add_binding(
	struct sweets_config *config, struct sweets_keybinding binding);

bool sweets_config_add_monitor(
	struct sweets_config *config, struct sweets_monitor_config monitor);

const struct sweets_monitor_config *sweets_config_find_monitor(
	const struct sweets_config *config, const char *name);

bool sweets_config_add_workspace(
	struct sweets_config *config, struct sweets_workspace_config workspace);

const char *sweets_config_workspace_monitor(
	const struct sweets_config *config, int index);

#endif
