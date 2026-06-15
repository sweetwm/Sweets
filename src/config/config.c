#include <lauxlib.h>
#include <limits.h>
#include <lua.h>
#include <lualib.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon-keysyms.h>

#include "sweets/config.h"
#include "sweets/config_binding.h"
#include "sweets/workspace.h"

#define SWEETS_DEFAULT_GAPS 8
#define SWEETS_DEFAULT_MASTER 50
#define SWEETS_DEFAULT_BORDER 2
#define SWEETS_MAX_BORDER 64

static const float default_border_focused[4] = {0.761f, 0.478f, 1.0f, 1.0f};
static const float default_border_unfocused[4] = {0.20f, 0.20f, 0.22f, 1.0f};

static struct sweets_config *config_new(void) {
	struct sweets_config *config = calloc(1, sizeof(*config));
	if (config == NULL) {
		return NULL;
	}
	config->mod_key = WLR_MODIFIER_LOGO;
	config->gaps = SWEETS_DEFAULT_GAPS;
	config->master_percent = SWEETS_DEFAULT_MASTER;
	config->border_width = SWEETS_DEFAULT_BORDER;
	memcpy(config->border_focused, default_border_focused,
		sizeof(config->border_focused));
	memcpy(config->border_unfocused, default_border_unfocused,
		sizeof(config->border_unfocused));
	config->new_window = SWEETS_NEW_WINDOW_MASTER;
	return config;
}

static int hex_nibble(char c) {
	if (c >= '0' && c <= '9') {
		return c - '0';
	}
	if (c >= 'a' && c <= 'f') {
		return c - 'a' + 10;
	}
	if (c >= 'A' && c <= 'F') {
		return c - 'A' + 10;
	}
	return -1;
}

static bool parse_color(const char *hex, float out[4]) {
	if (hex == NULL) {
		return false;
	}
	if (hex[0] == '#') {
		hex++;
	}
	size_t len = strlen(hex);
	if (len != 6 && len != 8) {
		return false;
	}
	unsigned int channels[4] = {0, 0, 0, 255};
	for (size_t i = 0; i < len; i += 2) {
		int hi = hex_nibble(hex[i]);
		int lo = hex_nibble(hex[i + 1]);
		if (hi < 0 || lo < 0) {
			return false;
		}
		channels[i / 2] = (unsigned int)(hi * 16 + lo);
	}
	for (int i = 0; i < 4; i++) {
		out[i] = (float)channels[i] / 255.0f;
	}
	return true;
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

// The built-in bindings, also used when a config file defines none.
static bool add_default_bindings(struct sweets_config *config) {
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
		!add_simple(
			config, mod, XKB_KEY_j, SWEETS_ACTION_FOCUS_NEXT, 0) ||
		!add_simple(
			config, mod, XKB_KEY_k, SWEETS_ACTION_FOCUS_PREV, 0) ||
		!add_simple(
			config, mod, XKB_KEY_h, SWEETS_ACTION_FOCUS_LEFT, 0) ||
		!add_simple(
			config, mod, XKB_KEY_l, SWEETS_ACTION_FOCUS_RIGHT, 0) ||
		!add_simple(config, mod, XKB_KEY_Left, SWEETS_ACTION_FOCUS_LEFT,
			0) ||
		!add_simple(config, mod, XKB_KEY_Right,
			SWEETS_ACTION_FOCUS_RIGHT, 0) ||
		!add_simple(
			config, mod, XKB_KEY_Up, SWEETS_ACTION_FOCUS_UP, 0) ||
		!add_simple(config, mod, XKB_KEY_Down, SWEETS_ACTION_FOCUS_DOWN,
			0) ||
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

static void validate_fields(lua_State *lua, int index, const char *section,
	const char *const allowed[]) {
	index = lua_absindex(lua, index);
	lua_pushnil(lua);
	while (lua_next(lua, index) != 0) {
		if (lua_type(lua, -2) != LUA_TSTRING) {
			luaL_error(
				lua, "%s fields must use string keys", section);
		}
		const char *key = lua_tostring(lua, -2);
		bool known = false;
		for (size_t i = 0; allowed[i] != NULL; i++) {
			if (strcmp(key, allowed[i]) == 0) {
				known = true;
				break;
			}
		}
		if (!known) {
			luaL_error(lua, "unknown %s field '%s'", section, key);
		}
		lua_pop(lua, 1);
	}
}

static bool get_optional_integer(
	lua_State *lua, int index, const char *field, int *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (!lua_isinteger(lua, -1)) {
		luaL_error(lua, "%s must be an integer", field);
	}
	lua_Integer integer = lua_tointeger(lua, -1);
	if (integer < INT_MIN || integer > INT_MAX) {
		luaL_error(lua, "%s is out of range", field);
	}
	*value = (int)integer;
	lua_pop(lua, 1);
	return true;
}

static const char *get_optional_string(
	lua_State *lua, int index, const char *field) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return NULL;
	}
	if (type != LUA_TSTRING) {
		luaL_error(lua, "%s must be a string", field);
	}
	const char *value = lua_tostring(lua, -1);
	lua_pop(lua, 1);
	return value;
}

