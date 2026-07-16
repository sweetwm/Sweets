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
#include "config/schema/lua_sections.h"

#define SWEETS_MAX_GAP 4096
#define SWEETS_MAX_BORDER 64
#define SWEETS_MIN_TABBAR_HEIGHT 8
#define SWEETS_MAX_TABBAR_HEIGHT 256
#define SWEETS_MAX_TABBAR_GAP 512
#define SWEETS_MAX_CURSOR_SIZE 256
#define SWEETS_MAX_REPEAT_RATE 1000
#define SWEETS_MAX_REPEAT_DELAY 10000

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

static bool get_optional_number(
	lua_State *lua, int index, const char *field, double *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (!lua_isnumber(lua, -1)) {
		luaL_error(lua, "%s must be a number", field);
	}
	*value = lua_tonumber(lua, -1);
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

static bool get_optional_boolean(
	lua_State *lua, int index, const char *field, bool *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (type != LUA_TBOOLEAN) {
		luaL_error(lua, "%s must be a boolean", field);
	}
	*value = lua_toboolean(lua, -1);
	lua_pop(lua, 1);
	return true;
}

static bool set_keyboard_name(lua_State *lua, int index, const char *field,
	char **destination, bool allow_empty) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return true;
	}
	if (type != LUA_TSTRING) {
		luaL_error(lua, "%s must be a string", field);
	}
	size_t length = 0;
	const char *value = lua_tolstring(lua, -1, &length);
	if ((!allow_empty && length == 0) ||
		memchr(value, '\0', length) != NULL) {
		luaL_error(lua, "%s must be a non-empty string", field);
	}
	char *owned = strndup(value, length);
	lua_pop(lua, 1);
	if (owned == NULL) {
		luaL_error(lua, "out of memory setting keyboard %s", field);
	}
	free(*destination);
	*destination = owned;
	return true;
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

