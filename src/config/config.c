#include <lauxlib.h>
#include <lua.h>
#include <lualib.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "config/binding.h"
#include "config/config.h"
#include "workspace/workspace.h"

#include "config/lua_sections.h"

#define SWEETS_DEFAULT_GAP_INNER 8
#define SWEETS_DEFAULT_GAP_OUTER 8
#define SWEETS_DEFAULT_MASTER 50
#define SWEETS_DEFAULT_BORDER 2
#define SWEETS_DEFAULT_REORDER_RATIO 0.1f

static const float default_border_focused[4] = {0.761f, 0.478f, 1.0f, 1.0f};
static const float default_border_unfocused[4] = {0.20f, 0.20f, 0.22f, 1.0f};

// #12121c
static const float default_background[4] = {
	0.070588f, 0.070588f, 0.109804f, 1.0f};

static struct sweets_config *config_new(void) {
	struct sweets_config *config = calloc(1, sizeof(*config));
	if (config == NULL) {
		return NULL;
	}
	config->mod_key = WLR_MODIFIER_LOGO;
	config->gap_inner = SWEETS_DEFAULT_GAP_INNER;
	config->gap_outer = SWEETS_DEFAULT_GAP_OUTER;
	config->smart_gaps = false;
	config->master_percent = SWEETS_DEFAULT_MASTER;
	config->reorder_ratio = SWEETS_DEFAULT_REORDER_RATIO;
	config->border_width = SWEETS_DEFAULT_BORDER;
	memcpy(config->border_focused, default_border_focused,
		sizeof(config->border_focused));
	memcpy(config->border_unfocused, default_border_unfocused,
		sizeof(config->border_unfocused));
	memcpy(config->background, default_background,
		sizeof(config->background));
	config->pointer_follow_focus = true;
	config->pointer_follow_workspace = true;
	config->pointer_follow_new_window = true;
	config->pointer_hide_when_following = false;
	config->focus_cross_monitor = true;
	config->move_cross_monitor = true;
	config->drag_center_cursor = true;
	config->new_window = SWEETS_NEW_WINDOW_MASTER;
	config->workspace_mode = SWEETS_WORKSPACE_SHARED;
	config->workspace_move_follow = false;
	return config;
}

