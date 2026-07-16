#include <ctype.h>
#include <errno.h>
#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "config/config.h"
#include "config/schema/common.h"
#include "config/schema/lua_sections.h"

static enum sweets_anim_direction parse_direction(
	lua_State *lua, const char *direction) {
	if (strcasecmp(direction, "auto") == 0) {
		return SWEETS_ANIM_DIR_AUTO;
	}
	if (strcasecmp(direction, "horizontal") == 0) {
		return SWEETS_ANIM_DIR_HORIZONTAL;
	}
	if (strcasecmp(direction, "vertical") == 0) {
		return SWEETS_ANIM_DIR_VERTICAL;
	}
	luaL_error(lua, "invalid direction (use \"auto\", \"horizontal\", "
			"or \"vertical\")");
	return SWEETS_ANIM_DIR_AUTO; // unreachable: luaL_error does not return
}

static void validate_curve(lua_State *lua, const double c[4]) {
	for (int i = 0; i < 4; i++) {
		if (!isfinite(c[i])) {
			luaL_error(lua, "curve values must be finite numbers");
		}
	}
	if (c[0] < 0.0 || c[0] > 1.0 || c[2] < 0.0 || c[2] > 1.0) {
		luaL_error(
			lua, "curve x values (x1, x2) must be between 0 and 1");
	}
}

static void parse_curve_string(lua_State *lua, const char *text, double c[4]) {
	const char *p = text;
	for (int i = 0; i < 4; i++) {
		char *end = NULL;
		errno = 0;
		c[i] = strtod(p, &end);
		if (end == p || errno != 0) {
			luaL_error(lua, "curve must be four numbers "
					"\"x1,y1,x2,y2\"");
		}
		p = end;
		if (i < 3) {
			while (isspace((unsigned char)*p)) {
				p++;
			}
			if (*p != ',') {
				luaL_error(lua, "curve must be four numbers "
						"\"x1,y1,x2,y2\"");
			}
			p++;
		}
	}
	while (isspace((unsigned char)*p)) {
		p++;
	}
	if (*p != '\0') {
		luaL_error(lua, "curve must be four numbers \"x1,y1,x2,y2\"");
	}
}

static void parse_curve_table(lua_State *lua, int table_index, double c[4]) {
	table_index = lua_absindex(lua, table_index);
	for (int i = 0; i < 4; i++) {
		lua_rawgeti(lua, table_index, i + 1);
		if (!lua_isnumber(lua, -1)) {
			luaL_error(lua, "curve table must hold four numbers");
		}
		c[i] = lua_tonumber(lua, -1);
		lua_pop(lua, 1);
	}
	lua_pushnil(lua);
	while (lua_next(lua, table_index) != 0) {
		lua_Integer key =
			lua_isinteger(lua, -2) ? lua_tointeger(lua, -2) : 0;
		if (key < 1 || key > 4) {
			luaL_error(lua,
				"curve table must hold exactly four numbers");
		}
		lua_pop(lua, 1);
	}
}

// curve accepts either "x1,y1,x2,y2" or a { x1, y1, x2, y2 } table
static void parse_curve(
	lua_State *lua, int block_index, struct sweets_bezier *out) {
	int type = lua_getfield(lua, block_index, "curve");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	int value = lua_absindex(lua, -1);
	double c[4] = {0.0, 0.0, 0.0, 0.0};
	if (type == LUA_TSTRING) {
		parse_curve_string(lua, lua_tostring(lua, value), c);
	} else if (type == LUA_TTABLE) {
		parse_curve_table(lua, value, c);
	} else {
		luaL_error(lua,
			"curve must be a string or a table of four numbers");
	}
	validate_curve(lua, c);
	lua_pop(lua, 1);
	*out = (struct sweets_bezier){c[0], c[1], c[2], c[3]};
}

static void parse_duration(
	lua_State *lua, int block_index, const char *label, int *out) {
	int ms;
	if (sweets_schema_optional_integer(lua, block_index, "duration", &ms)) {
		if (ms < 0 || ms > 5000) {
			luaL_error(lua,
				"%s duration must be between 0 and 5000 ms",
				label);
		}
		*out = ms;
	}
}

