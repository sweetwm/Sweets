#include <ctype.h>
#include <errno.h>
#include <lauxlib.h>
#include <limits.h>
#include <lua.h>
#include <math.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "config/binding.h"
#include "config/config.h"
#include "config/schema/common.h"
#include "config/schema/lua_sections.h"

int sweets_lua_general(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"mod_key", "background",
		"workspace_mode", "workspace_count", "workspace_move_follow",
		"focus_cross_monitor", "move_cross_monitor",
		"drag_center_cursor", "allow_tearing", "explicit_sync", NULL};
	sweets_schema_validate_fields(lua, 1, "general", allowed);

	const char *mod_key = sweets_schema_optional_string(lua, 1, "mod_key");
	if (mod_key != NULL) {
		uint32_t mod = sweets_modifier_from_name(mod_key);
		if (mod == 0) {
			return luaL_error(lua, "unknown mod_key");
		}
		config->mod_key = mod;
	}
	const char *background =
		sweets_schema_optional_string(lua, 1, "background");
	if (background != NULL &&
		!sweets_schema_parse_color(background, config->background)) {
		return luaL_error(lua, "invalid background color");
	}
	const char *mode =
		sweets_schema_optional_string(lua, 1, "workspace_mode");
	if (mode != NULL) {
		if (strcasecmp(mode, "shared") == 0) {
			config->workspace_mode = SWEETS_WORKSPACE_SHARED;
		} else if (strcasecmp(mode, "per_monitor") == 0) {
			config->workspace_mode = SWEETS_WORKSPACE_PER_MONITOR;
		} else {
			return luaL_error(lua,
				"invalid workspace_mode (use \"shared\" or "
				"\"per_monitor\")");
		}
	}
	int count;
	if (sweets_schema_optional_integer(lua, 1, "workspace_count", &count)) {
		if (count < 1 || count > SWEETS_CONFIG_WORKSPACE_MAX) {
			return luaL_error(lua,
				"workspace_count must be between 1 and %d",
				SWEETS_CONFIG_WORKSPACE_MAX);
		}
		config->workspace_limit = count;
	}
	bool follow;
	if (sweets_schema_optional_boolean(
		    lua, 1, "workspace_move_follow", &follow)) {
		config->workspace_move_follow = follow;
	}
	bool cross;
	if (sweets_schema_optional_boolean(
		    lua, 1, "focus_cross_monitor", &cross)) {
		config->focus_cross_monitor = cross;
	}
	if (sweets_schema_optional_boolean(
		    lua, 1, "move_cross_monitor", &cross)) {
		config->move_cross_monitor = cross;
	}
	bool center;
	if (sweets_schema_optional_boolean(
		    lua, 1, "drag_center_cursor", &center)) {
		config->drag_center_cursor = center;
	}
	bool tearing;
	if (sweets_schema_optional_boolean(lua, 1, "allow_tearing", &tearing)) {
		config->allow_tearing = tearing;
	}
	bool explicit_sync;
	if (sweets_schema_optional_boolean(
		    lua, 1, "explicit_sync", &explicit_sync)) {
		config->explicit_sync = explicit_sync;
	}
	return 0;
}

static int parse_layout_cycle(lua_State *lua, struct sweets_config *config) {
	int type = lua_getfield(lua, 1, "cycle");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return 0;
	}
	if (type != LUA_TTABLE) {
		return luaL_error(
			lua, "cycle must be an array of layout names");
	}
	lua_Integer len = luaL_len(lua, -1);
	if (len < 1) {
		return luaL_error(lua, "cycle must list at least one layout");
	}
	enum sweets_layout_kind *list = calloc((size_t)len, sizeof(*list));
	if (list == NULL) {
		return luaL_error(lua, "out of memory parsing layout cycle");
	}
	for (lua_Integer i = 1; i <= len; i++) {
		if (lua_rawgeti(lua, -1, i) != LUA_TSTRING) {
			free(list);
			return luaL_error(lua,
				"cycle entries must be layout name strings");
		}
		const char *name = lua_tostring(lua, -1);
		enum sweets_layout_kind kind;
		if (!sweets_layout_kind_from_name(name, &kind)) {
			free(list);
			return luaL_error(
				lua, "unknown layout '%s' in cycle", name);
		}
		for (lua_Integer j = 0; j < i - 1; j++) {
			if (list[j] == kind) {
				free(list);
				return luaL_error(lua,
					"duplicate layout '%s' in cycle", name);
			}
		}
		list[i - 1] = kind;
		lua_pop(lua, 1);
	}
	lua_pop(lua, 1); // pop the cycle table
	free(config->layout_cycle);
	config->layout_cycle = list;
	config->layout_cycle_len = (size_t)len;
	return 0;
}