int sweets_lua_general(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"mod_key", "background",
		"workspace_mode", "workspace_count", "workspace_move_follow",
		"focus_cross_monitor", "move_cross_monitor",
		"drag_center_cursor", "allow_tearing", "explicit_sync", NULL};
	validate_fields(lua, 1, "general", allowed);

	const char *mod_key = get_optional_string(lua, 1, "mod_key");
	if (mod_key != NULL) {
		uint32_t mod = sweets_modifier_from_name(mod_key);
		if (mod == 0) {
			return luaL_error(lua, "unknown mod_key");
		}
		config->mod_key = mod;
	}
	const char *background = get_optional_string(lua, 1, "background");
	if (background != NULL &&
		!parse_color(background, config->background)) {
		return luaL_error(lua, "invalid background color");
	}
	const char *mode = get_optional_string(lua, 1, "workspace_mode");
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
	if (get_optional_integer(lua, 1, "workspace_count", &count)) {
		if (count < 1 || count > SWEETS_CONFIG_WORKSPACE_MAX) {
			return luaL_error(lua,
				"workspace_count must be between 1 and %d",
				SWEETS_CONFIG_WORKSPACE_MAX);
		}
		config->workspace_limit = count;
	}
	bool follow;
	if (get_optional_boolean(lua, 1, "workspace_move_follow", &follow)) {
		config->workspace_move_follow = follow;
	}
	bool cross;
	if (get_optional_boolean(lua, 1, "focus_cross_monitor", &cross)) {
		config->focus_cross_monitor = cross;
	}
	if (get_optional_boolean(lua, 1, "move_cross_monitor", &cross)) {
		config->move_cross_monitor = cross;
	}
	bool center;
	if (get_optional_boolean(lua, 1, "drag_center_cursor", &center)) {
		config->drag_center_cursor = center;
	}
	bool tearing;
	if (get_optional_boolean(lua, 1, "allow_tearing", &tearing)) {
		config->allow_tearing = tearing;
	}
	bool explicit_sync;
	if (get_optional_boolean(lua, 1, "explicit_sync", &explicit_sync)) {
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
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"master", "new_window", "reorder_ratio",
		"default", "master_position", "cycle", NULL};
	validate_fields(lua, 1, "layout", allowed);

	int master;
	if (get_optional_integer(lua, 1, "master", &master)) {
		if (master < 1 || master > 99) {
			return luaL_error(
				lua, "master must be between 1 and 99");
		}
		config->master_percent = master;
	}
	double ratio;
	if (get_optional_number(lua, 1, "reorder_ratio", &ratio)) {
		if (ratio < SWEETS_REORDER_RATIO_MIN ||
			ratio > SWEETS_REORDER_RATIO_MAX) {
			return luaL_error(lua,
				"reorder_ratio must be between 0.1 and 0.9");
		}
		config->reorder_ratio = (float)ratio;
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
	const char *default_layout = get_optional_string(lua, 1, "default");
	if (default_layout != NULL &&
		!sweets_layout_kind_from_name(
			default_layout, &config->default_layout)) {
		return luaL_error(lua,
			"invalid layout default (use \"tile\", \"monocle\", "
			"\"dwindle\", \"centered\", \"grid\", \"columns\", "
			"or \"deck\")");
	}
	const char *master_position =
		get_optional_string(lua, 1, "master_position");
	if (master_position != NULL &&
		!sweets_master_position_from_name(
			master_position, &config->default_master_position)) {
		return luaL_error(lua,
			"invalid master_position (use \"left\", \"right\", "
			"\"top\", or \"bottom\")");
	}
	return parse_layout_cycle(lua, config);
}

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
	if (get_optional_integer(lua, block_index, "duration", &ms)) {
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
	validate_fields(lua, block_index, "workspace_switch", allowed);

	bool enabled;
	if (get_optional_boolean(lua, block_index, "enabled", &enabled)) {
		config->anim_workspace_enabled = enabled;
	}
	parse_duration(lua, block_index, "workspace_switch",
		&config->anim_workspace_ms);
	const char *direction =
		get_optional_string(lua, block_index, "direction");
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
	validate_fields(lua, block_index, "window_open", allowed);

	bool enabled;
	if (get_optional_boolean(lua, block_index, "enabled", &enabled)) {
		config->anim_window_open_enabled = enabled;
	}
	const char *type = get_optional_string(lua, block_index, "type");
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
	if (get_optional_number(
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
	validate_fields(lua, block_index, "window_move", allowed);

	bool enabled;
	if (get_optional_boolean(lua, block_index, "enabled", &enabled)) {
		config->anim_window_move_enabled = enabled;
	}
	parse_duration(
		lua, block_index, "window_move", &config->anim_window_move_ms);
	parse_curve(lua, block_index, &config->anim_window_move_curve);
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
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"enabled", "workspace_switch",
		"window_open", "window_move", NULL};
	validate_fields(lua, 1, "animations", allowed);

	bool enabled;
	if (get_optional_boolean(lua, 1, "enabled", &enabled)) {
		config->anim_enabled = enabled;
	}

	parse_block(lua, "workspace_switch", config, parse_workspace_switch);
	parse_block(lua, "window_open", config, parse_window_open);
	parse_block(lua, "window_move", config, parse_window_move);
	return 0;
}

int sweets_lua_special(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"dim", NULL};
	validate_fields(lua, 1, "special", allowed);

	const char *dim = get_optional_string(lua, 1, "dim");
	if (dim != NULL && !parse_color(dim, config->special_dim)) {
		return luaL_error(lua, "invalid special dim color");
	}
	return 0;
}