static void parse_workspace_switch(
	lua_State *lua, int block_index, struct sweets_config *config) {
	block_index = lua_absindex(lua, block_index);
	const char *const allowed[] = {
		"enabled", "duration", "direction", "curve", NULL};
	sweets_schema_validate_fields(
		lua, block_index, "workspace_switch", allowed);

	bool enabled;
	if (sweets_schema_optional_boolean(
		    lua, block_index, "enabled", &enabled)) {
		config->anim_workspace_enabled = enabled;
	}
	parse_duration(lua, block_index, "workspace_switch",
		&config->anim_workspace_ms);
	const char *direction =
		sweets_schema_optional_string(lua, block_index, "direction");
	if (direction != NULL) {
		config->anim_workspace_direction =
			parse_direction(lua, direction);
	}
	parse_curve(lua, block_index, &config->anim_workspace_curve);
}

static void parse_window_open(
	lua_State *lua, int block_index, struct sweets_config *config) {
	block_index = lua_absindex(lua, block_index);
	const char *const allowed[] = {
		"enabled", "type", "initial_scale", "duration", "curve", NULL};
	sweets_schema_validate_fields(lua, block_index, "window_open", allowed);

	bool enabled;
	if (sweets_schema_optional_boolean(
		    lua, block_index, "enabled", &enabled)) {
		config->anim_window_open_enabled = enabled;
	}
	const char *type =
		sweets_schema_optional_string(lua, block_index, "type");
	if (type != NULL) {
		if (strcmp(type, "fade") == 0) {
			config->anim_window_open_type =
				SWEETS_ANIM_WINDOW_OPEN_FADE;
		} else if (strcmp(type, "zoom") == 0) {
			config->anim_window_open_type =
				SWEETS_ANIM_WINDOW_OPEN_ZOOM;
		} else {
			luaL_error(lua,
				"window_open type must be 'fade' or 'zoom'");
		}
	}
	double initial_scale;
	if (sweets_schema_optional_number(
		    lua, block_index, "initial_scale", &initial_scale)) {
		if (!isfinite(initial_scale) || initial_scale < 0.1 ||
			initial_scale > 1.0) {
			luaL_error(lua, "window_open initial_scale must be "
					"between 0.1 and 1.0");
		}
		config->anim_window_open_initial_scale = (float)initial_scale;
	}
	parse_duration(
		lua, block_index, "window_open", &config->anim_window_open_ms);
	parse_curve(lua, block_index, &config->anim_window_open_curve);
}

static void parse_window_move(
	lua_State *lua, int block_index, struct sweets_config *config) {
	block_index = lua_absindex(lua, block_index);
	const char *const allowed[] = {"enabled", "duration", "curve", NULL};
	sweets_schema_validate_fields(lua, block_index, "window_move", allowed);

	bool enabled;
	if (sweets_schema_optional_boolean(
		    lua, block_index, "enabled", &enabled)) {
		config->anim_window_move_enabled = enabled;
	}
	parse_duration(
		lua, block_index, "window_move", &config->anim_window_move_ms);
	parse_curve(lua, block_index, &config->anim_window_move_curve);
}

static void parse_window_close(
	lua_State *lua, int block_index, struct sweets_config *config) {
	block_index = lua_absindex(lua, block_index);
	const char *const allowed[] = {"enabled", "duration", "curve", NULL};
	sweets_schema_validate_fields(
		lua, block_index, "window_close", allowed);

	bool enabled;
	if (sweets_schema_optional_boolean(
		    lua, block_index, "enabled", &enabled)) {
		config->anim_window_close_enabled = enabled;
	}
	parse_duration(lua, block_index, "window_close",
		&config->anim_window_close_ms);
	parse_curve(lua, block_index, &config->anim_window_close_curve);
}

// Read a named animation block: nil skips, non-table errors, else run parser
static void parse_block(lua_State *lua, const char *name,
	struct sweets_config *config,
	void (*parser)(lua_State *, int, struct sweets_config *)) {
	int type = lua_getfield(lua, 1, name);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TTABLE) {
		luaL_error(lua, "%s must be a table", name);
	}
	parser(lua, -1, config);
	lua_pop(lua, 1);
}

int sweets_lua_animations(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"enabled", "workspace_switch",
		"window_open", "window_move", "window_close", NULL};
	sweets_schema_validate_fields(lua, 1, "animations", allowed);

	bool enabled;
	if (sweets_schema_optional_boolean(lua, 1, "enabled", &enabled)) {
		config->anim_enabled = enabled;
	}

	parse_block(lua, "workspace_switch", config, parse_workspace_switch);
	parse_block(lua, "window_open", config, parse_window_open);
	parse_block(lua, "window_move", config, parse_window_move);
	parse_block(lua, "window_close", config, parse_window_close);
	return 0;
}