bool sweets_config_add_binding(
	struct sweets_config *config, struct sweets_keybinding binding) {
	if (config->binding_count == config->binding_capacity) {
		size_t cap = config->binding_capacity
				     ? config->binding_capacity * 2
				     : 16;
		struct sweets_keybinding *grown =
			realloc(config->bindings, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->bindings = grown;
		config->binding_capacity = cap;
	}
	config->bindings[config->binding_count++] = binding;
	return true;
}

static bool add_binding(
	struct sweets_config *config, struct sweets_keybinding binding) {
	if (!sweets_config_add_binding(config, binding)) {
		free(binding.spawn_command);
		return false;
	}
	return true;
}

static bool add_simple(struct sweets_config *config, uint32_t mods,
	xkb_keysym_t sym, enum sweets_action action, int arg) {
	struct sweets_keybinding binding = {
		.modifiers = mods,
		.keysym = sym,
		.action = action,
		.arg = arg,
	};
	return add_binding(config, binding);
}

static bool binding_exists(
	const struct sweets_config *config, uint32_t mods, xkb_keysym_t sym) {
	for (size_t i = 0; i < config->binding_count; i++) {
		if (config->bindings[i].modifiers == mods &&
			config->bindings[i].keysym == sym) {
			return true;
		}
	}
	return false;
}

// Add a built-in binding
static bool add_builtin(struct sweets_config *config, uint32_t mods,
	xkb_keysym_t sym, enum sweets_action action) {
	if (binding_exists(config, mods, sym)) {
		return true;
	}
	return add_simple(config, mods, sym, action, 0);
}

// Directional focus and window movement
static bool add_directional_bindings(struct sweets_config *config) {
	uint32_t mod = config->mod_key;
	uint32_t shift = mod | WLR_MODIFIER_SHIFT;
	return add_builtin(config, mod, XKB_KEY_j, SWEETS_ACTION_FOCUS_NEXT) &&
	       add_builtin(config, mod, XKB_KEY_k, SWEETS_ACTION_FOCUS_PREV) &&
	       add_builtin(config, mod, XKB_KEY_h, SWEETS_ACTION_FOCUS_LEFT) &&
	       add_builtin(config, mod, XKB_KEY_l, SWEETS_ACTION_FOCUS_RIGHT) &&
	       add_builtin(
		       config, mod, XKB_KEY_Left, SWEETS_ACTION_FOCUS_LEFT) &&
	       add_builtin(
		       config, mod, XKB_KEY_Right, SWEETS_ACTION_FOCUS_RIGHT) &&
	       add_builtin(config, mod, XKB_KEY_Up, SWEETS_ACTION_FOCUS_UP) &&
	       add_builtin(
		       config, mod, XKB_KEY_Down, SWEETS_ACTION_FOCUS_DOWN) &&
	       add_builtin(config, shift, XKB_KEY_h, SWEETS_ACTION_MOVE_LEFT) &&
	       add_builtin(
		       config, shift, XKB_KEY_l, SWEETS_ACTION_MOVE_RIGHT) &&
	       add_builtin(config, shift, XKB_KEY_k, SWEETS_ACTION_MOVE_UP) &&
	       add_builtin(config, shift, XKB_KEY_j, SWEETS_ACTION_MOVE_DOWN) &&
	       add_builtin(
		       config, shift, XKB_KEY_Left, SWEETS_ACTION_MOVE_LEFT) &&
	       add_builtin(config, shift, XKB_KEY_Right,
		       SWEETS_ACTION_MOVE_RIGHT) &&
	       add_builtin(config, shift, XKB_KEY_Up, SWEETS_ACTION_MOVE_UP) &&
	       add_builtin(
		       config, shift, XKB_KEY_Down, SWEETS_ACTION_MOVE_DOWN);
}

// Fallback bindings used only when a config file defines none
static bool add_fallback_bindings(struct sweets_config *config) {
	uint32_t mod = config->mod_key;
	char *spawn_command = strdup("foot");
	if (spawn_command == NULL) {
		return false;
	}
	struct sweets_keybinding spawn = {
		.modifiers = mod,
		.keysym = XKB_KEY_Return,
		.action = SWEETS_ACTION_SPAWN,
		.spawn_command = spawn_command,
	};
	if (!add_binding(config, spawn)) {
		return false;
	}

	if (!add_simple(config, mod, XKB_KEY_q, SWEETS_ACTION_CLOSE, 0) ||
		!add_simple(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_q,
			SWEETS_ACTION_QUIT, 0) ||
		!add_simple(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_r,
			SWEETS_ACTION_RELOAD, 0) ||
		!add_simple(config, mod, XKB_KEY_space,
			SWEETS_ACTION_TOGGLE_FLOATING, 0)) {
		return false;
	}
	for (int i = 0; i < 9; i++) {
		xkb_keysym_t sym = XKB_KEY_1 + i;
		if (!add_simple(config, mod, sym,
			    SWEETS_ACTION_WORKSPACE_SWITCH, i) ||
			!add_simple(config, mod | WLR_MODIFIER_SHIFT, sym,
				SWEETS_ACTION_WORKSPACE_MOVE, i)) {
			return false;
		}
	}
	// MOD+0 is workspace 10
	if (!add_simple(config, mod, XKB_KEY_0, SWEETS_ACTION_WORKSPACE_SWITCH,
		    SWEETS_WORKSPACE_COUNT - 1) ||
		!add_simple(config, mod | WLR_MODIFIER_SHIFT, XKB_KEY_0,
			SWEETS_ACTION_WORKSPACE_MOVE,
			SWEETS_WORKSPACE_COUNT - 1)) {
		return false;
	}
	return true;
}

static struct sweets_config *upvalue_config(lua_State *lua) {
	return lua_touserdata(lua, lua_upvalueindex(1));
}

// sweets.bind("MOD+Return", "spawn", "foot")
static int l_bind(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	const char *spec = luaL_checkstring(lua, 1);
	const char *action_name = luaL_checkstring(lua, 2);

	enum sweets_action action = sweets_action_from_name(action_name);
	if (action == SWEETS_ACTION_NONE) {
		return luaL_error(lua, "unknown action '%s'", action_name);
	}

	struct sweets_keybinding binding = {.action = action};
	if (!sweets_binding_parse(spec, config->mod_key, &binding.modifiers,
		    &binding.keysym)) {
		return luaL_error(lua, "invalid binding '%s'", spec);
	}

	if (action == SWEETS_ACTION_SPAWN) {
		binding.spawn_command = strdup(luaL_checkstring(lua, 3));
		if (binding.spawn_command == NULL) {
			return luaL_error(lua, "out of memory adding binding");
		}
	} else if (action == SWEETS_ACTION_WORKSPACE_SWITCH ||
		   action == SWEETS_ACTION_WORKSPACE_MOVE) {
		binding.arg = (int)luaL_checkinteger(lua, 3) - 1;
	}

	if (!add_binding(config, binding)) {
		return luaL_error(lua, "out of memory adding binding");
	}
	return 0;
}

static void register_api(lua_State *lua, struct sweets_config *config) {
	lua_newtable(lua);
	const luaL_Reg fns[] = {
		{"general", sweets_lua_general},
		{"layout", sweets_lua_layout},
		{"gaps", sweets_lua_gaps},
		{"border", sweets_lua_border},
		{"pointer", sweets_lua_pointer},
		{"monitor", sweets_lua_monitor},
		{"workspace", sweets_lua_workspace},
		{"bind", l_bind},
		{NULL, NULL},
	};
	for (const luaL_Reg *fn = fns; fn->name != NULL; fn++) {
		lua_pushlightuserdata(lua, config);
		lua_pushcclosure(lua, fn->func, 1);
		lua_setfield(lua, -2, fn->name);
	}
	lua_setglobal(lua, "sweets");
}

static bool default_path(char *buf, size_t len) {
	const char *xdg = getenv("XDG_CONFIG_HOME");
	if (xdg != NULL && xdg[0] != '\0') {
		snprintf(buf, len, "%s/sweets/sweets.lua", xdg);
		return true;
	}
	const char *home = getenv("HOME");
	if (home != NULL && home[0] != '\0') {
		snprintf(buf, len, "%s/.config/sweets/sweets.lua", home);
		return true;
	}
	return false;
}

struct sweets_config *sweets_config_default(void) {
	struct sweets_config *config = config_new();
	if (config != NULL && (!add_fallback_bindings(config) ||
				      !add_directional_bindings(config))) {
		sweets_config_destroy(config);
		return NULL;
	}
	return config;
}

struct sweets_config *sweets_config_load(const char *path) {
	char buf[PATH_MAX];
	if (path == NULL) {
		if (!default_path(buf, sizeof(buf))) {
			wlr_log(WLR_INFO, "no HOME/XDG_CONFIG_HOME; defaults");
			return sweets_config_default();
		}
		path = buf;
	}
	if (access(path, R_OK) != 0) {
		wlr_log(WLR_INFO, "no config at %s; using defaults", path);
		return sweets_config_default();
	}

	struct sweets_config *config = config_new();
	if (config == NULL) {
		return NULL;
	}
	lua_State *lua = luaL_newstate();
	if (lua == NULL) {
		sweets_config_destroy(config);
		return NULL;
	}
	luaL_openlibs(lua);
	register_api(lua, config);

	if (luaL_dofile(lua, path) != LUA_OK) {
		wlr_log(WLR_ERROR, "config error: %s", lua_tostring(lua, -1));
		lua_close(lua);
		sweets_config_destroy(config);
		return NULL;
	}
	lua_close(lua);

	// Config without bindings still needs a baseline set to act with
	if (config->binding_count == 0 && !add_fallback_bindings(config)) {
		sweets_config_destroy(config);
		return NULL;
	}
	// Directional focus/move are universal: always active, overridable per
	// key
	if (!add_directional_bindings(config)) {
		sweets_config_destroy(config);
		return NULL;
	}
	wlr_log(WLR_INFO, "loaded config from %s", path);
	return config;
}

void sweets_config_destroy(struct sweets_config *config) {
	if (config == NULL) {
		return;
	}
	for (size_t i = 0; i < config->binding_count; i++) {
		free(config->bindings[i].spawn_command);
	}
	for (size_t i = 0; i < config->monitor_count; i++) {
		free(config->monitors[i].name);
	}
	for (size_t i = 0; i < config->workspace_count; i++) {
		free(config->workspaces[i].monitor_name);
	}
	free(config->bindings);
	free(config->monitors);
	free(config->workspaces);
	free(config);
}