int sweets_lua_gaps(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"inner", "outer", "smart", NULL};
	validate_fields(lua, 1, "gaps", allowed);

	int inner;
	if (get_optional_integer(lua, 1, "inner", &inner)) {
		if (inner < 0 || inner > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"inner gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->gap_inner = inner;
	}
	int outer;
	if (get_optional_integer(lua, 1, "outer", &outer)) {
		if (outer < 0 || outer > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"outer gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->gap_outer = outer;
	}
	bool smart;
	if (get_optional_boolean(lua, 1, "smart", &smart)) {
		config->smart_gaps = smart;
	}
	return 0;
}

int sweets_lua_border(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"width", "smart", "focused", "unfocused", "urgent", NULL};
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
	bool smart;
	if (get_optional_boolean(lua, 1, "smart", &smart)) {
		config->smart_borders = smart;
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
	const char *urgent = get_optional_string(lua, 1, "urgent");
	if (urgent != NULL && !parse_color(urgent, config->border_urgent)) {
		return luaL_error(lua, "invalid urgent border color");
	}
	return 0;
}

int sweets_lua_tabbar(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"height", "gap", "content_gap", "font",
		"active_bg", "active_fg", "inactive_bg", "inactive_fg",
		"urgent_bg", "urgent_fg", NULL};
	validate_fields(lua, 1, "tabbar", allowed);

	int height;
	if (get_optional_integer(lua, 1, "height", &height)) {
		if (height < SWEETS_MIN_TABBAR_HEIGHT ||
			height > SWEETS_MAX_TABBAR_HEIGHT) {
			return luaL_error(lua,
				"tabbar height must be between %d and %d",
				SWEETS_MIN_TABBAR_HEIGHT,
				SWEETS_MAX_TABBAR_HEIGHT);
		}
		config->tabbar_height = height;
	}
	int gap;
	if (get_optional_integer(lua, 1, "gap", &gap)) {
		if (gap < 0 || gap > SWEETS_MAX_TABBAR_GAP) {
			return luaL_error(lua,
				"tabbar gap must be between 0 and %d",
				SWEETS_MAX_TABBAR_GAP);
		}
		config->tabbar_gap = gap;
	}
	int content_gap;
	if (get_optional_integer(lua, 1, "content_gap", &content_gap)) {
		if (content_gap < 0 || content_gap > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"tabbar content_gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->tabbar_content_gap = content_gap;
	}
	const char *active_bg = get_optional_string(lua, 1, "active_bg");
	if (active_bg != NULL &&
		!parse_color(active_bg, config->tabbar_active_bg)) {
		return luaL_error(lua, "invalid tabbar active_bg color");
	}
	const char *active_fg = get_optional_string(lua, 1, "active_fg");
	if (active_fg != NULL &&
		!parse_color(active_fg, config->tabbar_active_fg)) {
		return luaL_error(lua, "invalid tabbar active_fg color");
	}
	const char *inactive_bg = get_optional_string(lua, 1, "inactive_bg");
	if (inactive_bg != NULL &&
		!parse_color(inactive_bg, config->tabbar_inactive_bg)) {
		return luaL_error(lua, "invalid tabbar inactive_bg color");
	}
	const char *inactive_fg = get_optional_string(lua, 1, "inactive_fg");
	if (inactive_fg != NULL &&
		!parse_color(inactive_fg, config->tabbar_inactive_fg)) {
		return luaL_error(lua, "invalid tabbar inactive_fg color");
	}
	const char *urgent_bg = get_optional_string(lua, 1, "urgent_bg");
	if (urgent_bg != NULL &&
		!parse_color(urgent_bg, config->tabbar_urgent_bg)) {
		return luaL_error(lua, "invalid tabbar urgent_bg color");
	}
	const char *urgent_fg = get_optional_string(lua, 1, "urgent_fg");
	if (urgent_fg != NULL &&
		!parse_color(urgent_fg, config->tabbar_urgent_fg)) {
		return luaL_error(lua, "invalid tabbar urgent_fg color");
	}
	const char *font = get_optional_string(lua, 1, "font");
	if (font != NULL) {
		char *owned = strdup(font);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting tabbar font");
		}
		free(config->tabbar_font);
		config->tabbar_font = owned;
	}
	return 0;
}