int sweets_lua_layout(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"master", "new_window", "reorder_ratio",
		"default", "master_position", "cycle", NULL};
	sweets_schema_validate_fields(lua, 1, "layout", allowed);

	int master;
	if (sweets_schema_optional_integer(lua, 1, "master", &master)) {
		if (master < 1 || master > 99) {
			return luaL_error(
				lua, "master must be between 1 and 99");
		}
		config->master_percent = master;
	}
	double ratio;
	if (sweets_schema_optional_number(lua, 1, "reorder_ratio", &ratio)) {
		if (ratio < SWEETS_REORDER_RATIO_MIN ||
			ratio > SWEETS_REORDER_RATIO_MAX) {
			return luaL_error(lua,
				"reorder_ratio must be between 0.1 and 0.9");
		}
		config->reorder_ratio = (float)ratio;
	}
	const char *placement =
		sweets_schema_optional_string(lua, 1, "new_window");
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
	const char *default_layout =
		sweets_schema_optional_string(lua, 1, "default");
	if (default_layout != NULL &&
		!sweets_layout_kind_from_name(
			default_layout, &config->default_layout)) {
		return luaL_error(lua,
			"invalid layout default (use \"tile\", \"monocle\", "
			"\"dwindle\", \"centered\", \"grid\", \"columns\", "
			"or \"deck\")");
	}
	const char *master_position =
		sweets_schema_optional_string(lua, 1, "master_position");
	if (master_position != NULL &&
		!sweets_master_position_from_name(
			master_position, &config->default_master_position)) {
		return luaL_error(lua,
			"invalid master_position (use \"left\", \"right\", "
			"\"top\", or \"bottom\")");
	}
	return parse_layout_cycle(lua, config);
}

int sweets_lua_special(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"dim", NULL};
	sweets_schema_validate_fields(lua, 1, "special", allowed);

	const char *dim = sweets_schema_optional_string(lua, 1, "dim");
	if (dim != NULL &&
		!sweets_schema_parse_color(dim, config->special_dim)) {
		return luaL_error(lua, "invalid special dim color");
	}
	return 0;
}

int sweets_lua_gaps(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"inner", "outer", "smart", NULL};
	sweets_schema_validate_fields(lua, 1, "gaps", allowed);

	int inner;
	if (sweets_schema_optional_integer(lua, 1, "inner", &inner)) {
		if (inner < 0 || inner > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"inner gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->gap_inner = inner;
	}
	int outer;
	if (sweets_schema_optional_integer(lua, 1, "outer", &outer)) {
		if (outer < 0 || outer > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"outer gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->gap_outer = outer;
	}
	bool smart;
	if (sweets_schema_optional_boolean(lua, 1, "smart", &smart)) {
		config->smart_gaps = smart;
	}
	return 0;
}

static bool lua_string_has_nul(const char *value, size_t len) {
	return strlen(value) != len;
}

int sweets_lua_env(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	size_t name_len = 0;
	size_t value_len = 0;
	luaL_checktype(lua, 1, LUA_TSTRING);
	luaL_checktype(lua, 2, LUA_TSTRING);
	const char *name = luaL_checklstring(lua, 1, &name_len);
	const char *value = luaL_checklstring(lua, 2, &value_len);

	if (name_len == 0 || lua_string_has_nul(name, name_len) ||
		strchr(name, '=') != NULL) {
		return luaL_error(lua,
			"env name must be non-empty and must not contain '='");
	}
	if (lua_string_has_nul(value, value_len)) {
		return luaL_error(
			lua, "env value must not contain embedded NUL bytes");
	}

	struct sweets_env env = {
		.name = strdup(name),
		.value = strdup(value),
	};
	if (env.name == NULL || env.value == NULL) {
		free(env.name);
		free(env.value);
		return luaL_error(lua, "out of memory adding env");
	}
	if (!sweets_config_add_env(config, env)) {
		free(env.name);
		free(env.value);
		return luaL_error(lua, "out of memory adding env");
	}
	return 0;
}