#include <lauxlib.h>
#include <lua.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/common.h"
#include "config/schema/lua_sections.h"
#include "workspace/workspace.h"

static void check_string(lua_State *lua, const char *field) {
	lua_getfield(lua, 1, field);
	if (!lua_isnil(lua, -1)) {
		if (lua_type(lua, -1) != LUA_TSTRING) {
			luaL_error(lua, "%s must be a string", field);
		}
		if (lua_tostring(lua, -1)[0] == '\0') {
			luaL_error(lua, "%s cannot be empty", field);
		}
	}
	lua_pop(lua, 1);
}

static char *dup_string(lua_State *lua, const char *field, bool *oom) {
	lua_getfield(lua, 1, field);
	char *copy = NULL;
	if (!lua_isnil(lua, -1)) {
		copy = strdup(lua_tostring(lua, -1));
		if (copy == NULL) {
			*oom = true;
		}
	}
	lua_pop(lua, 1);
	return copy;
}

static void read_optional_bool(
	lua_State *lua, const char *field, bool *has, bool *value) {
	lua_getfield(lua, 1, field);
	if (!lua_isnil(lua, -1)) {
		if (!lua_isboolean(lua, -1)) {
			luaL_error(lua, "%s must be a boolean", field);
		}
		*has = true;
		*value = lua_toboolean(lua, -1);
	}
	lua_pop(lua, 1);
}

static enum sweets_rule_backend read_backend(lua_State *lua) {
	enum sweets_rule_backend backend = SWEETS_RULE_ANY;
	lua_getfield(lua, 1, "backend");
	if (!lua_isnil(lua, -1)) {
		const char *value = luaL_checkstring(lua, -1);
		if (strcmp(value, "xdg") == 0) {
			backend = SWEETS_RULE_XDG;
		} else if (strcmp(value, "xwayland") == 0) {
			backend = SWEETS_RULE_XWAYLAND;
		} else {
			luaL_error(lua, "backend must be xdg or xwayland");
		}
	}
	lua_pop(lua, 1);
	return backend;
}

static void read_workspace(lua_State *lua, bool *has, int *value) {
	lua_getfield(lua, 1, "workspace");
	if (!lua_isnil(lua, -1)) {
		lua_Integer n = luaL_checkinteger(lua, -1);
		if (n < 1 || n > SWEETS_WORKSPACE_COUNT) {
			luaL_error(lua, "workspace must be between 1 and %d",
				SWEETS_WORKSPACE_COUNT);
		}
		*has = true;
		*value = (int)n - 1;
	}
	lua_pop(lua, 1);
}

// size = { width, height }; a value > 1 is pixels, 0 < v <= 1 is a fraction of
// the output. Mirrors monitor's mode = { w, h } table shape
static void read_size(lua_State *lua, bool *has, double *w, double *h) {
	lua_getfield(lua, 1, "size");
	if (lua_isnil(lua, -1)) {
		lua_pop(lua, 1);
		return;
	}
	if (lua_type(lua, -1) != LUA_TTABLE) {
		luaL_error(lua, "size must be a table");
	}
	lua_rawgeti(lua, -1, 1);
	lua_rawgeti(lua, -2, 2);
	double width = sweets_schema_check_finite_number(lua, -2, "size width");
	double height =
		sweets_schema_check_finite_number(lua, -1, "size height");
	lua_pop(lua, 2);
	if (width <= 0 || width > SWEETS_MAX_MODE_SIZE || height <= 0 ||
		height > SWEETS_MAX_MODE_SIZE) {
		luaL_error(lua,
			"size values must be > 0 and <= %d (<= 1 is a "
			"fraction)",
			SWEETS_MAX_MODE_SIZE);
	}
	*has = true;
	*w = (double)width;
	*h = (double)height;
	lua_pop(lua, 1);
}

static const struct {
	const char *name;
	enum sweets_window_anchor anchor;
} anchor_names[] = {
	{"center", SWEETS_ANCHOR_CENTER},
	{"top-left", SWEETS_ANCHOR_TOP_LEFT},
	{"top", SWEETS_ANCHOR_TOP},
	{"top-right", SWEETS_ANCHOR_TOP_RIGHT},
	{"left", SWEETS_ANCHOR_LEFT},
	{"right", SWEETS_ANCHOR_RIGHT},
	{"bottom-left", SWEETS_ANCHOR_BOTTOM_LEFT},
	{"bottom", SWEETS_ANCHOR_BOTTOM},
	{"bottom-right", SWEETS_ANCHOR_BOTTOM_RIGHT},
};