int sweets_lua_notify(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"background", "text", "accent", "font", NULL};
	validate_fields(lua, 1, "notify", allowed);

	const char *background = get_optional_string(lua, 1, "background");
	if (background != NULL &&
		!parse_color(background, config->notify_background)) {
		return luaL_error(lua, "invalid notify background color");
	}
	const char *text = get_optional_string(lua, 1, "text");
	if (text != NULL && !parse_color(text, config->notify_text)) {
		return luaL_error(lua, "invalid notify text color");
	}
	const char *accent = get_optional_string(lua, 1, "accent");
	if (accent != NULL && !parse_color(accent, config->notify_accent)) {
		return luaL_error(lua, "invalid notify accent color");
	}
	const char *font = get_optional_string(lua, 1, "font");
	if (font != NULL) {
		char *owned = strdup(font);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting notify font");
		}
		free(config->notify_font);
		config->notify_font = owned;
	}
	return 0;
}

int sweets_lua_keyboard(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"numlock", "repeat_rate", "repeat_delay",
		"rules", "model", "layout", "variant", "options", NULL};
	validate_fields(lua, 1, "keyboard", allowed);

	bool numlock;
	if (get_optional_boolean(lua, 1, "numlock", &numlock)) {
		config->keyboard_numlock = numlock;
	}
	int rate;
	if (get_optional_integer(lua, 1, "repeat_rate", &rate)) {
		if (rate < 0 || rate > SWEETS_MAX_REPEAT_RATE) {
			return luaL_error(lua,
				"repeat_rate must be between 0 and %d",
				SWEETS_MAX_REPEAT_RATE);
		}
		config->keyboard_repeat_rate = rate;
	}
	int delay;
	if (get_optional_integer(lua, 1, "repeat_delay", &delay)) {
		if (delay < 0 || delay > SWEETS_MAX_REPEAT_DELAY) {
			return luaL_error(lua,
				"repeat_delay must be between 0 and %d",
				SWEETS_MAX_REPEAT_DELAY);
		}
		config->keyboard_repeat_delay = delay;
	}
	set_keyboard_name(lua, 1, "rules", &config->keyboard_rules, false);
	set_keyboard_name(lua, 1, "model", &config->keyboard_model, false);
	set_keyboard_name(lua, 1, "layout", &config->keyboard_layout, false);
	set_keyboard_name(lua, 1, "variant", &config->keyboard_variant, true);
	set_keyboard_name(lua, 1, "options", &config->keyboard_options, true);
	return 0;
}

int sweets_lua_cursor(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"size", "theme", NULL};
	validate_fields(lua, 1, "cursor", allowed);

	int size;
	if (get_optional_integer(lua, 1, "size", &size)) {
		if (size < 1 || size > SWEETS_MAX_CURSOR_SIZE) {
			return luaL_error(lua,
				"cursor size must be between 1 and %d",
				SWEETS_MAX_CURSOR_SIZE);
		}
		config->cursor_size = size;
	}
	const char *theme = get_optional_string(lua, 1, "theme");
	if (theme != NULL) {
		char *owned = strdup(theme);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting cursor theme");
		}
		free(config->cursor_theme);
		config->cursor_theme = owned;
	}
	return 0;
}

int sweets_lua_pointer(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"follow_focus",
		"follow_focus_restore",
		"follow_workspace",
		"follow_new_window",
		"hide_when_following",
		NULL,
	};
	validate_fields(lua, 1, "pointer", allowed);

	bool value;
	if (get_optional_boolean(lua, 1, "follow_focus", &value)) {
		config->pointer_follow_focus = value;
	}
	if (get_optional_boolean(lua, 1, "follow_focus_restore", &value)) {
		config->pointer_follow_focus_restore = value;
	}
	if (get_optional_boolean(lua, 1, "follow_workspace", &value)) {
		config->pointer_follow_workspace = value;
	}
	if (get_optional_boolean(lua, 1, "follow_new_window", &value)) {
		config->pointer_follow_new_window = value;
	}
	if (get_optional_boolean(lua, 1, "hide_when_following", &value)) {
		config->pointer_hide_when_following = value;
	}
	return 0;
}

static bool lua_string_has_nul(const char *value, size_t len) {
	return strlen(value) != len;
}

int sweets_lua_env(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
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
