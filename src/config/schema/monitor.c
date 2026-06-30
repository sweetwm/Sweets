#include <lauxlib.h>
#include <limits.h>
#include <lua.h>
#include <math.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/lua_sections.h"

#define SWEETS_MAX_REFRESH_HZ 1000.0
#define SWEETS_MIN_SCALE 0.1
#define SWEETS_MAX_SCALE 16.0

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

static int check_table_integer(
	lua_State *lua, int index, int field, const char *label) {
	int type = lua_geti(lua, index, field);
	if (type != LUA_TNUMBER || !lua_isinteger(lua, -1)) {
		luaL_error(lua, "%s must contain integer values", label);
	}
	lua_Integer value = lua_tointeger(lua, -1);
	if (value < INT_MIN || value > INT_MAX) {
		luaL_error(lua, "%s value is out of range", label);
	}
	lua_pop(lua, 1);
	return (int)value;
}

static void read_position(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "position");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TTABLE) {
		luaL_error(lua, "position must be a table");
	}
	monitor->x = check_table_integer(lua, -1, 1, "position");
	monitor->y = check_table_integer(lua, -1, 2, "position");
	monitor->has_position = true;
	lua_pop(lua, 1);
}

static void read_mode(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "mode");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TTABLE) {
		luaL_error(lua, "mode must be a table");
	}
	monitor->width = check_table_integer(lua, -1, 1, "mode");
	monitor->height = check_table_integer(lua, -1, 2, "mode");
	if (monitor->width < 1 || monitor->width > SWEETS_MAX_MODE_SIZE ||
		monitor->height < 1 || monitor->height > SWEETS_MAX_MODE_SIZE) {
		luaL_error(lua, "mode size must be between 1 and %d",
			SWEETS_MAX_MODE_SIZE);
	}
	monitor->has_mode = true;
	lua_pop(lua, 1);
}

static void read_refresh(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "refresh_hz");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TNUMBER) {
		luaL_error(lua, "refresh_hz must be a number");
	}
	lua_Number hz = lua_tonumber(lua, -1);
	if (hz <= 0.0 || hz > SWEETS_MAX_REFRESH_HZ) {
		luaL_error(lua, "refresh_hz must be between 0 and 1000");
	}
	monitor->refresh_mhz = (int)lround(hz * 1000.0);
	lua_pop(lua, 1);
}

static void read_scale(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "scale");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TNUMBER) {
		luaL_error(lua, "scale must be a number");
	}
	lua_Number scale = lua_tonumber(lua, -1);
	if (scale < SWEETS_MIN_SCALE || scale > SWEETS_MAX_SCALE) {
		luaL_error(lua, "scale must be between 0.1 and 16");
	}
	monitor->scale = (float)scale;
	monitor->has_scale = true;
	lua_pop(lua, 1);
}

static void read_transform(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "transform");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TSTRING) {
		luaL_error(lua, "transform must be a string");
	}
	enum wl_output_transform transform = WL_OUTPUT_TRANSFORM_NORMAL;
	if (!sweets_transform_from_name(lua_tostring(lua, -1), &transform)) {
		luaL_error(lua, "unknown transform");
	}
	monitor->transform = transform;
	monitor->has_transform = true;
	lua_pop(lua, 1);
}

static void read_enabled(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "enabled");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TBOOLEAN) {
		luaL_error(lua, "enabled must be a boolean");
	}
	monitor->enabled = lua_toboolean(lua, -1);
	monitor->has_enabled = true;
	lua_pop(lua, 1);
}

static void read_adaptive_sync(
	lua_State *lua, int index, struct sweets_monitor_config *monitor) {
	int type = lua_getfield(lua, index, "adaptive_sync");
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return;
	}
	if (type != LUA_TBOOLEAN) {
		luaL_error(lua, "adaptive_sync must be a boolean");
	}
	monitor->adaptive_sync = lua_toboolean(lua, -1);
	monitor->has_adaptive_sync = true;
	lua_pop(lua, 1);
}