static void read_position_anchor(
	lua_State *lua, struct sweets_view_rule *rule, const char *value) {
	for (size_t i = 0; i < sizeof(anchor_names) / sizeof(anchor_names[0]);
		i++) {
		if (strcmp(value, anchor_names[i].name) == 0) {
			rule->has_anchor = true;
			rule->anchor = anchor_names[i].anchor;
			return;
		}
	}
	luaL_error(lua, "position '%s' is not a valid anchor", value);
}

static void read_position_coords(
	lua_State *lua, struct sweets_view_rule *rule) {
	lua_rawgeti(lua, -1, 1);
	lua_rawgeti(lua, -2, 2);
	double x = sweets_schema_check_finite_number(lua, -2, "position x");
	double y = sweets_schema_check_finite_number(lua, -1, "position y");
	lua_pop(lua, 2);
	if (x < 0 || x > SWEETS_MAX_MODE_SIZE || y < 0 ||
		y > SWEETS_MAX_MODE_SIZE) {
		luaL_error(lua,
			"position coords must be >= 0 and <= %d (<= 1 is a "
			"fraction)",
			SWEETS_MAX_MODE_SIZE);
	}
	rule->has_coords = true;
	rule->coords_x = x;
	rule->coords_y = y;
}

// position is either an anchor string ("top-right") or { x, y } coordinates
static void read_position(lua_State *lua, struct sweets_view_rule *rule) {
	lua_getfield(lua, 1, "position");
	if (lua_isnil(lua, -1)) {
		lua_pop(lua, 1);
		return;
	}
	int type = lua_type(lua, -1);
	if (type == LUA_TSTRING) {
		read_position_anchor(lua, rule, lua_tostring(lua, -1));
	} else if (type == LUA_TTABLE) {
		read_position_coords(lua, rule);
	} else {
		luaL_error(lua,
			"position must be an anchor string or { x, y } table");
	}
	lua_pop(lua, 1);
}

int sweets_lua_rule(lua_State *lua) {
	luaL_checktype(lua, 1, LUA_TTABLE);
	struct sweets_view_rule rule = {
		.backend = SWEETS_RULE_ANY, .workspace = -1};
	rule.backend = read_backend(lua);
	read_workspace(lua, &rule.has_workspace, &rule.workspace);
	read_optional_bool(lua, "floating", &rule.has_floating, &rule.floating);
	read_optional_bool(lua, "focus", &rule.has_focus, &rule.focus);
	read_size(lua, &rule.has_size, &rule.width, &rule.height);
	read_position(lua, &rule);
	read_optional_bool(
		lua, "maximized", &rule.has_maximized, &rule.maximized);
	read_optional_bool(
		lua, "fullscreen", &rule.has_fullscreen, &rule.fullscreen);
	if (rule.maximized && rule.fullscreen) {
		luaL_error(lua, "maximized and fullscreen cannot both be true");
	}
	check_string(lua, "app_id");
	check_string(lua, "title");
	check_string(lua, "monitor");

	bool oom = false;
	rule.app_id = dup_string(lua, "app_id", &oom);
	rule.title = dup_string(lua, "title", &oom);
	rule.monitor = dup_string(lua, "monitor", &oom);
	if (oom) {
		free(rule.app_id);
		free(rule.title);
		free(rule.monitor);
		return luaL_error(lua, "out of memory setting rule string");
	}
	if (rule.app_id == NULL && rule.title == NULL &&
		rule.backend == SWEETS_RULE_ANY) {
		free(rule.app_id);
		free(rule.title);
		free(rule.monitor);
		return luaL_error(lua, "rule needs app_id, title, or backend");
	}
	if (!sweets_config_add_view_rule(sweets_schema_config(lua), rule)) {
		free(rule.app_id);
		free(rule.title);
		free(rule.monitor);
		return luaL_error(lua, "out of memory adding rule");
	}
	return 0;
}