// sweets.general{ mod_key = "SUPER" }
static int l_general(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"mod_key", NULL};
	validate_fields(lua, 1, "general", allowed);

	const char *mod_key = get_optional_string(lua, 1, "mod_key");
	if (mod_key != NULL) {
		uint32_t mod = sweets_modifier_from_name(mod_key);
		if (mod == 0) {
			return luaL_error(lua, "unknown mod_key");
		}
		config->mod_key = mod;
	}
	return 0;
}

// sweets.layout{ gaps = 8, master = 50, new_window = "master" }
static int l_layout(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"gaps", "master", "new_window", NULL};
	validate_fields(lua, 1, "layout", allowed);

	int gaps;
	if (get_optional_integer(lua, 1, "gaps", &gaps)) {
		if (gaps < 0) {
			return luaL_error(lua, "gaps must be at least 0");
		}
		config->gaps = gaps;
	}
	int master;
	if (get_optional_integer(lua, 1, "master", &master)) {
		if (master < 1 || master > 99) {
			return luaL_error(
				lua, "master must be between 1 and 99");
		}
		config->master_percent = master;
	}
	const char *placement = get_optional_string(lua, 1, "new_window");
	if (placement != NULL) {
		if (strcasecmp(placement, "master") == 0) {
			config->new_window = SWEETS_NEW_WINDOW_MASTER;
		} else if (strcasecmp(placement, "stack") == 0) {
			config->new_window = SWEETS_NEW_WINDOW_STACK;
		} else {
			return luaL_error(lua,
				"invalid new_window (use \"master\" or "
				"\"stack\")");
		}
	}
	return 0;
}

// sweets.border{ width = 2, focused = "#C27AFF", unfocused = "#333338" }
static int l_border(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"width", "focused", "unfocused", NULL};
	validate_fields(lua, 1, "border", allowed);

	int width;
	if (get_optional_integer(lua, 1, "width", &width)) {
		if (width < 0 || width > SWEETS_MAX_BORDER) {
			return luaL_error(lua,
				"border width must be between 0 and %d",
				SWEETS_MAX_BORDER);
		}
		config->border_width = width;
	}
	const char *focused = get_optional_string(lua, 1, "focused");
	if (focused != NULL && !parse_color(focused, config->border_focused)) {
		return luaL_error(lua, "invalid focused border color");
	}
	const char *unfocused = get_optional_string(lua, 1, "unfocused");
	if (unfocused != NULL &&
		!parse_color(unfocused, config->border_unfocused)) {
		return luaL_error(lua, "invalid unfocused border color");
	}
	return 0;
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
		{"general", l_general},
		{"layout", l_layout},
		{"border", l_border},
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
	if (config != NULL && !add_default_bindings(config)) {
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

	// A config that sets no bindings still needs a way to act.
	if (config->binding_count == 0) {
		if (!add_default_bindings(config)) {
			sweets_config_destroy(config);
			return NULL;
		}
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
	free(config->bindings);
	free(config);
}