bool sweets_config_add_monitor(
	struct sweets_config *config, struct sweets_monitor_config monitor) {
	for (size_t i = 0; i < config->monitor_count; i++) {
		if (strcmp(config->monitors[i].name, monitor.name) == 0) {
			free(config->monitors[i].name);
			config->monitors[i] = monitor;
			return true;
		}
	}
	if (config->monitor_count == config->monitor_capacity) {
		size_t cap = config->monitor_capacity
				     ? config->monitor_capacity * 2
				     : 4;
		struct sweets_monitor_config *grown =
			realloc(config->monitors, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->monitors = grown;
		config->monitor_capacity = cap;
	}
	config->monitors[config->monitor_count++] = monitor;
	return true;
}

const struct sweets_monitor_config *sweets_config_find_monitor(
	const struct sweets_config *config, const char *name) {
	if (config == NULL || name == NULL) {
		return NULL;
	}
	for (size_t i = 0; i < config->monitor_count; i++) {
		if (strcmp(config->monitors[i].name, name) == 0) {
			return &config->monitors[i];
		}
	}
	return NULL;
}

struct sweets_monitor_config *sweets_config_monitor_mut(
	struct sweets_config *config, const char *name) {
	if (config == NULL || name == NULL) {
		return NULL;
	}
	for (size_t i = 0; i < config->monitor_count; i++) {
		if (strcmp(config->monitors[i].name, name) == 0) {
			return &config->monitors[i];
		}
	}
	struct sweets_monitor_config monitor = {0};
	monitor.name = strdup(name);
	if (monitor.name == NULL) {
		return NULL;
	}
	if (!sweets_config_add_monitor(config, monitor)) {
		free(monitor.name);
		return NULL;
	}
	return &config->monitors[config->monitor_count - 1];
}

bool sweets_monitor_config_set_scale(
	struct sweets_monitor_config *monitor, double scale) {
	if (scale < SWEETS_MIN_SCALE || scale > SWEETS_MAX_SCALE) {
		return false;
	}
	monitor->scale = (float)scale;
	monitor->has_scale = true;
	return true;
}

bool sweets_monitor_config_set_mode(struct sweets_monitor_config *monitor,
	int width, int height, int refresh_mhz) {
	if (width < 1 || width > SWEETS_MAX_MODE_SIZE || height < 1 ||
		height > SWEETS_MAX_MODE_SIZE) {
		return false;
	}
	if (refresh_mhz < 0 ||
		refresh_mhz > (int)(SWEETS_MAX_REFRESH_HZ * 1000.0)) {
		return false;
	}
	monitor->width = width;
	monitor->height = height;
	monitor->refresh_mhz = refresh_mhz;
	monitor->has_mode = true;
	return true;
}

bool sweets_monitor_config_set_position(
	struct sweets_monitor_config *monitor, int x, int y) {
	monitor->x = x;
	monitor->y = y;
	monitor->has_position = true;
	return true;
}

bool sweets_monitor_config_set_transform(struct sweets_monitor_config *monitor,
	enum wl_output_transform transform) {
	monitor->transform = transform;
	monitor->has_transform = true;
	return true;
}

bool sweets_monitor_config_set_enabled(
	struct sweets_monitor_config *monitor, bool enabled) {
	monitor->enabled = enabled;
	monitor->has_enabled = true;
	return true;
}

bool sweets_monitor_config_set_adaptive_sync(
	struct sweets_monitor_config *monitor, bool enabled) {
	monitor->adaptive_sync = enabled;
	monitor->has_adaptive_sync = true;
	return true;
}

static const struct {
	const char *name;
	enum wl_output_transform transform;
} transform_names[] = {
	{"normal", WL_OUTPUT_TRANSFORM_NORMAL},
	{"90", WL_OUTPUT_TRANSFORM_90},
	{"180", WL_OUTPUT_TRANSFORM_180},
	{"270", WL_OUTPUT_TRANSFORM_270},
	{"flipped", WL_OUTPUT_TRANSFORM_FLIPPED},
	{"flipped-90", WL_OUTPUT_TRANSFORM_FLIPPED_90},
	{"flipped-180", WL_OUTPUT_TRANSFORM_FLIPPED_180},
	{"flipped-270", WL_OUTPUT_TRANSFORM_FLIPPED_270},
};

bool sweets_transform_from_name(
	const char *name, enum wl_output_transform *transform) {
	if (name == NULL) {
		return false;
	}
	size_t count = sizeof(transform_names) / sizeof(transform_names[0]);
	for (size_t i = 0; i < count; i++) {
		if (strcmp(name, transform_names[i].name) == 0) {
			*transform = transform_names[i].transform;
			return true;
		}
	}
	return false;
}

const char *sweets_transform_name(enum wl_output_transform transform) {
	size_t count = sizeof(transform_names) / sizeof(transform_names[0]);
	for (size_t i = 0; i < count; i++) {
		if (transform_names[i].transform == transform) {
			return transform_names[i].name;
		}
	}
	return "unknown";
}

int sweets_lua_monitor(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	const char *name = luaL_checkstring(lua, 1);
	luaL_checktype(lua, 2, LUA_TTABLE);

	const char *const allowed[] = {
		"position",
		"scale",
		"mode",
		"refresh_hz",
		"transform",
		"enabled",
		"adaptive_sync",
		NULL,
	};
	validate_fields(lua, 2, "monitor", allowed);

	struct sweets_monitor_config monitor = {0};
	read_position(lua, 2, &monitor);
	read_mode(lua, 2, &monitor);
	read_refresh(lua, 2, &monitor);
	read_scale(lua, 2, &monitor);
	read_transform(lua, 2, &monitor);
	read_enabled(lua, 2, &monitor);
	read_adaptive_sync(lua, 2, &monitor);
	if (monitor.refresh_mhz > 0 && !monitor.has_mode) {
		return luaL_error(lua, "refresh_hz requires mode");
	}

	monitor.name = strdup(name);
	if (monitor.name == NULL) {
		return luaL_error(lua, "out of memory adding monitor");
	}
	if (!sweets_config_add_monitor(config, monitor)) {
		free(monitor.name);
		return luaL_error(lua, "out of memory adding monitor");
	}
	return 0;
}
